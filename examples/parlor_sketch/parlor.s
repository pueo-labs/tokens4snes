; Parlor Sketch (#168): first playable drawing-room guessing game hosted by Wren.
; Original 65816 assembly. Builds cleanly on both:
;   - 4 MiB FastROM HiROM ($31, cfg/hirom4m.cfg): SCENE_BANK=$C5
;   - 6 MiB FastROM ExHiROM ($35, D24, cfg/exhirom6m.cfg, -D PARLOR_EXHIROM):
;     hot code & active graphics in lower FastROM ($80/$C1-$C4), cold 8-scene
;     gallery/caption archive in upper SlowROM ($41).
;
; Aesthetic: Mode 1 (BG1/BG2 4bpp scenes + BG3 2bpp high-priority parlor panel +
; 4bpp OBJ subjects + HDMA sky). Period parlor wallpaper green panel, charcoal &
; warm cream ink, gilt highlight frame, hardware MOSAIC ($2106) staged reveal.
; Controls: 100% playable with one standard SNES pad (no Mouse or Multitap needed).
;   Title:   A = It Draws, X = Fix It, SELECT = cycle Skill (1..3)
;   It Draws: UP/DOWN = move choice, A = buzz / next round, X = Fix It, B = title
;   Fix It:   UP/DOWN = move repair, A = apply fix / next flaw, B = title
; Mode-7 safe: zero writes to $211B-$2120 or $4202/$4203.

.p816
.smart
.include "hw.inc"
.include "ppu_init.inc"

RDNMI        = $4210
HVBJOY       = $4212
JOY1L        = $4218

KIT0_BANK    = $c1          ; COAST bgchr ($0000) & objchr ($8000)
FONT_BANK    = $c4          ; 2bpp parlor lettering (50 tiles = 800 B at $0000)
SRAM_BASE    = $b06000      ; 32 KiB battery SRAM on both HiROM 4M and ExHiROM 6M

; Scene record layout (4,096 B per scene, 8 scenes = 32 KiB at SCENE_BANK:round*$1000):
SC_BG1       = $0000        ; 1,280 B (20 rows x 32 cols x 2 B)
SC_BG2       = $0500        ; 1,280 B
SC_CGRAM     = $0a00        ; 512 B (256 x BGR555)
SC_OAM       = $0c00        ; 544 B
SC_SKY       = $0e20        ; 256 B (HDMA channel 7 sky + parlor wallpaper green panel)
SC_KIT       = $0f20        ; u8 (0..2)
SC_ANS       = $0f21        ; u8 (0..5 correct choice index)
SC_BGCHR_LEN = $0f22        ; u16
SC_OBJCHR_LEN= $0f24        ; u16
SC_CHOICES   = $0f26        ; 6 x 32 B = 192 B ASCII choice labels

; Direct page ($20..$5F, D=$0000)
DP_LAST_PAD  = $20          ; u16
DP_EDGE      = $22          ; u16
DP_PTR_LO    = $24          ; 24-bit pointer into SCENE_BANK
DP_PTR_HI    = $25
DP_PTR_BK    = $26
DP_TMP0      = $28          ; u16
DP_TMP1      = $2a          ; u16
DP_TMP2      = $2c          ; u16
DP_SCENE_OFF = $2e          ; u16 = round * $1000
DP_PAL_ATTR  = $30          ; u16 BG3 palette attr ($2000 = pal0 cream, $2400 = pal1 gilt)

; WRAM status & game state ($0200..$023F; verified by parlor-check)
W_READY      = $0200        ; u8 : 1 when initialized
W_MODE       = $0201        ; u8 : 0=title, 1=ItDraws, 2=FixIt
W_ROUND      = $0202        ; u8 : 0..7 active ItDraws round
W_STAGE      = $0203        ; u8 : 0=WASH($F3), 1=FAR($73), 2=NEAR($33), 3=FINAL($00)
W_MOSAIC     = $0204        ; u8 : active $2106 mosaic register value
W_CURSOR     = $0205        ; u8 : 0..5 (ItDraws) or 0..3 (FixIt)
W_SOLVED     = $0206        ; u8 : 1 if current round buzzed right / solved
W_SKILL      = $0207        ; u8 : 1..3 (reveal speed: 1=fast 18f, 2=med 30f, 3=slow 48f)
W_SCORE      = $0208        ; u16: current score
W_BEST_SCORE = $020a        ; u16: best score persisted in battery SRAM
W_CORRECT    = $020c        ; u8 : ItDraws correct count
W_WRONG      = $020d        ; u8 : ItDraws wrong count
W_FIX_IDX    = $020e        ; u8 : 0..3 current FixIt critic puzzle
W_FIX_OK     = $020f        ; u8 : FixIt puzzles solved
W_STAGE_CNT  = $0210        ; u16: frames elapsed in current stage
W_NMI_CNT    = $0212        ; u16: VBlank NMI counter
W_SRAM_OK    = $0214        ; u8 : 1 if cold boot loaded valid SRAM record
W_BOARD_KIND = $0215        ; u8 : 4 = HiROM 4M, 6 = ExHiROM 6M
W_TM_CUR     = $0216        ; u8 : active TM register value
W_HDMA_ON    = $0217        ; u8 : 1 if HDMA sky active
W_FEEDBACK   = $0218        ; u8 : 0=none, 1=right, 2=wrong, 3=fixed

; WRAM mirrors ($0600..$17FF)
W_SKY_HDMA   = $0600        ; 256 B HDMA sky + parlor panel table (bank $7E)
W_BG3_MAP    = $1000        ; 2,048 B BG3 32x32 tilemap mirror

.segment "CODE"

.proc rti_stub
    rti
.endproc

.proc nmi_handler
    rep #$20
    .a16
    pha
    phb
    sep #$20
    .a8
    lda #$00
    pha
    plb
    lda RDNMI
    rep #$20
    .a16
    inc a:W_NMI_CNT
    plb
    pla
    rti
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
    sep #$20
    .a8
    lda #$01
    sta $420d               ; FastROM MEMSEL=1
    lda #$80
    sta INIDISP
    ppu_quiet
    stz NMITIMEN
    stz HDMAEN
.ifdef PARLOR_EXHIROM
    jml f:fast_entry
.else
    jml f:fast_entry + $800000
.endif
.endproc

marker_str:
    .byte "TOKENS4SNES-PARLOR-SKETCH",0

.ifdef PARLOR_EXHIROM
.segment "FASTCODE"
.endif

; Wait for next VBlank NMI and auto-joypad finish, then compute rising button edges.
; Entry/Exit: A8, I16, DBR=$80 (or $00). Updates DP_EDGE and DP_LAST_PAD.
.proc poll_frame
    .a8
    .i16
    rep #$20
    .a16
    lda a:W_NMI_CNT
@wait_nmi:
    cmp a:W_NMI_CNT
    beq @wait_nmi
    sep #$20
    .a8
@joy_busy:
    lda HVBJOY
    and #$01
    bne @joy_busy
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

; Wait for VBlank start (safe for short DMA updates when screen is active).
.proc wait_vbl_dma
    .a8
    .i16
    rep #$20
    .a16
    lda a:W_NMI_CNT
@spin:
    cmp a:W_NMI_CNT
    beq @spin
    sep #$20
    .a8
    rts
.endproc

; Load persistent best score & skill byte from $B0:6000 (32 KiB SRAM).
.proc parlor_sram_load
    .a8
    .i16
    stz a:W_SRAM_OK
    lda f:SRAM_BASE
    cmp #'P'
    bne @def
    lda f:SRAM_BASE+1
    cmp #'S'
    bne @def
    lda f:SRAM_BASE+2
    cmp #'0'
    bne @def
    lda f:SRAM_BASE+3
    cmp #'1'
    bne @def
    ; Verify simple 16-bit XOR+sum checksum over bytes 0..10.
    rep #$20
    .a16
    lda #$a55a
    ldx #0
@sum:
    clc
    adc f:SRAM_BASE,x
    inx
    inx
    cpx #10
    bne @sum
    cmp f:SRAM_BASE+10
    sep #$20
    .a8
    bne @def
    rep #$20
    .a16
    lda f:SRAM_BASE+4
    sta a:W_BEST_SCORE
    sep #$20
    .a8
    lda f:SRAM_BASE+6
    beq @def_sk
    cmp #4
    bcs @def_sk
    sta a:W_SKILL
    bra @ok
@def_sk:
    lda #1
    sta a:W_SKILL
@ok:
    lda #1
    sta a:W_SRAM_OK
    rts
@def:
    lda #1
    sta a:W_SKILL
    rts
.endproc

; Save best score & skill byte to $B0:6000 (atomic invalidation -> body -> magic).
.proc parlor_sram_save
    .a8
    .i16
    rep #$20
    .a16
    lda a:W_SCORE
    cmp a:W_BEST_SCORE
    bcc @keep_best
    sta a:W_BEST_SCORE
@keep_best:
    sep #$20
    .a8
    ; Invalidate magic byte 0 first.
    lda #0
    sta f:SRAM_BASE
    lda #'S'
    sta f:SRAM_BASE+1
    lda #'0'
    sta f:SRAM_BASE+2
    lda #'1'
    sta f:SRAM_BASE+3
    rep #$20
    .a16
    lda a:W_BEST_SCORE
    sta f:SRAM_BASE+4
    sep #$20
    .a8
    lda a:W_SKILL
    sta f:SRAM_BASE+6
    lda a:W_ROUND
    sta f:SRAM_BASE+7
    lda a:W_CORRECT
    sta f:SRAM_BASE+8
    lda a:W_FIX_OK
    sta f:SRAM_BASE+9
    ; Write checksum BEFORE final commit magic byte 'P' at SRAM_BASE+0.
    rep #$20
    .a16
    lda #$a55a
    clc
    adc #(('S' << 8) | 'P')
    ldx #2
@sum:
    clc
    adc f:SRAM_BASE,x
    inx
    inx
    cpx #10
    bne @sum
    sta f:SRAM_BASE+10
    sep #$20
    .a8
    lda #'P'
    sta f:SRAM_BASE
    rts
.endproc

; Convert ASCII byte in A (A8) to BG3 tile word (in A16) with DP_PAL_ATTR.
; Scene Composer 2bpp font: 0=blank, 1..26=A..Z, 27..36=0..9, 37='.', 38=':', 39='>', 48='\'', 49=','.
.proc ascii_to_tile16
    .a8
    .i16
    cmp #'A'
    bcc @chk_dig
    cmp #'Z'+1
    bcs @blank
    sec
    sbc #('A' - 1)
    bra @emit
@chk_dig:
    cmp #'0'
    bcc @chk_punc
    cmp #'9'+1
    bcs @chk_punc
    sec
    sbc #('0' - 27)
    bra @emit
@chk_punc:
    cmp #'.'
    beq @dot
    cmp #':'
    beq @colon
    cmp #'>'
    beq @gt
    cmp #','
    beq @comma
    cmp #39
    beq @apos
@blank:
    lda #0
    bra @emit
@dot:
    lda #37
    bra @emit
@colon:
    lda #38
    bra @emit
@gt:
    lda #39
    bra @emit
@apos:
    lda #48
    bra @emit
@comma:
    lda #49
@emit:
    rep #$20
    .a16
    and #$00ff
    ora z:DP_PAL_ATTR
    rts
.endproc

; Clear W_BG3_MAP (2048 B = 1024 words). Entry/Exit: A8, I16.
.proc clear_bg3
    .a8
    .i16
    rep #$20
    .a16
    ldx #0
@lp:
    stz a:W_BG3_MAP,x
    inx
    inx
    cpx #2048
    bne @lp
    sep #$20
    .a8
    rts
.endproc

; Write NUL-terminated ASCII string at (bank 80 / current DBR : X) into W_BG3_MAP at byte offset Y.
; Entry/Exit: A8, I16. Uses DP_PAL_ATTR.
.proc put_str_bg3
    .a8
    .i16
@lp:
    lda a:0,x
    beq @done
    phx
    jsr ascii_to_tile16     ; returns A16
    .a16
    sta a:W_BG3_MAP,y
    iny
    iny
    sep #$20
    .a8
    plx
    inx
    bra @lp
@done:
    rts
.endproc

; Write decimal u16 (0..9999) in DP_TMP0 as 4 digits at W_BG3_MAP offset Y. Entry/Exit: A8, I16.
.proc put_dec4_bg3
    .a8
    .i16
    ldx #0
@dloop:
    rep #$20
    .a16
    lda z:DP_TMP0
    stz z:DP_TMP1
@sub:
    cmp dec_pow10,x
    bcc @emit_d
    sec
    sbc dec_pow10,x
    inc z:DP_TMP1
    bra @sub
@emit_d:
    sta z:DP_TMP0
    lda z:DP_TMP1
    clc
    adc #27
    ora z:DP_PAL_ATTR
    ldy z:DP_TMP2
    sta a:W_BG3_MAP,y
    iny
    iny
    sty z:DP_TMP2
    inx
    inx
    cpx #8
    bne @dloop
    sep #$20
    .a8
    rts
dec_pow10:
    .word 1000, 100, 10, 1
.endproc

; DMA W_BG3_MAP (2048 B) to VRAM $5800 during VBlank. Entry/Exit: A8, I16.
.proc upload_bg3_vbl
    .a8
    .i16
    jsr wait_vbl_dma
    lda #$80
    sta VMAIN
    ldx #$5800
    stx VMADD
    lda #$01
    sta $4300
    lda #$18
    sta $4301
    ldx #W_BG3_MAP
    stx $4302
    stz $4304
    ldx #2048
    stx $4305
    lda #$01
    sta $420b
    rts
.endproc

; Apply MOSAIC ($2106) and TM ($212C) for current W_STAGE (0..3). Entry/Exit: A8, I16.
.proc apply_reveal_stage
    .a8
    .i16
    lda a:W_STAGE
    and #$03
    rep #$20
    .a16
    and #$0003
    tax
    sep #$20
    .a8
    lda stage_mosaic_tbl,x
    sta a:W_MOSAIC
    sta MOSAIC
    lda stage_tm_tbl,x
    sta a:W_TM_CUR
    sta TM
    rts
stage_mosaic_tbl:
    .byte $f3, $73, $33, $00    ; 16x16 wash, 8x8 far, 4x4 near, 1x1 crisp final (BG1+BG2 only!)
stage_tm_tbl:
    .byte $06, $07, $17, $17    ; BG2+BG3, BG1+BG2+BG3, BG1+BG2+BG3+OBJ, full
.endproc

; Load Scene `W_ROUND` (0..7) from SCENE_BANK into VRAM, CGRAM, OAM, and HDMA sky.
; Uses forced blank cleanly, then restores display at Stage 0 mosaic! Entry/Exit: A8, I16.
.proc load_round_scene
    .a8
    .i16
    lda #$80
    sta INIDISP
    stz HDMAEN
    stz a:W_HDMA_ON

    ; Compute DP_SCENE_OFF = (W_ROUND & 7) * $1000.
    lda a:W_ROUND
    and #$07
    asl a
    asl a
    asl a
    asl a                   ; high byte = round * $10
    sta z:DP_SCENE_OFF+1
    stz z:DP_SCENE_OFF

    ; Read kit_id, bgchr_len, objchr_len from scene record via 24-bit DP pointer.
    rep #$20
    .a16
    lda z:DP_SCENE_OFF
    sta z:DP_PTR_LO
    sep #$20
    .a8
    lda scene_bank_byte
    sta z:DP_PTR_BK
    ldy #SC_KIT
    lda [DP_PTR_LO],y
    clc
    adc #KIT0_BANK
    sta z:DP_TMP2           ; kit ROM bank ($C1, $C2, or $C3)
    rep #$20
    .a16
    ldy #SC_BGCHR_LEN
    lda [DP_PTR_LO],y
    sta z:DP_TMP0
    ldy #SC_OBJCHR_LEN
    lda [DP_PTR_LO],y
    sta z:DP_TMP1
    sep #$20
    .a8

    ; 1. DMA kit BG 4bpp CHR -> VRAM $0000.
    lda #$80
    sta VMAIN
    ldx #$0000
    stx VMADD
    lda #$01
    sta $4300
    lda #$18
    sta $4301
    ldx #$0000
    stx $4302
    lda z:DP_TMP2
    sta $4304
    ldx z:DP_TMP0
    stx $4305
    lda #$01
    sta $420b

    ; 2. DMA kit OBJ 4bpp CHR -> VRAM $6000.
    ldx #$6000
    stx VMADD
    ldx #$8000
    stx $4302
    lda z:DP_TMP2
    sta $4304
    ldx z:DP_TMP1
    stx $4305
    lda #$01
    sta $420b

    ; 3. DMA Scene BG1 map (1,280 B) -> VRAM $5000.
    ldx #$5000
    stx VMADD
    rep #$20
    .a16
    lda z:DP_SCENE_OFF
    clc
    adc #SC_BG1
    tax
    sep #$20
    .a8
    stx $4302
    lda scene_bank_byte
    sta $4304
    ldx #1280
    stx $4305
    lda #$01
    sta $420b

    ; 4. DMA Scene BG2 map (1,280 B) -> VRAM $5400.
    ldx #$5400
    stx VMADD
    rep #$20
    .a16
    lda z:DP_SCENE_OFF
    clc
    adc #SC_BG2
    tax
    sep #$20
    .a8
    stx $4302
    lda scene_bank_byte
    sta $4304
    ldx #1280
    stx $4305
    lda #$01
    sta $420b

    ; 5. DMA Scene CGRAM (512 B) -> CGRAM $00.
    stz CGADD
    lda #$00
    sta $4300
    lda #$22
    sta $4301
    rep #$20
    .a16
    lda z:DP_SCENE_OFF
    clc
    adc #SC_CGRAM
    tax
    sep #$20
    .a8
    stx $4302
    lda scene_bank_byte
    sta $4304
    ldx #512
    stx $4305
    lda #$01
    sta $420b

    ; 6. DMA Scene OAM (544 B) -> OAM $0000.
    stz $2102
    stz $2103
    lda #$00
    sta $4300
    lda #$04
    sta $4301
    rep #$20
    .a16
    lda z:DP_SCENE_OFF
    clc
    adc #SC_OAM
    tax
    sep #$20
    .a8
    stx $4302
    lda scene_bank_byte
    sta $4304
    ldx #544
    stx $4305
    lda #$01
    sta $420b

    ; 7. Copy 256-byte HDMA sky + parlor wallpaper panel table into WRAM W_SKY_HDMA.
    rep #$20
    .a16
    lda z:DP_SCENE_OFF
    clc
    adc #SC_SKY
    sta z:DP_PTR_LO
    sep #$20
    .a8
    lda scene_bank_byte
    sta z:DP_PTR_BK
    ldy #0
@cp_sky:
    lda [DP_PTR_LO],y
    sta a:W_SKY_HDMA,y
    iny
    cpy #256
    bne @cp_sky

    ; Configure HDMA ch7 (2-regs-write-twice to $2121/$2122 CGADD/CGDATA).
    lda #$03
    sta $4370
    lda #$21
    sta $4371
    ldx #W_SKY_HDMA
    stx $4372
    lda #$7e
    sta $4374

    ; Reset stage to 0 (WASH) and draw initial BG3 choices panel.
    stz a:W_STAGE
    stz a:W_CURSOR
    stz a:W_SOLVED
    stz a:W_FEEDBACK
    rep #$20
    .a16
    stz a:W_STAGE_CNT
    sep #$20
    .a8
    jsr draw_itdraws_panel
    jsr apply_reveal_stage

    ; Enable HDMA ch7 inside VBlank, then turn display on cleanly.
    jsr wait_vbl_dma
    lda #$80
    sta HDMAEN
    lda #1
    sta a:W_HDMA_ON
    lda #$0f
    sta INIDISP
    rts
.endproc

; Render the BG3 parlor panel (rows 20..27) for It Draws. Entry/Exit: A8, I16.
.proc draw_itdraws_panel
    .a8
    .i16
    jsr clear_bg3

    ; Wren's signature on row 18 col 26 in cream ink (matches Scene Composer exact viewport).
    rep #$20
    .a16
    lda #$2000
    sta z:DP_PAL_ATTR
    sep #$20
    .a8
    ldx #(str_wren & $ffff)
    ldy #(18*64 + 52)
    jsr put_str_bg3

    ; Row 20: gilt header "R1 S1  SCORE 0000" (palette 1 = gilt $2400).
    rep #$20
    .a16
    lda #$2400
    sta z:DP_PAL_ATTR
    sep #$20
    .a8
    ldx #(str_rd_hdr & $ffff)
    ldy #(20*64 + 4)
    jsr put_str_bg3

    ; Stamp round digit (1..8) at row 20 col 4, stage digit (1..4) at col 8.
    lda a:W_ROUND
    and #$07
    clc
    adc #28                 ; tile '1'..'8'
    rep #$20
    .a16
    and #$00ff
    ora z:DP_PAL_ATTR
    sta a:W_BG3_MAP+(20*64 + 8)
    sep #$20
    .a8
    lda a:W_STAGE
    and #$03
    clc
    adc #28
    rep #$20
    .a16
    and #$00ff
    ora z:DP_PAL_ATTR
    sta a:W_BG3_MAP+(20*64 + 16)

    ; Score 4 digits at row 20 col 18.
    lda a:W_SCORE
    sta z:DP_TMP0
    lda #(20*64 + 36)
    sta z:DP_TMP2
    sep #$20
    .a8
    jsr put_dec4_bg3

    ; Feedback badge at row 20 col 23 if solved or wrong.
    lda a:W_FEEDBACK
    cmp #1
    bne @chk_wrong
    ldx #(str_right & $ffff)
    ldy #(20*64 + 46)
    jsr put_str_bg3
    bra @draw_choices
@chk_wrong:
    cmp #2
    bne @draw_choices
    ldx #(str_retry & $ffff)
    ldy #(20*64 + 46)
    jsr put_str_bg3

@draw_choices:
    ; Draw 6 multiple-choice captions on rows 21..26 from SCENE_BANK:DP_SCENE_OFF+SC_CHOICES.
    rep #$20
    .a16
    lda z:DP_SCENE_OFF
    clc
    adc #SC_CHOICES
    sta z:DP_PTR_LO
    sep #$20
    .a8
    lda scene_bank_byte
    sta z:DP_PTR_BK

    stz z:DP_TMP1           ; choice index 0..5
@ch_loop:
    lda z:DP_TMP1
    cmp #6
    bcs @done_ch
    ; Choose palette: gilt ($2400) for selected cursor row, warm cream ($2000) otherwise.
    cmp a:W_CURSOR
    bne @not_sel
    rep #$20
    .a16
    lda #$2400
    sta z:DP_PAL_ATTR
    bra @row_off
@not_sel:
    rep #$20
    .a16
    lda #$2000
    sta z:DP_PAL_ATTR
@row_off:
    ; Map row byte offset = (21 + choice) * 64 + 4.
    lda z:DP_TMP1
    and #$00ff
    clc
    adc #21
    asl a
    asl a
    asl a
    asl a
    asl a
    asl a                   ; * 64
    clc
    adc #4
    sta z:DP_TMP2           ; row col 2 byte offset
    tay
    sep #$20
    .a8
    ; Put '>' marker in col 2 if selected.
    lda z:DP_TMP1
    cmp a:W_CURSOR
    bne @no_gt
    rep #$20
    .a16
    lda #(39 | $2400)       ; gilt '>'
    sta a:W_BG3_MAP,y
    sep #$20
    .a8
@no_gt:
    iny
    iny
    iny
    iny                     ; start text at col 4
    ldx #0
@ch_txt:
    cpx #26
    bcs @next_ch
    phy
    txy
    lda [DP_PTR_LO],y
    ply
    beq @next_ch
    phx
    jsr ascii_to_tile16     ; A16
    .a16
    sta a:W_BG3_MAP,y
    iny
    iny
    sep #$20
    .a8
    plx
    inx
    bra @ch_txt

@next_ch:
    rep #$20
    .a16
    lda z:DP_PTR_LO
    clc
    adc #32
    sta z:DP_PTR_LO
    sep #$20
    .a8
    inc z:DP_TMP1
    jmp @ch_loop

@done_ch:
    jsr upload_bg3_vbl
    rts
.endproc

; Render Title screen (MODE=0) in parlor wallpaper green + cream + gilt.
.proc show_title
    .a8
    .i16
    lda #$80
    sta INIDISP
    stz HDMAEN
    stz a:W_HDMA_ON
    stz MOSAIC
    stz a:W_MOSAIC
    stz a:W_MODE
    lda #$04
    sta TM
    sta a:W_TM_CUR

    ; Set CGRAM 0 = parlor wallpaper green ($1965), pal0 = cream, pal1 = gilt.
    stz CGADD
    ldx #0
@pal:
    lda parlor_title_pal,x
    sta CGDATA
    inx
    cpx #16
    bne @pal

    jsr clear_bg3
    rep #$20
    .a16
    lda #$2400
    sta z:DP_PAL_ATTR
    sep #$20
    .a8
    ldx #(str_title & $ffff)
    ldy #(5*64 + 14)
    jsr put_str_bg3

    rep #$20
    .a16
    lda #$2000
    sta z:DP_PAL_ATTR
    sep #$20
    .a8
    ldx #(str_host & $ffff)
    ldy #(8*64 + 10)
    jsr put_str_bg3
    ldx #(str_opt1 & $ffff)
    ldy #(13*64 + 10)
    jsr put_str_bg3
    ldx #(str_opt2 & $ffff)
    ldy #(15*64 + 10)
    jsr put_str_bg3
    ldx #(str_opt3 & $ffff)
    ldy #(17*64 + 10)
    jsr put_str_bg3
    ldx #(str_best & $ffff)
    ldy #(21*64 + 10)
    jsr put_str_bg3

    ; Print skill digit (1..3) and best score (4 digits).
    lda a:W_SKILL
    clc
    adc #27
    rep #$20
    .a16
    and #$00ff
    ora #$2400
    sta a:W_BG3_MAP+(17*64 + 46)
    lda a:W_BEST_SCORE
    sta z:DP_TMP0
    lda #(21*64 + 34)
    sta z:DP_TMP2
    sep #$20
    .a8
    jsr put_dec4_bg3

    ; DMA BG3 map immediately while in forced blank, then turn screen on.
    lda #$80
    sta VMAIN
    ldx #$5800
    stx VMADD
    lda #$01
    sta $4300
    lda #$18
    sta $4301
    ldx #W_BG3_MAP
    stx $4302
    stz $4304
    ldx #2048
    stx $4305
    lda #$01
    sta $420b
    lda #$0f
    sta INIDISP
    rts
.endproc

; Render Fix It screen (MODE=2): Wren's #75 exact critic clue + 4 repair actions.
.proc draw_fixit_screen
    .a8
    .i16
    jsr clear_bg3
    rep #$20
    .a16
    lda #$2400
    sta z:DP_PAL_ATTR
    sep #$20
    .a8
    ldx #(str_fix_hdr & $ffff)
    ldy #(4*64 + 8)
    jsr put_str_bg3

    ; Critic complaint clue from table indexed by W_FIX_IDX (0..3).
    lda a:W_FIX_IDX
    and #$03
    asl a
    rep #$20
    .a16
    and #$00ff
    tax
    lda fix_clue_ptrs,x
    tax
    sep #$20
    .a8
    ldy #(8*64 + 8)
    jsr put_str_bg3

    ; 4 repair choices on rows 12, 14, 16, 18.
    stz z:DP_TMP1
@fx_lp:
    lda z:DP_TMP1
    cmp #4
    bcs @fx_fb
    cmp a:W_CURSOR
    bne @fx_n
    rep #$20
    .a16
    lda #$2400
    sta z:DP_PAL_ATTR
    bra @fx_pos
@fx_n:
    rep #$20
    .a16
    lda #$2000
    sta z:DP_PAL_ATTR
@fx_pos:
    lda z:DP_TMP1
    and #$00ff
    asl a
    clc
    adc #12
    asl a
    asl a
    asl a
    asl a
    asl a
    asl a
    clc
    adc #8
    tay
    sep #$20
    .a8
    lda z:DP_TMP1
    cmp a:W_CURSOR
    bne @fx_nogt
    rep #$20
    .a16
    lda #(39 | $2400)
    sta a:W_BG3_MAP,y
    sep #$20
    .a8
@fx_nogt:
    iny
    iny
    iny
    iny
    lda z:DP_TMP1
    asl a
    rep #$20
    .a16
    and #$00ff
    tax
    lda fix_opt_ptrs,x
    tax
    sep #$20
    .a8
    jsr put_str_bg3
    inc z:DP_TMP1
    bra @fx_lp

@fx_fb:
    lda a:W_FEEDBACK
    cmp #3
    beq @fx_ok
    cmp #2
    bne @fx_up
    rep #$20
    .a16
    lda #$2400
    sta z:DP_PAL_ATTR
    sep #$20
    .a8
    ldx #(str_fix_bad & $ffff)
    ldy #(22*64 + 8)
    jsr put_str_bg3
    bra @fx_up
@fx_ok:
    rep #$20
    .a16
    lda #$2400
    sta z:DP_PAL_ATTR
    sep #$20
    .a8
    ldx #(str_fixed & $ffff)
    ldy #(22*64 + 8)
    jsr put_str_bg3
@fx_up:
    jsr upload_bg3_vbl
    rts
.endproc

.proc enter_fixit
    .a8
    .i16
    lda #$80
    sta INIDISP
    stz HDMAEN
    stz a:W_HDMA_ON
    stz MOSAIC
    stz a:W_MOSAIC
    lda #2
    sta a:W_MODE
    stz a:W_CURSOR
    stz a:W_SOLVED
    stz a:W_FEEDBACK
    lda #$04
    sta TM
    sta a:W_TM_CUR
    stz CGADD
    ldx #0
@pal:
    lda parlor_title_pal,x
    sta CGDATA
    inx
    cpx #16
    bne @pal
    jsr draw_fixit_screen
    lda #$0f
    sta INIDISP
    rts
.endproc

; --- Main entry in FastROM bank $80 ---
.proc fast_entry
    .a8
    .i16
    lda #$80
    pha
    plb                     ; DBR = $80 (FastROM system mirror + low WRAM + PPU)

    ; Zero direct page $20..$5F and status $0200..$023F.
    ldx #$20
@zdp:
    stz a:$0000,x
    inx
    cpx #$60
    bne @zdp
    ldx #0
@zst:
    stz a:W_READY,x
    inx
    cpx #$40
    bne @zst

    ldx #$ffff
    stx z:DP_LAST_PAD

.ifdef PARLOR_EXHIROM
    lda #6
.else
    lda #4
.endif
    sta a:W_BOARD_KIND

    ; Configure Mode 1 matching Scene Composer VRAM addresses cleanly.
    lda #$09
    sta BGMODE
    lda #$50
    sta BG1SC
    lda #$54
    sta BG2SC
    lda #$58
    sta BG3SC
    stz BG12NBA
    lda #$04
    sta BG34NBA
    lda #$63
    sta OBJSEL
    ldx #0
@scroll:
    stz BG1HOFS,x
    stz BG1HOFS,x
    lda #$ff
    sta BG1VOFS,x
    stz BG1VOFS,x
    inx
    inx
    cpx #6
    bne @scroll
    stz TS

    ; Upload 2bpp parlor lettering (800 B from FONT_BANK:$0000 -> VRAM $4000).
    lda #$80
    sta VMAIN
    ldx #$4000
    stx VMADD
    lda #$01
    sta $4300
    lda #$18
    sta $4301
    ldx #$0000
    stx $4302
    lda #FONT_BANK
    sta $4304
    ldx #800
    stx $4305
    lda #$01
    sta $420b

    jsr parlor_sram_load
    jsr show_title
    lda #1
    sta a:W_READY
    lda #$81
    sta NMITIMEN
    cli

; --- Main interactive loop ---
@main_loop:
    jsr poll_frame
    lda a:W_MODE
    beq @mode_title
    cmp #1
    beq @mode_itdraws_jmp
    jmp @mode_fixit
@mode_itdraws_jmp:
    jmp @mode_itdraws

; --- MODE 0: Title ---
@mode_title:
    rep #$20
    .a16
    lda z:DP_EDGE
    bit #$0080              ; A -> start It Draws
    beq @t_chk_x
    sep #$20
    .a8
    lda #1
    sta a:W_MODE
    stz a:W_ROUND
    jsr load_round_scene
    jmp @main_loop
@t_chk_x:
    .a16
    bit #$0040              ; X -> start Fix It
    beq @t_chk_sel
    sep #$20
    .a8
    stz a:W_FIX_IDX
    jsr enter_fixit
    jmp @main_loop
@t_chk_sel:
    .a16
    bit #$2000              ; SELECT -> cycle skill 1..3
    beq @t_done
    sep #$20
    .a8
    lda a:W_SKILL
    inc a
    cmp #4
    bcc @t_sk
    lda #1
@t_sk:
    sta a:W_SKILL
    jsr parlor_sram_save
    jsr show_title
    jmp @main_loop
@t_done:
    sep #$20
    .a8
    jmp @main_loop

; --- MODE 1: It Draws (Staged MOSAIC reveal + 6-choice buzzing) ---
@mode_itdraws:
    ; If not solved yet and stage < 3, tick reveal timer.
    lda a:W_SOLVED
    bne @id_input
    lda a:W_STAGE
    cmp #3
    bcs @id_input
    rep #$20
    .a16
    inc a:W_STAGE_CNT
    sep #$20
    .a8
    lda a:W_SKILL
    dec a
    and #$03
    asl a
    rep #$20
    .a16
    and #$00ff
    tax
    lda a:W_STAGE_CNT
    cmp skill_frames_tbl,x
    sep #$20
    .a8
    bcc @id_input
    rep #$20
    .a16
    stz a:W_STAGE_CNT
    sep #$20
    .a8
    inc a:W_STAGE
    jsr apply_reveal_stage
    jsr draw_itdraws_panel

@id_input:
    rep #$20
    .a16
    lda z:DP_EDGE
    bit #$8000              ; B -> title
    beq @id_chk_x
    sep #$20
    .a8
    jsr show_title
    jmp @main_loop
@id_chk_x:
    .a16
    bit #$0040              ; X -> Fix It
    beq @id_chk_down
    sep #$20
    .a8
    jsr enter_fixit
    jmp @main_loop
@id_chk_down:
    .a16
    bit #$0400              ; DOWN -> next choice
    beq @id_chk_up
    sep #$20
    .a8
    lda a:W_SOLVED
    beq @id_dn_ok
    jmp @main_loop
@id_dn_ok:
    lda a:W_CURSOR
    inc a
    cmp #6
    bcc @id_set_c
    lda #0
@id_set_c:
    sta a:W_CURSOR
    jsr draw_itdraws_panel
    jmp @main_loop
@id_chk_up:
    .a16
    bit #$0800              ; UP -> prev choice
    beq @id_chk_a
    sep #$20
    .a8
    lda a:W_SOLVED
    beq @id_up_ok
    jmp @main_loop
@id_up_ok:
    lda a:W_CURSOR
    bne @id_dec_c
    lda #6
@id_dec_c:
    dec a
    sta a:W_CURSOR
    jsr draw_itdraws_panel
    jmp @main_loop
@id_chk_a:
    .a16
    bit #$0080              ; A -> buzz or advance round
    bne @id_a_ok
    jmp @id_done16
@id_a_ok:
    sep #$20
    .a8
    lda a:W_SOLVED
    beq @id_buzz
    ; Advance to next round (0..7 wrapping).
    lda a:W_ROUND
    inc a
    and #$07
    sta a:W_ROUND
    jsr load_round_scene
    jmp @main_loop

@id_buzz:
    rep #$20
    .a16
    lda z:DP_SCENE_OFF
    sta z:DP_PTR_LO
    sep #$20
    .a8
    lda scene_bank_byte
    sta z:DP_PTR_BK
    ldy #SC_ANS
    lda [DP_PTR_LO],y
    cmp a:W_CURSOR
    bne @id_wrong
    ; Correct buzz! Score += (4 - stage) * 100, immediately reveal crisp final stage 3!
    lda a:W_STAGE
    and #$03
    asl a
    rep #$20
    .a16
    and #$00ff
    tax
    lda a:W_SCORE
    clc
    adc stage_pts_tbl,x
    sta a:W_SCORE
    sep #$20
    .a8
    inc a:W_CORRECT
    lda #3
    sta a:W_STAGE
    lda #1
    sta a:W_SOLVED
    sta a:W_FEEDBACK
    jsr apply_reveal_stage
    jsr parlor_sram_save
    jsr draw_itdraws_panel
    jmp @main_loop

@id_wrong:
    inc a:W_WRONG
    rep #$20
    .a16
    lda a:W_SCORE
    cmp #50
    bcc @id_floor0
    sec
    sbc #50
    bra @id_st_sc
@id_floor0:
    lda #0
@id_st_sc:
    sta a:W_SCORE
    sep #$20
    .a8
    lda #2
    sta a:W_FEEDBACK
    jsr draw_itdraws_panel
    jmp @main_loop

@id_done16:
    sep #$20
    .a8
@id_done:
    jmp @main_loop

; --- MODE 2: Fix It (Wren's #75 critic-clue repair round) ---
@mode_fixit:
    rep #$20
    .a16
    lda z:DP_EDGE
    bit #$8000              ; B -> title
    beq @fx_chk_dn
    sep #$20
    .a8
    jsr show_title
    jmp @main_loop
@fx_chk_dn:
    .a16
    bit #$0400              ; DOWN
    beq @fx_chk_up
    sep #$20
    .a8
    lda a:W_CURSOR
    inc a
    and #$03
    sta a:W_CURSOR
    jsr draw_fixit_screen
    jmp @main_loop
@fx_chk_up:
    .a16
    bit #$0800              ; UP
    beq @fx_chk_a
    sep #$20
    .a8
    lda a:W_CURSOR
    dec a
    and #$03
    sta a:W_CURSOR
    jsr draw_fixit_screen
    jmp @main_loop
@fx_chk_a:
    .a16
    bit #$0080              ; A -> apply repair or advance
    beq @fx_done16
    sep #$20
    .a8
    lda a:W_SOLVED
    beq @fx_check
    lda a:W_FIX_IDX
    inc a
    and #$03
    sta a:W_FIX_IDX
    stz a:W_SOLVED
    stz a:W_FEEDBACK
    jsr draw_fixit_screen
    jmp @main_loop
@fx_check:
    lda a:W_CURSOR
    cmp a:W_FIX_IDX         ; Puzzle i's matching repair is option i!
    bne @fx_bad
    rep #$20
    .a16
    lda a:W_SCORE
    clc
    adc #250
    sta a:W_SCORE
    sep #$20
    .a8
    inc a:W_FIX_OK
    lda #1
    sta a:W_SOLVED
    lda #3
    sta a:W_FEEDBACK
    jsr parlor_sram_save
    jsr draw_fixit_screen
    jmp @main_loop
@fx_bad:
    lda #2
    sta a:W_FEEDBACK
    jsr draw_fixit_screen
    jmp @main_loop
@fx_done16:
    sep #$20
    .a8
    jmp @main_loop
.endproc

; --- Read-only tables in FastROM bank $80 ---
scene_bank_byte:
.ifdef PARLOR_EXHIROM
    .byte $41
.else
    .byte $c5
.endif
skill_frames_tbl:
    .word 18, 30, 48
stage_pts_tbl:
    .word 400, 300, 200, 100

; Parlor wallpaper green ($1965 = BGR555(5,11,6)), warm cream ($579F), charcoal ($1484), gilt ($26FE).
parlor_title_pal:
    .word $1965, $579f, $1484, $579f
    .word $1965, $26fe, $1484, $26fe

str_title:   .asciiz "PARLOR SKETCH"
str_fix_bad: .asciiz "TRY ANOTHER REPAIR"
str_wren:    .asciiz "WREN"
str_host:    .asciiz "WREN AT THE EASEL"
str_opt1:    .asciiz "A  IT DRAWS"
str_opt2:    .asciiz "X  FIX IT"
str_opt3:    .asciiz "SELECT  SKILL"
str_best:    .asciiz "BEST SCORE"
str_rd_hdr:  .asciiz "R  S   SCORE"
str_right:   .asciiz "RIGHT"
str_retry:   .asciiz "RETRY"
str_fix_hdr: .asciiz "FIX IT  WREN CRITIC"
str_fixed:   .asciiz "REPAIRED 250"

fix_clue_ptrs:
    .word clue_0 & $ffff, clue_1 & $ffff, clue_2 & $ffff, clue_3 & $ffff
fix_opt_ptrs:
    .word opt_0 & $ffff, opt_1 & $ffff, opt_2 & $ffff, opt_3 & $ffff

clue_0: .asciiz "CLUE: NO MOON"
clue_1: .asciiz "CLUE: BLACK NIGHT RAMP"
clue_2: .asciiz "CLUE: FLOATING OBJECT"
clue_3: .asciiz "CLUE: CLIPPED AT EDGE"

opt_0:  .asciiz "ADD MOON"
opt_1:  .asciiz "LIFT NIGHT FLOOR"
opt_2:  .asciiz "DROP TO GROUND"
opt_3:  .asciiz "SHIFT INSIDE"

.segment "HEADER"
.ifdef PARLOR_EXHIROM
    .byte "PARLOR SKETCH 6M     "
    .byte $35, $02, $0d, $05, $01, $00, $00
.else
    .byte "PARLOR SKETCH 4M     "
    .byte $31, $02, $0c, $05, $01, $00, $00
.endif
    .word $0000, $0000

.segment "VECTORS"
    .word $0000, $0000
    .word rti_stub, rti_stub, rti_stub, nmi_handler
    .word $0000, rti_stub
    .word $0000, $0000
    .word rti_stub, $0000, rti_stub, rti_stub
    .word reset, rti_stub

.ifdef PARLOR_EXHIROM
.segment "FASTHEADER"
    .byte "PARLOR SKETCH 6M     "
    .byte $35, $02, $0d, $05, $01, $00, $00
    .word $0000, $0000

.segment "FASTVECTORS"
    .word $0000, $0000
    .word rti_stub, rti_stub, rti_stub, nmi_handler
    .word $0000, rti_stub
    .word $0000, $0000
    .word rti_stub, $0000, rti_stub, rti_stub
    .word reset, rti_stub
.endif
