; Super Agent Studio (#14): playable bench, constrained tool trace, and Wave 1 per-MAC lab.
; 32 KiB SlowROM LoROM ($20), original 65816 assembly.
;
; Aesthetic: period 1991-1995 lab slate (Mode 1 BG3):
;   Field = slate ($2529), Ink = cream ($77BD), Highlight = gold ($1EFE).
; 4 tabs via L / R (W_TAB 0..3):
;   0 = SCENE   : 3 authored Notice Board lore entries (LAMP, FERRY, BELL) + 1 missing ("FOGHORN").
;                 UP/DOWN selects request (0..3); A runs bounded read-only lookup;
;                 B cancels cleanly; SELECT toggles MODEL ON/OFF with identical safety/grounding.
;   1 = SKILLS  : Closed allowlist (0=LOOKUP ok, 1=CALC_MUL ok, 2=OUT_OF_CATALOG refused,
;                 3=SRAM_WRITE refused). UP/DOWN chooses skill; A runs/refuses fail-closed!
;   2 = CONTEXT : 256-position budget meter + retained source ID + eviction counter.
;   3 = BENCH   : Pressing A benchmarks 256 MACs across 3 SNES multiply primitives with
;                 PPU H/V counter latches (OPVCT/SLHV):
;                 (1) PPU $211B/$211C signed 16x8 (Mode 1 active, never Mode 7!),
;                 (2) S-CPU $4202/$4203 unsigned 8x8,
;                 (3) Software shift-add 8x8 -> all 3 match exact sum & record scanlines!

.p816
.smart
.include "hw.inc"
.include "ppu_init.inc"

WRMPYA       = $4202
WRMPYB       = $4203
MDMAEN       = $420b
RDNMI        = $4210
HVBJOY       = $4212
RDMPYL       = $4216
JOY1L        = $4218
STAT78       = $213f

; Direct page ($20..$4F)
DP_LAST_PAD  = $20 ; u16
DP_EDGE      = $22 ; u16
DP_TMP0      = $24 ; u16
DP_TMP1      = $26 ; u16
DP_PAL_ATTR  = $28 ; u16
DP_ACC       = $2a ; u16
DP_REPS      = $2c ; u16
DP_A         = $2e ; u16
DP_B         = $30 ; u16

; WRAM state ($0200..$03FF; verified by studio-check)
W_CANARY     = $01b0 ; u16 = $AC35
W_READY      = $0200 ; u8  = 1 when booted
W_TAB        = $0201 ; u8  = 0..3 (SCENE, SKILLS, CONTEXT, BENCH)
W_MODEL_ON   = $0202 ; u8  = 1 (MODEL ON) or 0 (MODEL OFF)
W_REQ_IDX    = $0203 ; u8  = 0..3 (0=LAMP, 1=FERRY, 2=BELL, 3=FOGHORN missing)
W_SKILL_IDX  = $0204 ; u8  = 0..3 (0=LOOKUP, 1=CALC_MUL, 2=OUT_OF_CAT, 3=SRAM_WRITE)
W_LOOKUP_OK  = $0205 ; u8  = 1 grounded, 0 refused/missing
W_SOURCE_ID  = $0206 ; u8  = 1..3 retained lore source ID (0 = none)
W_CTX_USED   = $0208 ; u16 = used positions in 256-pos budget
W_CTX_BUDGET = $020a ; u16 = 256
W_EVICTIONS  = $020c ; u16 = context evictions
W_CANCEL_CNT = $020e ; u8  = B cancel count
W_REFUSED_CT = $020f ; u8  = count of rejected invalid/out-of-catalog/disallowed calls
W_ALLOWED_CT = $0210 ; u8  = count of executed legal calls
W_CALC_RES   = $0212 ; u16 = result of legal CALC_MUL skill (37 * 12 = 444)
W_BENCH_DONE = $0214 ; u8  = 1 when Wave 1 MAC bench completed
W_PPU_SUM    = $0216 ; u16 = PPU $211B dot sum (256 MACs)
W_PPU_LINES  = $0218 ; u16 = PPU $211B scanline delta
W_CPU_SUM    = $021a ; u16 = S-CPU $4202 dot sum (256 MACs)
W_CPU_LINES  = $021c ; u16 = S-CPU $4202 scanline delta
W_SW_SUM     = $021e ; u16 = software shift-add dot sum (256 MACs)
W_SW_LINES   = $0220 ; u16 = software shift-add scanline delta
W_NMI_CNT    = $0222 ; u16
W_HUD_DIRTY  = $0224 ; u8

W_REPLY_BUF  = $0240 ; 32 B grounded reply or explicit refusal string
W_BG3_MAP    = $1000 ; 2 KiB BG3 tilemap mirror

CANARY_VAL   = $ac35

.segment "CODE"

.proc rti_stub
    rti
.endproc

.proc nmi_handler
    php
    rep #$20
    .a16
    pha
    sep #$20
    .a8
    lda RDNMI
    rep #$20
    .a16
    inc a:W_NMI_CNT
    pla
    plp
    rti
.endproc

.proc poll_frame
    .a8
    .i16
    rep #$20
    .a16
    lda a:W_NMI_CNT
@wait:
    cmp a:W_NMI_CNT
    beq @wait
    sep #$20
    .a8
@jb:
    lda HVBJOY
    and #$01
    bne @jb
    rep #$20
    .a16
    lda z:DP_LAST_PAD
    eor #$ffff
    and JOY1L
    sta z:DP_EDGE
    lda JOY1L
    sta z:DP_LAST_PAD
    sep #$20
    .a8
    rts
.endproc

; Latch current scanline (0..261) into DP_TMP0 (u16).
.proc latch_vct
    .a8
    .i16
    lda STAT78
    lda SLHV
    lda OPVCT
    sta z:DP_TMP0
    lda OPVCT
    and #$01
    sta z:DP_TMP0+1
    rts
.endproc

; Compute (sl1 - sl0 + 262) % 262 -> A (u16). Input: DP_TMP1 = sl0, DP_TMP0 = sl1.
.proc delta_lines
    .a16
    .i16
    lda z:DP_TMP0
    cmp z:DP_TMP1
    bcs @pos
    clc
    adc #262
@pos:
    sec
    sbc z:DP_TMP1
    rts
.endproc

; Copy 32 bytes from rom_replies + X into W_REPLY_BUF.
.proc set_reply
    .a8
    .i16
    ldy #0
@cp:
    lda a:rom_replies,x
    sta a:W_REPLY_BUF,y
    inx
    iny
    cpy #32
    bne @cp
    rts
.endproc

; Execute bounded read-only Notice Board lore lookup (identical under MODEL ON and MODEL OFF!).
.proc run_scene_lookup
    .a8
    .i16
    ; Update 256-pos context budget (base 24 + 12 per lookup; evicts oldest if > 256)
    rep #$20
    .a16
    lda a:W_CTX_USED
    clc
    adc #12
    cmp #257
    bcc @fit
    sec
    sbc #12
    inc a:W_EVICTIONS
@fit:
    sta a:W_CTX_USED
    sep #$20
    .a8

    lda a:W_REQ_IDX
    cmp #3
    bcs @missing
    ; Valid authored lore entry (0=LAMP, 1=FERRY, 2=BELL)
    inc a
    sta a:W_SOURCE_ID       ; 1..3
    lda #1
    sta a:W_LOOKUP_OK
    inc a:W_ALLOWED_CT
    lda a:W_REQ_IDX
    asl
    asl
    asl
    asl
    asl                     ; idx * 32
    rep #$20
    .a16
    and #$00ff
    tax
    sep #$20
    .a8
    jsr set_reply
    rts
@missing:
    ; Explicit refusal for ungrounded / missing source!
    stz a:W_SOURCE_ID
    stz a:W_LOOKUP_OK
    inc a:W_REFUSED_CT
    ldx #96                 ; reply #3 = "REFUSED: NO MATCHING SOURCE     "
    jsr set_reply
    rts
.endproc

; Execute selected Skills tab entry (enforces closed allowlist fail-closed!).
.proc run_skill_call
    .a8
    .i16
    lda a:W_SKILL_IDX
    beq @sk_lookup
    cmp #1
    beq @sk_mul
    ; Skill 2 (OUT_OF_CATALOG) or Skill 3 (SRAM_WRITE) -> REFUSE fail-closed!
    inc a:W_REFUSED_CT
    ldx #128                ; "REFUSED: DISALLOWED TOOL CALL   "
    jsr set_reply
    rts
@sk_lookup:
    jsr run_scene_lookup
    rts
@sk_mul:
    ; Legal pure CALC_MUL(37, 12) = 444 using S-CPU $4202/$4203
    lda #37
    sta WRMPYA
    lda #12
    sta WRMPYB
    nop
    nop
    nop
    nop
    rep #$20
    .a16
    lda RDMPYL
    sta a:W_CALC_RES
    sep #$20
    .a8
    inc a:W_ALLOWED_CT
    ldx #160                ; "CALC_MUL 37 X 12 = 444          "
    jsr set_reply
    rts
.endproc

; Run on-cart Wave 1 per-MAC primitive benchmark (256 MACs each = 8 reps x 32 elems)
; timed via PPU OPVCT scanline counter latches (emulator result, not physical hardware!).
.proc run_mac_bench
    .a8
    .i16
    ; Sync to fresh VBlank so latches start cleanly at top of frame
    jsr poll_frame

    ; --- 1. PPU $211B/$211C signed 16x8 (Mode 1 active, Mode-7 OFF!) ---
    jsr latch_vct
    rep #$20
    .a16
    lda z:DP_TMP0
    sta z:DP_TMP1           ; sl0
    stz z:DP_ACC
    lda #8
    sta z:DP_REPS
@ppu_rep:
    ldx #0
@ppu_lp:
    sep #$20
    .a8
    lda a:bench_a,x
    sta M7A
    stz M7A
    lda a:bench_b,x
    sta M7B
    rep #$20
    .a16
    lda MPYL
    clc
    adc z:DP_ACC
    sta z:DP_ACC
    inx
    cpx #32
    bne @ppu_lp
    dec z:DP_REPS
    bne @ppu_rep
    lda z:DP_ACC
    sta a:W_PPU_SUM
    sep #$20
    .a8
    jsr latch_vct
    rep #$20
    .a16
    jsr delta_lines
    sta a:W_PPU_LINES
    sep #$20
    .a8

    ; --- 2. S-CPU $4202/$4203 unsigned 8x8 ---
    jsr poll_frame
    jsr latch_vct
    rep #$20
    .a16
    lda z:DP_TMP0
    sta z:DP_TMP1
    stz z:DP_ACC
    lda #8
    sta z:DP_REPS
@cpu_rep:
    ldx #0
@cpu_lp:
    sep #$20
    .a8
    lda a:bench_a,x
    sta WRMPYA
    lda a:bench_b,x
    sta WRMPYB
    nop
    nop
    nop
    nop
    rep #$20
    .a16
    lda RDMPYL
    clc
    adc z:DP_ACC
    sta z:DP_ACC
    inx
    cpx #32
    bne @cpu_lp
    dec z:DP_REPS
    bne @cpu_rep
    lda z:DP_ACC
    sta a:W_CPU_SUM
    sep #$20
    .a8
    jsr latch_vct
    rep #$20
    .a16
    jsr delta_lines
    sta a:W_CPU_LINES
    sep #$20
    .a8

    ; --- 3. Software 8x8 shift-add (Mode-7-safe baseline) ---
    jsr poll_frame
    jsr latch_vct
    rep #$20
    .a16
    lda z:DP_TMP0
    sta z:DP_TMP1
    stz z:DP_ACC
    lda #8
    sta z:DP_REPS
@sw_rep:
    ldx #0
@sw_lp:
    sep #$20
    .a8
    lda a:bench_a,x
    sta z:DP_A
    stz z:DP_A+1
    lda a:bench_b,x
    sta z:DP_B
    rep #$20
    .a16
    ldy #8
@sw_bit:
    sep #$20
    .a8
    lsr z:DP_B
    rep #$20
    .a16
    bcc @sw_nc
    lda z:DP_ACC
    clc
    adc z:DP_A
    sta z:DP_ACC
@sw_nc:
    asl z:DP_A
    dey
    bne @sw_bit
    inx
    cpx #32
    bne @sw_lp
    dec z:DP_REPS
    bne @sw_rep
    lda z:DP_ACC
    sta a:W_SW_SUM
    sep #$20
    .a8
    jsr latch_vct
    rep #$20
    .a16
    jsr delta_lines
    sta a:W_SW_LINES
    sep #$20
    .a8

    lda #1
    sta a:W_BENCH_DONE
    rts
.endproc

.proc ascii_to_tile
    .a8
    cmp #' '
    beq @sp
    cmp #'A'
    bcc @chk_d
    cmp #'Z'+1
    bcs @sp
    sec
    sbc #'A'-1
    rts
@chk_d:
    cmp #'0'
    bcc @chk_s
    cmp #'9'+1
    bcs @chk_s
    sec
    sbc #'0'-27
    rts
@chk_s:
    cmp #':'
    beq @col
    cmp #'-'
    beq @dash
@sp:
    lda #0
    rts
@col:
    lda #37
    rts
@dash:
    lda #38
    rts
.endproc

.proc draw_rom_row
    .a8
    .i16
    rep #$20
    .a16
    tya
    asl
    asl
    asl
    asl
    asl
    asl
    tay
    sep #$20
    .a8
    lda #32
    sta z:DP_TMP0
@lp:
    lda a:studio_strs,x
    jsr ascii_to_tile
    rep #$20
    .a16
    and #$00ff
    ora z:DP_PAL_ATTR
    sta a:W_BG3_MAP,y
    sep #$20
    .a8
    inx
    iny
    iny
    dec z:DP_TMP0
    bne @lp
    rts
.endproc

.proc draw_reply_row
    .a8
    .i16
    rep #$20
    .a16
    tya
    asl
    asl
    asl
    asl
    asl
    asl
    tay
    sep #$20
    .a8
    ldx #0
@lp:
    lda a:W_REPLY_BUF,x
    jsr ascii_to_tile
    rep #$20
    .a16
    and #$00ff
    ora z:DP_PAL_ATTR
    sta a:W_BG3_MAP,y
    sep #$20
    .a8
    inx
    iny
    iny
    cpx #32
    bne @lp
    rts
.endproc

.proc dma_hud
    .a8
    .i16
    lda #$80
    sta VMAIN
    lda #$00
    sta VMADD
    lda #$10
    sta VMADD+1
    lda #$01
    sta $4300
    lda #$18
    sta $4301
    lda #<W_BG3_MAP
    sta $4302
    lda #>W_BG3_MAP
    sta $4303
    stz $4304
    lda #$00
    sta $4305
    lda #$08
    sta $4306
    lda #$01
    sta MDMAEN
    rts
.endproc

.proc refresh_hud
    .a8
    .i16
    rep #$20
    .a16
    ldx #0
    lda #$2000
@clr:
    sta a:W_BG3_MAP,x
    inx
    inx
    cpx #2048
    bne @clr
    lda #$2400              ; gold highlight
    sta z:DP_PAL_ATTR
    sep #$20
    .a8
    ldx #0
    ldy #2
    jsr draw_rom_row

    rep #$20
    .a16
    lda #$2000              ; cream ink
    sta z:DP_PAL_ATTR
    sep #$20
    .a8
    lda a:W_TAB
    inc a
    asl
    asl
    asl
    asl
    asl                     ; (tab+1) * 32
    rep #$20
    .a16
    and #$00ff
    tax
    sep #$20
    .a8
    ldy #6
    jsr draw_rom_row

    ldy #14
    jsr draw_reply_row

    lda #1
    sta a:W_HUD_DIRTY
    rts
.endproc

.proc reset
    .a8
    .i8
    sei
    clc
    xce
    cld
    rep #$30
    .a16
    .i16
    ldx #$01ff
    txs
    lda #0
    tcd
    phk
    plb

    lda #CANARY_VAL
    sta a:W_CANARY
    ldx #0
@clr:
    stz a:$0200,x
    inx
    inx
    cpx #$0200
    bne @clr

    lda #24
    sta a:W_CTX_USED
    lda #256
    sta a:W_CTX_BUDGET
    sep #$20
    .a8
    lda #1
    sta a:W_MODEL_ON
    lda #$80
    sta INIDISP
    ppu_quiet
    stz NMITIMEN
    stz HDMAEN

    ; Slate field ($2529), cream ink ($77BD), gold highlight ($1EFE)
    stz CGADD
    lda #$29
    sta CGDATA
    lda #$25
    sta CGDATA
    lda #$bd
    sta CGDATA
    lda #$77
    sta CGDATA
    lda #$fe
    sta CGDATA
    lda #$1e
    sta CGDATA
    lda #$bd
    sta CGDATA
    lda #$77
    sta CGDATA
    lda #$29
    sta CGDATA
    lda #$25
    sta CGDATA
    lda #$fe
    sta CGDATA
    lda #$1e
    sta CGDATA
    lda #$bd
    sta CGDATA
    lda #$77
    sta CGDATA
    lda #$fe
    sta CGDATA
    lda #$1e
    sta CGDATA

    ; DMA 2bpp font from studio_font (800 B) -> VRAM $0000
    lda #$80
    sta VMAIN
    stz VMADD
    stz VMADD+1
    lda #$01
    sta $4300
    lda #$18
    sta $4301
    lda #<studio_font
    sta $4302
    lda #>studio_font
    sta $4303
    stz $4304
    lda #$20
    sta $4305
    lda #$03
    sta $4306
    lda #$01
    sta MDMAEN

    lda #$09                ; Mode 1 (never Mode 7!)
    sta BGMODE
    lda #$10
    sta BG3SC
    stz BG34NBA
    stz BG3HOFS
    stz BG3HOFS
    stz BG3VOFS
    stz BG3VOFS
    lda #$04
    sta TM
    rep #$20
    .a16
    stz z:DP_LAST_PAD
    sep #$20
    .a8

    ldx #192
    jsr set_reply
    jsr refresh_hud
    jsr dma_hud
    stz a:W_HUD_DIRTY
    lda #$0f
    sta INIDISP
    lda #1
    sta a:W_READY
    lda #$81
    sta NMITIMEN

@main_loop:
    jsr poll_frame
    lda a:W_HUD_DIRTY
    beq @no_dma
    jsr dma_hud
    stz a:W_HUD_DIRTY
@no_dma:

    rep #$20
    .a16
    ; R ($0010): next tab
    lda z:DP_EDGE
    bit #$0010
    beq @chk_l
    sep #$20
    .a8
    lda a:W_TAB
    inc a
    and #$03
    sta a:W_TAB
    jsr refresh_hud
    jmp @main_loop

@chk_l:
    .a16
    ; L ($0020): prev tab
    lda z:DP_EDGE
    bit #$0020
    beq @chk_dn
    sep #$20
    .a8
    lda a:W_TAB
    dec a
    and #$03
    sta a:W_TAB
    jsr refresh_hud
    jmp @main_loop

@chk_dn:
    .a16
    ; UP ($0800): prev request (Tab 0) or prev skill (Tab 1)
    lda z:DP_EDGE
    bit #$0800
    beq @chk_dn_real
    sep #$20
    .a8
    lda a:W_TAB
    beq @up_req
    cmp #1
    bne @up_skip
    lda a:W_SKILL_IDX
    dec a
    and #$03
    sta a:W_SKILL_IDX
    bra @dn_ok
@up_req:
    lda a:W_REQ_IDX
    dec a
    and #$03
    sta a:W_REQ_IDX
    bra @dn_ok
@up_skip:
    jmp @main_loop

@chk_dn_real:
    .a16
    ; DOWN ($0400): cycle request (Tab 0) or skill (Tab 1)
    lda z:DP_EDGE
    bit #$0400
    beq @chk_sel
    sep #$20
    .a8
    lda a:W_TAB
    beq @dn_req
    cmp #1
    bne @up_skip
    lda a:W_SKILL_IDX
    inc a
    and #$03
    sta a:W_SKILL_IDX
    bra @dn_ok
@dn_req:
    lda a:W_REQ_IDX
    inc a
    and #$03
    sta a:W_REQ_IDX
@dn_ok:
    jsr refresh_hud
    jmp @main_loop

@chk_sel:
    .a16
    ; SELECT ($2000): toggle MODEL ON / MODEL OFF
    lda z:DP_EDGE
    bit #$2000
    beq @chk_b
    sep #$20
    .a8
    lda a:W_MODEL_ON
    eor #1
    sta a:W_MODEL_ON
    jsr refresh_hud
    jmp @main_loop

@chk_b:
    .a16
    ; B ($8000): cancel cleanly without side effects
    lda z:DP_EDGE
    bit #$8000
    beq @chk_a
    sep #$20
    .a8
    inc a:W_CANCEL_CNT
    ldx #224                ; "CANCELLED: STATE UNCHANGED      "
    jsr set_reply
    jsr refresh_hud
    jmp @main_loop

@chk_a:
    .a16
    ; A ($0080): execute active tab action
    lda z:DP_EDGE
    bit #$0080
    beq @idle
    sep #$20
    .a8
    lda a:W_TAB
    beq @do_scene
    cmp #1
    beq @do_skills
    cmp #3
    beq @do_bench
    jmp @main_loop
@do_scene:
    jsr run_scene_lookup
    jsr refresh_hud
    jmp @main_loop
@do_skills:
    jsr run_skill_call
    jsr refresh_hud
    jmp @main_loop
@do_bench:
    jsr run_mac_bench
    jsr refresh_hud
    jmp @main_loop
@idle:
    sep #$20
    .a8
    jmp @main_loop
.endproc

studio_strs:
    .byte "   SUPER AGENT STUDIO - LAB     " ; +0
    .byte "TAB 1: SCENE  LORE LOOKUP       " ; +32
    .byte "TAB 2: SKILLS CLOSED ALLOWLIST  " ; +64
    .byte "TAB 3: CONTEXT 256-POS BUDGET   " ; +96
    .byte "TAB 4: BENCH  WAVE 1 PER-MAC    " ; +128

rom_replies:
    .byte "SRC 1: LAMP LIT AT DUSK         " ; +0
    .byte "SRC 2: FERRY SAILS AT SIX       " ; +32
    .byte "SRC 3: BELL ON SOUTH PIER       " ; +64
    .byte "REFUSED: NO MATCHING SOURCE     " ; +96
    .byte "REFUSED: DISALLOWED TOOL CALL   " ; +128
    .byte "CALC_MUL 37 X 12 = 444          " ; +160
    .byte "READY: L/R TABS  A RUN  B CANCEL" ; +192
    .byte "CANCELLED: STATE UNCHANGED      " ; +224

bench_a:
    .byte 3,7,11,5,9,13,2,8,6,14,4,12,1,15,10,16
    .byte 5,9,3,11,7,15,4,12,8,2,14,6,13,1,16,10
bench_b:
    .byte 4,6,8,10,12,3,5,7,9,11,13,2,14,6,8,4
    .byte 7,5,9,3,11,8,6,4,10,12,2,14,5,9,7,3

.byte "T4S-AGENT-STUDIO-FONT",0
studio_font: .res 800

.segment "HEADER"
    .byte "SUPER AGENT STUDIO   "
    .byte $20, $00, $05, $00, $01, $00, $00
    .word 0, 0

.segment "VECTORS"
    .word 0, 0, rti_stub, rti_stub, rti_stub, nmi_handler, 0, rti_stub
    .word 0, 0, rti_stub, 0, rti_stub, nmi_handler, reset, rti_stub
