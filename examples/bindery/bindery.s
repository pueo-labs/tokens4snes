; Bindery (#165): on-console sound-novel maker & reader.
; Original 65816 assembly. Builds cleanly on both:
;   - 4 MiB FastROM HiROM ($31, cfg/hirom4m.cfg): cold planner archive at $C3:0000
;   - 6 MiB FastROM ExHiROM ($35, D24, cfg/exhirom6m.cfg, -D BINDERY_EXHIROM):
;     hot code in lower FastROM ($80/$C2), cold planner archive in upper SlowROM ($41:0000).
;
; Aesthetic: bookbinder's bench palette (Mode 1 BG1 silhouette card):
;   Field = bench brown ($14E7), Ink = bone paper ($6B7B),
;   Highlight = binder's red thread ($18D6).
;
; Controls (ordinary 12-button SNES pad):
;   Edit Mode (W_MODE == 0):
;     LEFT / RIGHT : Select scene card 0..4
;     UP           : Cycle scene caption (0..7) -> live #73 planner backdrop + mood update
;     A            : Stamp next hand-typed Quill word into scene text
;     L            : Cycle planted fault test (0=CLEAN, 1=UNREACHABLE, 2=NO_ENDING, 3=BAD_FLAG)
;     START        : Run native 65816 Proof Checker -> atomic two-copy battery SRAM bind!
;     Y            : Enter Play Mode from scene 0 (requires Proof OK)
;   Play Mode (W_MODE == 1):
;     LEFT / RIGHT : Pick Exit A (0) or Exit B (1)
;     A            : Follow exit (sets scene's set_flag, checks req_flag, reaches ending!)
;     B            : Return to Edit Mode
;
; Mode-7 safe: zero writes to $211B-$2120 or $4202/$4203.

.p816
.smart
.include "hw.inc"
.include "ppu_init.inc"

RDNMI        = $4210
HVBJOY       = $4212
JOY1L        = $4218

SRAM_PAGE_A  = $b06000      ; Two-copy 128-byte battery SRAM manuscript (Page A)
SRAM_PAGE_B  = $b07000      ; Two-copy 128-byte battery SRAM manuscript (Page B)

; Direct page ($20..$4f, D=$0000)
DP_LAST_PAD  = $20          ; u16
DP_EDGE      = $22          ; u16
DP_CRC       = $24          ; u16
DP_TMP0      = $26          ; u16
DP_TMP1      = $28          ; u16
DP_IDX       = $2a          ; u8
DP_ITER      = $2b          ; u8
DP_OFF       = $2c          ; u16
DP_A_OK      = $2e          ; u8
DP_B_OK      = $2f          ; u8
DP_A_EP      = $30          ; u16
DP_B_EP      = $32          ; u16
DP_PTR_LO    = $34          ; 24-bit pointer into cold #73 planner table
DP_PTR_HI    = $35
DP_PTR_BK    = $36

; WRAM state ($0200..$027F; verified by bindery-check)
W_CANARY     = $01b0        ; u16 = $AC35
W_READY      = $0200        ; u8  = 1 when booted
W_BOARD_KIND = $0201        ; u8  = 4 (HiROM 4M) or 6 (ExHiROM 6M)
W_COLD_SIG   = $0202        ; u16 = $424E ("BN") read from cold archive
W_MODE       = $0204        ; u8  = 0=EDIT, 1=PLAY
W_CUR_SCENE  = $0205        ; u8  = 0..4 active edit/play scene
W_EXIT_PICK  = $0206        ; u8  = 0=exit_a, 1=exit_b in play mode
W_FAULT_MODE = $0207        ; u8  = 0=CLEAN, 1=UNREACHABLE, 2=NO_ENDING, 3=BAD_FLAG
W_PROOF_ERR  = $0208        ; u8  = 0=OK, 1=UNREACHABLE, 2=NO_ENDING, 3=BAD_FLAG
W_BIND_OK    = $0209        ; u8  = count of successful atomic binds
W_BIND_REF   = $020a        ; u8  = count of proof-checker refused binds
W_ACTIVE_PG  = $020b        ; u8  = 0 (Page A) or 1 (Page B)
W_BOOT_OK    = $020c        ; u8  = 1 if cold boot restored valid SRAM manuscript
W_BOOT_EPOCH = $020e        ; u16 = epoch restored at cold boot
W_PLAY_FLAGS = $0210        ; u8  = 4-bit flag mask acquired during Play Mode
W_PLAY_STEPS = $0211        ; u8  = steps taken in Play Mode
W_PLAY_ENDED = $0212        ; u8  = 1 when an authored ending is reached
W_PLAY_END_S = $0213        ; u8  = ending scene index
W_REACH_MASK = $0214        ; u8  = 5-bit reachability closure mask
W_END_MASK   = $0215        ; u8  = 5-bit can-reach-ending closure mask
W_FLAGS_SET  = $0216        ; u8  = 4-bit union of flags set by reachable scenes
W_NMI_CNT    = $0218        ; u16
W_WORD_CUR   = $021a        ; u8  = Quill word stamp cursor (0..3)

; 128-byte manuscript record in WRAM ($0300..$037F):
;   +0..+3    : "BN01" magic
;   +4..+5    : epoch (u16 LE)
;   +6        : scene_count (= 5)
;   +7        : active_scene (0..4)
;   +8..+13   : 6-byte title ("HARBOR")
;   +14..+15  : proof_status (u16 LE)
;   +16..+115 : 5 scenes x 20 B each:
;                 +0     caption_id (0..7)
;                 +1     backdrop_id (from #73 planner cold table)
;                 +2     mood (0..3)
;                 +3     exit_a (0..4 or $FF ending)
;                 +4     exit_b (0..4 or $FF ending)
;                 +5     req_flag (0..3 or $FF none)
;                 +6     set_flag (0..3 or $FF none)
;                 +7     text_len (0..12)
;                 +8..19 text_ascii[12]
;   +116..117 : novel_crc16 (CRC-16 CCITT over bytes 0..116)
;   +118..119 : commit_word ($CAFE written LAST)
;   +120..127 : zero pad
W_NOVEL      = $0300
W_STAGE_BUF  = $0380        ; 128 B SRAM validation staging buffer

CANARY_VAL   = $ac35
COMMIT_WORD  = $cafe

COLD_BANK_6M = $41
COLD_BANK_4M = $c3
BOARD_VAL_6M = 6
BOARD_VAL_4M = 4

.segment "CODE"

.proc rti_stub
    rti
.endproc

.proc nmi_handler
    php
    rep #$30
    .a16
    .i16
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
    plp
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
    ldx #$1fff
    txs
    lda #0
    tcd
    sep #$20
    .a8
    lda #$01
    sta $420d               ; enable FastROM ($80+ banks)
    lda #$8f
    sta INIDISP
    stz NMITIMEN
    stz HDMAEN
    ppu_quiet
.ifdef BINDERY_EXHIROM
    jml f:fast_entry
.else
    jml f:fast_entry + $800000
.endif
.endproc

marker_str:
    .byte "TOKENS4SNES-BINDERY",0

.ifdef BINDERY_EXHIROM
.segment "FASTCODE"
.endif

.proc wait_frame
    .a8
    .i16
    rep #$20
    .a16
    lda a:W_NMI_CNT
@w:
    cmp a:W_NMI_CNT
    beq @w
    sep #$20
    .a8
@jb:
    lda a:HVBJOY
    and #$01
    bne @jb
    rep #$20
    .a16
    lda a:JOY1L
    pha
    eor z:DP_LAST_PAD
    and a:JOY1L
    sta z:DP_EDGE
    pla
    sta z:DP_LAST_PAD
    sep #$20
    .a8
    rts
.endproc

; CRC-16 CCITT (poly $1021, init $FFFF) over WRAM [X .. X+Y).
; Entry/Exit: A8, I16. Result in DP_CRC.
.proc crc16_wram
    .a8
    .i16
    rep #$20
    .a16
    lda #$ffff
    sta z:DP_CRC
@lp:
    cpy #0
    beq @done
    lda a:0,x
    and #$00ff
    xba
    eor z:DP_CRC
    phy
    ldy #8
@bit:
    asl a
    bcc @nb
    eor #$1021
@nb:
    dey
    bne @bit
    ply
    sta z:DP_CRC
    inx
    dey
    bra @lp
@done:
    sep #$20
    .a8
    rts
.endproc

; Compute WRAM offset of scene A (0..4): W_NOVEL + 16 + A * 20 -> X.
; Entry/Exit: A8, I16.
.proc scene_ptr_x
    .a8
    .i16
    rep #$20
    .a16
    and #$0007
    sta z:DP_TMP0           ; s
    asl a
    asl a                   ; s*4
    clc
    adc z:DP_TMP0           ; s*5
    asl a
    asl a                   ; s*20
    clc
    adc #(W_NOVEL + 16)
    tax
    sep #$20
    .a8
    rts
.endproc

; Look up #73 planner backdrop ID for caption_id A (0..7) from cold archive
; bank COLD_BANK:$0004..$000B. Returns backdrop_id in A8.
.proc lookup_planner_backdrop
    .a8
    .i16
    and #$07
    clc
    adc #4
    rep #$20
    .a16
    and #$00ff
    tay
    sep #$20
    .a8
    lda #0
    sta z:DP_PTR_LO
    sta z:DP_PTR_HI
.ifdef BINDERY_EXHIROM
    lda #COLD_BANK_6M
.else
    lda #COLD_BANK_4M
.endif
    sta z:DP_PTR_BK
    lda [DP_PTR_LO],y
    rts
.endproc

; Initialize default valid 5-scene branching harbor sound novel in W_NOVEL:
;   Scene 0: caption 0, exits (1, 2), req $FF, set $FF
;   Scene 1: caption 1, exits (3, 3), req $FF, set 0   (sets flag 0 = LANTERN KEY)
;   Scene 2: caption 2, exits (3, 1), req $FF, set 1   (sets flag 1 = TIDE CHART)
;   Scene 3: caption 3, exits (4, 4), req 0,   set $FF (requires flag 0)
;   Scene 4: caption 4, exits ($FF,$FF), req $FF, set $FF (AUTHORED ENDING)
.proc init_default_novel
    .a8
    .i16
    ldx #0
@z:
    stz a:W_NOVEL,x
    inx
    cpx #128
    bcc @z

    ldx #0
@cp:
    lda a:default_novel_tpl,x
    sta a:W_NOVEL,x
    inx
    cpx #120
    bcc @cp

    ; Populate every scene's #73 planner backdrop from the cold archive bank!
    stz z:DP_IDX
@bk_lp:
    lda z:DP_IDX
    cmp #5
    bcs @bk_done
    jsr scene_ptr_x
    lda a:0,x               ; caption_id
    phx
    jsr lookup_planner_backdrop
    plx
    sta a:1,x               ; backdrop_id
    inc z:DP_IDX
    bra @bk_lp
@bk_done:
    rts
.endproc

; Apply W_FAULT_MODE (0..3) onto W_NOVEL exits/flags cleanly without touching
; caption/text edits, so the native proof checker can be tested live on all 3
; planted fault classes and then restored to clean.
.proc apply_fault_mode
    .a8
    .i16
    ; Restore clean baseline topology first:
    ; S0: (1,2) req FF set FF
    ; S1: (3,3) req FF set 0
    ; S2: (3,1) req FF set 1
    ; S3: (4,4) req 0  set FF
    ; S4: (FF,FF) req FF set FF
    lda #1
    sta a:W_NOVEL+16+3
    lda #2
    sta a:W_NOVEL+16+4
    lda #3
    sta a:W_NOVEL+36+3
    sta a:W_NOVEL+36+4
    lda #3
    sta a:W_NOVEL+56+3
    lda #1
    sta a:W_NOVEL+56+4
    lda #4
    sta a:W_NOVEL+76+3
    sta a:W_NOVEL+76+4
    lda #0
    sta a:W_NOVEL+76+5
    lda #$ff
    sta a:W_NOVEL+96+3
    sta a:W_NOVEL+96+4

    lda a:W_FAULT_MODE
    beq @done
    cmp #1
    beq @f_unreach
    cmp #2
    beq @f_noend
    ; Fault 3: inconsistent flag (Scene 3 requires flag 3, which no scene sets!)
    lda #3
    sta a:W_NOVEL+76+5
    rts
@f_unreach:
    ; Fault 1: Scene 3 loops back to 1 instead of 4 -> Scene 4 unreachable!
    lda #1
    sta a:W_NOVEL+76+3
    sta a:W_NOVEL+76+4
    rts
@f_noend:
    ; Fault 2: Scene 4 loops back to 1 instead of $FF -> no path ever ends!
    lda #1
    sta a:W_NOVEL+96+3
    sta a:W_NOVEL+96+4
@done:
    rts
.endproc

; Bit mask helper: A (0..4) -> (1 << A) in A8.
.proc bit_for_idx
    .a8
    .i16
    rep #$20
    .a16
    and #$0007
    tax
    sep #$20
    .a8
    lda a:bit_tbl,x
    rts
.endproc

bit_tbl:
    .byte $01, $02, $04, $08, $10, $20, $40, $80

; Native 65816 Rules / Proof Checker (#165):
; Walks all 5 scenes from scene 0 and verifies:
;   1. Reachability: all 5 scenes (mask $1F) reachable from scene 0 (else ERR=1)
;   2. Ending proof: every reachable scene can reach an ending (exit_a==$FF && exit_b==$FF) (else ERR=2)
;   3. Flag consistency: every scene's req_flag (if != $FF) is set by some reachable scene (else ERR=3)
; Stores result in W_PROOF_ERR and W_NOVEL+14.
.proc proof_check
    .a8
    .i16
    ; Pass 1: forward reachability & reachable set_flag union
    lda #$01                ; scene 0 reachable
    sta a:W_REACH_MASK
    stz a:W_FLAGS_SET
    lda #5
    sta z:DP_ITER
@fwd_iter:
    stz z:DP_IDX
@fwd_s:
    lda z:DP_IDX
    cmp #5
    bcs @fwd_next_iter
    jsr bit_for_idx
    and a:W_REACH_MASK
    beq @fwd_skip

    lda z:DP_IDX
    jsr scene_ptr_x
    ; Record set_flag if < 4
    lda a:6,x
    cmp #4
    bcs @no_sf
    phx
    jsr bit_for_idx
    ora a:W_FLAGS_SET
    sta a:W_FLAGS_SET
    plx
@no_sf:
    ; Mark exit_a if < 5
    lda a:3,x
    cmp #5
    bcs @no_ea
    phx
    jsr bit_for_idx
    ora a:W_REACH_MASK
    sta a:W_REACH_MASK
    plx
@no_ea:
    ; Mark exit_b if < 5
    lda a:4,x
    cmp #5
    bcs @fwd_skip
    phx
    jsr bit_for_idx
    ora a:W_REACH_MASK
    sta a:W_REACH_MASK
    plx
@fwd_skip:
    inc z:DP_IDX
    bra @fwd_s
@fwd_next_iter:
    dec z:DP_ITER
    bne @fwd_iter

    ; Check 1: all 5 scenes reachable?
    lda a:W_REACH_MASK
    cmp #$1f
    beq @chk_endings
    lda #1                  ; ERR_UNREACHABLE
    jmp @store_err

@chk_endings:
    ; Pass 2: backward ending reachability closure
    stz a:W_END_MASK
    ; Seed scenes with exit_a == $FF && exit_b == $FF
    stz z:DP_IDX
@seed_lp:
    lda z:DP_IDX
    cmp #5
    bcs @bwd_start
    jsr scene_ptr_x
    lda a:3,x
    cmp #$ff
    bne @seed_nx
    lda a:4,x
    cmp #$ff
    bne @seed_nx
    lda z:DP_IDX
    jsr bit_for_idx
    ora a:W_END_MASK
    sta a:W_END_MASK
@seed_nx:
    inc z:DP_IDX
    bra @seed_lp

@bwd_start:
    lda #5
    sta z:DP_ITER
@bwd_iter:
    stz z:DP_IDX
@bwd_s:
    lda z:DP_IDX
    cmp #5
    bcs @bwd_next_iter
    jsr scene_ptr_x
    ; If exit_a < 5 and in W_END_MASK, mark DP_IDX in W_END_MASK
    lda a:3,x
    cmp #5
    bcs @bwd_eb
    phx
    jsr bit_for_idx
    plx
    and a:W_END_MASK
    bne @mark_end
@bwd_eb:
    lda a:4,x
    cmp #5
    bcs @bwd_nx
    phx
    jsr bit_for_idx
    plx
    and a:W_END_MASK
    beq @bwd_nx
@mark_end:
    lda z:DP_IDX
    jsr bit_for_idx
    ora a:W_END_MASK
    sta a:W_END_MASK
@bwd_nx:
    inc z:DP_IDX
    bra @bwd_s
@bwd_next_iter:
    dec z:DP_ITER
    bne @bwd_iter

    ; Check 2: every reachable scene ($1F) can reach an ending?
    lda a:W_END_MASK
    cmp #$1f
    beq @chk_flags
    lda #2                  ; ERR_NO_ENDING
    jmp @store_err

@chk_flags:
    ; Check 3: every scene's req_flag (if != $FF) must be in W_FLAGS_SET
    stz z:DP_IDX
@flg_lp:
    lda z:DP_IDX
    cmp #5
    bcs @proof_ok
    jsr scene_ptr_x
    lda a:5,x               ; req_flag
    cmp #$ff
    beq @flg_nx
    cmp #4
    bcs @bad_flg
    jsr bit_for_idx
    and a:W_FLAGS_SET
    beq @bad_flg
@flg_nx:
    inc z:DP_IDX
    bra @flg_lp

@bad_flg:
    lda #3                  ; ERR_BAD_FLAG
    jmp @store_err

@proof_ok:
    lda #0
@store_err:
    sta a:W_PROOF_ERR
    sta a:W_NOVEL+14
    stz a:W_NOVEL+15
    rts
.endproc

; Validate one 128-byte SRAM page (A=0 -> Page A, A=1 -> Page B) into W_STAGE_BUF.
; Returns Carry set if valid, epoch in DP_TMP0.
.proc validate_sram_page
    .a8
    .i16
    cmp #0
    bne @copy_b
    ldx #0
@ca:
    lda f:SRAM_PAGE_A,x
    sta a:W_STAGE_BUF,x
    inx
    cpx #128
    bcc @ca
    bra @chk
@copy_b:
    ldx #0
@cb:
    lda f:SRAM_PAGE_B,x
    sta a:W_STAGE_BUF,x
    inx
    cpx #128
    bcc @cb
@chk:
    ; Magic "BN01"
    lda a:W_STAGE_BUF+0
    cmp #'B'
    bne @bad
    lda a:W_STAGE_BUF+1
    cmp #'N'
    bne @bad
    lda a:W_STAGE_BUF+2
    cmp #'0'
    bne @bad
    lda a:W_STAGE_BUF+3
    cmp #'1'
    bne @bad
    ; Commit word == $CAFE
    rep #$20
    .a16
    lda a:W_STAGE_BUF+118
    cmp #COMMIT_WORD
    bne @bad16
    sep #$20
    .a8
    ; CRC-16 over bytes 0..116
    ldx #W_STAGE_BUF
    ldy #116
    jsr crc16_wram
    rep #$20
    .a16
    lda z:DP_CRC
    cmp a:W_STAGE_BUF+116
    bne @bad16
    lda a:W_STAGE_BUF+4
    sta z:DP_TMP0           ; epoch
    sep #$20
    .a8
    sec
    rts
@bad16:
    sep #$20
    .a8
@bad:
    clc
    rts
.endproc

; Load highest-epoch valid page from two-copy battery SRAM into W_NOVEL.
.proc load_sram_novel
    .a8
    .i16
    stz z:DP_A_OK
    stz z:DP_B_OK
    lda #0
    jsr validate_sram_page
    bcc @chk_b
    lda #1
    sta z:DP_A_OK
    rep #$20
    .a16
    lda z:DP_TMP0
    sta z:DP_A_EP
    sep #$20
    .a8
@chk_b:
    lda #1
    jsr validate_sram_page
    bcc @pick
    lda #1
    sta z:DP_B_OK
    rep #$20
    .a16
    lda z:DP_TMP0
    sta z:DP_B_EP
    sep #$20
    .a8
@pick:
    lda z:DP_A_OK
    ora z:DP_B_OK
    bne @has_one
    stz a:W_BOOT_OK
    rts
@has_one:
    lda z:DP_B_OK
    beq @use_a
    lda z:DP_A_OK
    beq @use_b
    rep #$20
    .a16
    lda z:DP_B_EP
    cmp z:DP_A_EP
    sep #$20
    .a8
    bcs @use_b
@use_a:
    lda #0
    jsr validate_sram_page
    stz a:W_ACTIVE_PG
    bra @copy_in
@use_b:
    lda #1
    jsr validate_sram_page
    lda #1
    sta a:W_ACTIVE_PG
@copy_in:
    ldx #0
@ci:
    lda a:W_STAGE_BUF,x
    sta a:W_NOVEL,x
    inx
    cpx #128
    bcc @ci
    lda #1
    sta a:W_BOOT_OK
    rep #$20
    .a16
    lda a:W_NOVEL+4
    sta a:W_BOOT_EPOCH
    sep #$20
    .a8
    rts
.endproc

; Atomic two-copy bind to the INACTIVE SRAM page:
;   1. Increment W_NOVEL epoch, compute CRC-16 over [0..116).
;   2. Zero target page's commit word ($0000) FIRST.
;   3. Write bytes 0..118.
;   4. Write commit word $CAFE LAST.
.proc bind_to_sram
    .a8
    .i16
    rep #$20
    .a16
    inc a:W_NOVEL+4         ; monotonic epoch
    sep #$20
    .a8
    lda a:W_CUR_SCENE
    sta a:W_NOVEL+7
    ldx #W_NOVEL
    ldy #116
    jsr crc16_wram
    rep #$20
    .a16
    lda z:DP_CRC
    sta a:W_NOVEL+116
    lda #COMMIT_WORD
    sta a:W_NOVEL+118
    sep #$20
    .a8

    ; Choose inactive page: if no prior bind & no boot restore -> Page A (0), else flip
    lda a:W_BOOT_OK
    ora a:W_BIND_OK
    beq @write_a
    lda a:W_ACTIVE_PG
    eor #$01
    bne @write_b

@write_a:
    lda #0
    sta f:SRAM_PAGE_A+118
    sta f:SRAM_PAGE_A+119
    ldx #0
@wa:
    lda a:W_NOVEL,x
    sta f:SRAM_PAGE_A,x
    inx
    cpx #118
    bcc @wa
    lda a:W_NOVEL+118
    sta f:SRAM_PAGE_A+118
    lda a:W_NOVEL+119
    sta f:SRAM_PAGE_A+119
    stz a:W_ACTIVE_PG
    inc a:W_BIND_OK
    rts

@write_b:
    lda #0
    sta f:SRAM_PAGE_B+118
    sta f:SRAM_PAGE_B+119
    ldx #0
@wb:
    lda a:W_NOVEL,x
    sta f:SRAM_PAGE_B,x
    inx
    cpx #118
    bcc @wb
    lda a:W_NOVEL+118
    sta f:SRAM_PAGE_B+118
    lda a:W_NOVEL+119
    sta f:SRAM_PAGE_B+119
    lda #1
    sta a:W_ACTIVE_PG
    inc a:W_BIND_OK
    rts
.endproc

; Paint bookbinder's silhouette card backdrop on BG1 driven by active scene's
; #73 backdrop_id & mood palette.
.proc paint_card
    .a8
    .i16
    lda #$8f
    sta a:INIDISP
    lda #$80
    sta a:VMAIN
    rep #$20
    .a16
    stz a:VMADD
    ldx #1024
    lda #$0000
@clr:
    sta a:VMDATAL
    dex
    bne @clr
    sep #$20
    .a8

    lda a:W_CUR_SCENE
    jsr scene_ptr_x
    lda a:2,x               ; mood (0..3) selects palette 0..3
    and #$03
    rep #$20
    .a16
    and #$0003
    xba
    asl a
    asl a
    ora #$0001              ; solid card paper tile
    sta z:DP_TMP0
    ; Paint 24x14 card window at rows 4..17, cols 4..27
    ldy #4
@r_lp:
    cpy #18
    bcs @done_p
    tya
    asl a
    asl a
    asl a
    asl a
    asl a
    clc
    adc #4
    sta a:VMADD
    lda z:DP_TMP0
    ldx #24
@c_lp:
    sta a:VMDATAL
    dex
    bne @c_lp
    iny
    bra @r_lp
@done_p:
    sep #$20
    .a8
    lda #$0f
    sta a:INIDISP
    rts
.endproc

.proc upload_tiles_pal
    .a8
    .i16
    lda #$80
    sta a:VMAIN
    rep #$20
    .a16
    lda #$1000
    sta a:VMADD
    ; Tile 0: color 0 (bench brown field)
    ldx #16
    lda #$0000
@t0:
    sta a:VMDATAL
    dex
    bne @t0
    ; Tile 1: color 1 (bone paper card)
    ldx #8
    lda #$00ff
@t1a:
    sta a:VMDATAL
    dex
    bne @t1a
    ldx #8
    lda #$0000
@t1b:
    sta a:VMDATAL
    dex
    bne @t1b
    sep #$20
    .a8

    stz a:CGADD
    ldx #0
@pal:
    lda a:bindery_pal,x
    sta a:CGDATA
    inx
    cpx #128
    bcc @pal
    rts
.endproc

.proc fast_entry
    .a8
    .i16
    phk
    plb

    ldx #$0180
@clr_w:
    stz a:0,x
    inx
    cpx #$0400
    bcc @clr_w

    rep #$20
    .a16
    stz z:DP_LAST_PAD
    lda #CANARY_VAL
    sta a:W_CANARY
    sep #$20
    .a8
.ifdef BINDERY_EXHIROM
    lda #BOARD_VAL_6M
.else
    lda #BOARD_VAL_4M
.endif
    sta a:W_BOARD_KIND

    ; Read cold archive signature ($424E "BN") from bank COLD_BANK:$0000
    lda #0
    sta z:DP_PTR_LO
    sta z:DP_PTR_HI
.ifdef BINDERY_EXHIROM
    lda #COLD_BANK_6M
.else
    lda #COLD_BANK_4M
.endif
    sta z:DP_PTR_BK
    rep #$20
    .a16
    ldy #0
    lda [DP_PTR_LO],y
    sta a:W_COLD_SIG
    sep #$20
    .a8

    lda #$01
    sta a:BGMODE
    lda #$00
    sta a:BG1SC
    lda #$01
    sta a:BG12NBA
    lda #$01
    sta a:TM
    stz a:BG1HOFS
    stz a:BG1HOFS
    lda #$ff
    sta a:BG1VOFS
    sta a:BG1VOFS
    jsr upload_tiles_pal

    ; Restore two-copy battery SRAM novel if valid, else initialize default 5-scene novel
    jsr load_sram_novel
    lda a:W_BOOT_OK
    bne @boot_done
    jsr init_default_novel
@boot_done:
    jsr proof_check
    jsr paint_card
    lda #1
    sta a:W_READY
    lda #$81
    sta a:NMITIMEN

@main_loop:
    jsr wait_frame
    rep #$20
    .a16
    lda z:DP_EDGE
    beq @main_loop

    sep #$20
    .a8
    lda a:W_MODE
    beq @edit_mode
    jmp @play_mode

@edit_mode:
    rep #$20
    .a16
    lda z:DP_EDGE
    bit #$0100              ; RIGHT: next scene 0..4
    beq @e_left
    sep #$20
    .a8
    lda a:W_CUR_SCENE
    inc a
    cmp #5
    bcc @er_ok
    lda #0
@er_ok:
    sta a:W_CUR_SCENE
    jsr paint_card
    jmp @main_loop

@e_left:
    .a16
    bit #$0200              ; LEFT: prev scene 0..4
    beq @e_up
    sep #$20
    .a8
    lda a:W_CUR_SCENE
    bne @el_dec
    lda #5
@el_dec:
    dec a
    sta a:W_CUR_SCENE
    jsr paint_card
    jmp @main_loop

@e_up:
    .a16
    bit #$0800              ; UP: cycle caption (0..7) + live #73 planner backdrop + mood
    beq @e_a
    sep #$20
    .a8
    lda a:W_CUR_SCENE
    jsr scene_ptr_x
    lda a:0,x
    inc a
    and #$07
    sta a:0,x               ; caption_id
    phx
    jsr lookup_planner_backdrop
    plx
    sta a:1,x               ; #73 backdrop_id
    lda a:2,x
    inc a
    and #$03
    sta a:2,x               ; mood 0..3
    jsr paint_card
    jmp @main_loop

@e_a:
    .a16
    bit #$0080              ; A: stamp hand-typed Quill phrase into current scene text
    beq @e_l
    sep #$20
    .a8
    lda a:W_CUR_SCENE
    jsr scene_ptr_x
    lda #11
    sta a:7,x               ; text_len = 11
    lda a:W_WORD_CUR
    and #$03
    asl a
    rep #$20
    .a16
    and #$00ff
    tay
    lda a:quill_ptrs,y
    sta z:DP_TMP0           ; src ptr
    sep #$20
    .a8
    ldy #0
@st_lp:
    cpy #11
    bcs @st_done
    phx
    rep #$20
    .a16
    tya
    clc
    adc z:DP_TMP0
    tax
    sep #$20
    .a8
    lda a:0,x
    plx
    sta a:8,x
    inx
    iny
    bra @st_lp
@st_done:
    inc a:W_WORD_CUR
    jmp @main_loop

@e_l:
    .a16
    bit #$0020              ; L: cycle planted proof-checker fault mode (0..3)
    beq @e_start
    sep #$20
    .a8
    lda a:W_FAULT_MODE
    inc a
    and #$03
    sta a:W_FAULT_MODE
    jsr apply_fault_mode
    jsr proof_check
    jmp @main_loop

@e_start:
    .a16
    bit #$1000              ; START: proof-check and atomic two-copy SRAM bind
    beq @e_y
    sep #$20
    .a8
    jsr proof_check
    lda a:W_PROOF_ERR
    bne @refuse_bind
    jsr bind_to_sram
    jmp @main_loop
@refuse_bind:
    inc a:W_BIND_REF
    jmp @main_loop

@e_y:
    .a16
    bit #$4000              ; Y: enter Play Mode from Scene 0 (only if Proof OK!)
    beq @e_done
    sep #$20
    .a8
    jsr proof_check
    lda a:W_PROOF_ERR
    bne @e_done
    lda #1
    sta a:W_MODE
    stz a:W_CUR_SCENE
    stz a:W_EXIT_PICK
    stz a:W_PLAY_FLAGS
    stz a:W_PLAY_STEPS
    stz a:W_PLAY_ENDED
    stz a:W_PLAY_END_S
    jsr paint_card
@e_done:
    sep #$20
    .a8
    jmp @main_loop

@play_mode:
    rep #$20
    .a16
    lda z:DP_EDGE
    bit #$8000              ; B: return to Edit Mode
    beq @p_lr
    sep #$20
    .a8
    stz a:W_MODE
    jsr paint_card
    jmp @main_loop

@p_lr:
    .a16
    bit #$0300              ; LEFT or RIGHT: toggle exit choice 0 / 1
    beq @p_a
    sep #$20
    .a8
    lda a:W_EXIT_PICK
    eor #$01
    sta a:W_EXIT_PICK
    jmp @main_loop

@p_a:
    .a16
    bit #$0080              ; A: follow selected exit (or finish ending)
    beq @p_done
    sep #$20
    .a8
    lda a:W_CUR_SCENE
    jsr scene_ptr_x
    ; Apply set_flag if < 4
    lda a:6,x
    cmp #4
    bcs @p_chk_end
    phx
    jsr bit_for_idx
    ora a:W_PLAY_FLAGS
    sta a:W_PLAY_FLAGS
    plx
@p_chk_end:
    ; Check if ending scene (exit_a == $FF && exit_b == $FF)
    lda a:3,x
    cmp #$ff
    bne @p_step
    lda a:4,x
    cmp #$ff
    bne @p_step
    lda #1
    sta a:W_PLAY_ENDED
    lda a:W_CUR_SCENE
    sta a:W_PLAY_END_S
    jmp @main_loop
@p_step:
    lda a:W_EXIT_PICK
    beq @use_ea
    lda a:4,x
    bra @got_nx
@use_ea:
    lda a:3,x
@got_nx:
    cmp #5
    bcs @p_done
    ; Check target scene req_flag
    pha
    jsr scene_ptr_x
    lda a:5,x
    cmp #$ff
    beq @req_ok
    jsr bit_for_idx
    and a:W_PLAY_FLAGS
    bne @req_ok
    pla
    jmp @main_loop          ; flag gate locked!
@req_ok:
    pla
    sta a:W_CUR_SCENE
    stz a:W_EXIT_PICK
    inc a:W_PLAY_STEPS
    jsr paint_card
@p_done:
    sep #$20
    .a8
    jmp @main_loop
.endproc

quill_ptrs:
    .word q_w0 & $ffff, q_w1 & $ffff, q_w2 & $ffff, q_w3 & $ffff
q_w0: .byte "LANTERN LIT"
q_w1: .byte "TIDE RISING"
q_w2: .byte "SEAL BROKEN"
q_w3: .byte "BELL SOUND "

; 120-byte default valid 5-scene sound-novel template
default_novel_tpl:
    .byte "BN01"
    .word 0                 ; epoch
    .byte 5, 0              ; scene_count=5, active_scene=0
    .byte "HARBOR"          ; 6-byte title
    .word 0                 ; proof_status=0
    ; Scene 0: caption 0, bd 0, mood 0, exits (1,2), req FF, set FF
    .byte 0, 0, 0, 1, 2, $ff, $ff, 11, "FOG ON PIER "
    ; Scene 1: caption 1, bd 0, mood 1, exits (3,3), req FF, set 0
    .byte 1, 0, 1, 3, 3, $ff, 0,   11, "KEY BY LAMP "
    ; Scene 2: caption 2, bd 0, mood 2, exits (3,1), req FF, set 1
    .byte 2, 0, 2, 3, 1, $ff, 1,   11, "TIDE LEDGER "
    ; Scene 3: caption 3, bd 0, mood 1, exits (4,4), req 0, set FF
    .byte 3, 0, 1, 4, 4, 0,   $ff, 11, "TOWER STAIR "
    ; Scene 4: caption 4, bd 0, mood 3, exits (FF,FF), req FF, set FF (ENDING)
    .byte 4, 0, 3, $ff, $ff, $ff, $ff, 11, "DAWN SIGNAL "
    .word 0, COMMIT_WORD    ; crc16 placeholder, commit_word

; Period bookbinder's bench palette (bench brown $14E7, bone paper $6B7B, red thread $18D6)
bindery_pal:
    ; Mood 0 (CALM): bench brown, bone paper
    .word $14e7, $6b7b, $18d6, $1084, $0000, $0000, $0000, $0000
    .word $0000, $0000, $0000, $0000, $0000, $0000, $0000, $0000
    ; Mood 1 (TENSE): slate paper
    .word $14e7, $56b7, $18d6, $1084, $0000, $0000, $0000, $0000
    .word $0000, $0000, $0000, $0000, $0000, $0000, $0000, $0000
    ; Mood 2 (WARM): parchment paper
    .word $14e7, $6339, $18d6, $1084, $0000, $0000, $0000, $0000
    .word $0000, $0000, $0000, $0000, $0000, $0000, $0000, $0000
    ; Mood 3 (END): red-thread highlight paper
    .word $14e7, $5ab9, $18d6, $1084, $0000, $0000, $0000, $0000
    .word $0000, $0000, $0000, $0000, $0000, $0000, $0000, $0000

.segment "HEADER"
.ifdef BINDERY_EXHIROM
    .byte "BINDERY NOVEL 6M     "
    .byte $35, $02, $0d, $05, $01, $00, $00
.else
    .byte "BINDERY NOVEL 4M     "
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

.ifdef BINDERY_EXHIROM
.segment "FASTHEADER"
    .byte "BINDERY NOVEL 6M     "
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
