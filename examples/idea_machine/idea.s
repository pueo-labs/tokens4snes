; Idea Machine (#69, #79): on-console 65816 agentic game-pitch generator.
; Runs a bounded 3-stage anytime loop (PLAN -> CRITIQUE -> REVISE) scored by a
; Mode-7-safe integer coherence critic (t4s-pkg-v1 family 3), draws a 21x21
; machine-readable hand-off matrix + cover-art panel directly on Mode 1 BG1,
; supports 10-pitch cycle browsing (Y), live B-cancel, and persists favorite
; IdeaPitch records (ItemType = 4) into two-copy T4S Slot v1 battery SRAM.
;
; Controls (ordinary 12-button SNES pad):
;   A      : Generate next pitch from visible LFSR seed (PLAN -> CRITIQUE -> REVISE)
;   Y      : Cycle through 10 generated pitches (slots 0..9)
;   X      : Save active pitch to T4S Slot v1 battery SRAM (ItemType::IdeaPitch = 4)
;   B      : Cancel round-2 revision (keeps valid round-1 draft)
;   L / R  : Step seed preset backward / forward
;
; Period 1991-1995 drafting-board palette:
;   Field = slate blue ($2905), Paper = bone ($6B7B), Ink = charcoal ($1084),
;   Accent = ochre ($1EBA).
; Mode-7 safe: zero writes to $211B-$2120 or $4202/$4203.

.p816
.smart
.include "hw.inc"
.include "ppu_init.inc"

RDNMI        = $4210
HVBJOY       = $4212
JOY1L        = $4218

; Direct page scratch ($00..$3F; save_slots.inc uses $40..$5F)
DP_TMP0      = $00          ; u16
DP_TMP1      = $02          ; u16
DP_SCORE     = $04          ; s16
DP_BEST_SC   = $06          ; s16
DP_BEST_ID   = $08          ; u8
DP_CAND      = $09          ; u8
DP_G         = $0a          ; u8
DP_H         = $0b          ; u8
DP_T         = $0c          ; u8
DP_F         = $0d          ; u8
DP_S_GH      = $0e          ; s16
DP_S_HT      = $10          ; s16
DP_S_GF      = $12          ; s16
DP_ROW       = $14          ; u8
DP_COL       = $15          ; u8
DP_BIT       = $16          ; u8
DP_BYTE      = $17          ; u8
DP_PTR       = $18          ; u16
DP_DST       = $1a          ; u16

; WRAM state ($0200..$03FF; SS_ACTIVE at $1000..$1FFF, SS_WORK at $7E:2000)
W_CANARY     = $01b0        ; u16 = $AC35
W_READY      = $0200        ; u8  = 1 when booted
W_STAGE      = $0201        ; u8  = 0=IDLE, 1=PLAN, 2=CRIT, 3=REV, 4=DONE
W_GENRE      = $0202        ; u8  = 0..3
W_HOOK       = $0203        ; u8  = 0..7
W_TWIST      = $0204        ; u8  = 0..7
W_FEAT       = $0205        ; u8  = 0..3
W_ROUNDS     = $0206        ; u8  = completed revise rounds (0..2)
W_WEAK       = $0207        ; u8  = last weakest field (0=hook, 1=twist, 2=feat)
W_SEED       = $0208        ; u16 = pitch seed
W_LFSR       = $020a        ; u16 = visible Galois LFSR ($B400)
W_SCORE_INIT = $020c        ; s16 = score after PLAN (single-pass baseline)
W_SCORE_FIN  = $020e        ; s16 = score after CRITIQUE+REVISE
W_CYCLE_IDX  = $0210        ; u8  = 0..9 active pitch index
W_CYCLE_CNT  = $0211        ; u8  = total pitches generated in cycle
W_SAVED_OK   = $0212        ; u8  = 1 if last X save committed
W_BOOT_SLOTS = $0213        ; u8  = T4S Slot v1 count restored at cold boot
W_CANCEL_CNT = $0214        ; u8  = B-cancel counter
W_NMI_CNT    = $0216        ; u16
W_LAST_PAD   = $0218        ; u16
W_EDGE       = $021a        ; u16
W_INIT_G     = $021c        ; u8
W_INIT_H     = $021d        ; u8
W_INIT_T     = $021e        ; u8
W_INIT_F     = $021f        ; u8
W_CODE_BYTES = $0220        ; 12 B hand-off matrix payload (incl. CRC-16)
W_CRC_ACC    = $022e        ; u16
W_SLOT_LEN   = $0230        ; u16 = encoded IdeaPitch byte length
W_SLOT_BUF   = $0240        ; 128 B IdeaPitch T4S Slot v1 payload buffer

; Model ROM table layout inside model_slot (116 B total):
;   +0..+31   : w_gh[4][8]  (32 i8)
;   +32..+95  : w_ht[8][8]  (64 i8)
;   +96..+111 : w_gf[4][4]  (16 i8)
;   +112..+115: b_g[4]      (4 i8)
M_WGH        = model_data + 0
M_WHT        = model_data + 32
M_WGF        = model_data + 96
M_BG         = model_data + 112

CANARY_VAL   = $ac35

.segment "CODE"

.include "save_slots.inc"

.proc rti_stub
    rti
.endproc

.proc nmi_handler
    php
    rep #$30
    .a16
    .i16
    pha
    sep #$20
    .a8
    lda a:RDNMI
    rep #$20
    .a16
    inc a:W_NMI_CNT
    pla
    plp
    rti
.endproc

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
    eor a:W_LAST_PAD
    and a:JOY1L
    sta a:W_EDGE
    pla
    sta a:W_LAST_PAD
    sep #$20
    .a8
    rts
.endproc

; Advance 16-bit Galois LFSR ($B400) in W_LFSR. Entry/Exit: A8, I16.
.proc lfsr_step
    .a8
    .i16
    rep #$20
    .a16
    lda a:W_LFSR
    bne @nz
    lda #$ace1
@nz:
    lsr a
    bcc @no_xor
    eor #$b400
@no_xor:
    sta a:W_LFSR
    sep #$20
    .a8
    rts
.endproc

; Sign-extend A8 to A16. Entry: A8. Exit: A16.
.proc sext_a8_to_a16
    .a8
    .i16
    ora #$00
    bmi @neg
    rep #$20
    .a16
    and #$00ff
    rts
@neg:
    rep #$20
    .a16
    ora #$ff00
    rts
.endproc

; Evaluate coherence critic on (DP_G, DP_H, DP_T, DP_F).
; Stores DP_S_GH, DP_S_HT, DP_S_GF, and total DP_SCORE (s16).
; Entry/Exit: A8, I16.
.proc eval_critic
    .a8
    .i16
    ; w_gh[g * 8 + h]
    lda z:DP_G
    asl a
    asl a
    asl a
    ora z:DP_H
    rep #$20
    .a16
    and #$00ff
    tax
    sep #$20
    .a8
    lda a:M_WGH,x
    jsr sext_a8_to_a16
    .a16
    sta z:DP_S_GH

    ; w_ht[h * 8 + t]
    sep #$20
    .a8
    lda z:DP_H
    asl a
    asl a
    asl a
    ora z:DP_T
    rep #$20
    .a16
    and #$00ff
    tax
    sep #$20
    .a8
    lda a:M_WHT,x
    jsr sext_a8_to_a16
    .a16
    sta z:DP_S_HT

    ; w_gf[g * 4 + f]
    sep #$20
    .a8
    lda z:DP_G
    asl a
    asl a
    ora z:DP_F
    rep #$20
    .a16
    and #$00ff
    tax
    sep #$20
    .a8
    lda a:M_WGF,x
    jsr sext_a8_to_a16
    .a16
    sta z:DP_S_GF

    ; b_g[g]
    sep #$20
    .a8
    lda z:DP_G
    rep #$20
    .a16
    and #$00ff
    tax
    sep #$20
    .a8
    lda a:M_BG,x
    jsr sext_a8_to_a16
    .a16
    clc
    adc z:DP_S_GH
    clc
    adc z:DP_S_HT
    clc
    adc z:DP_S_GF
    sta z:DP_SCORE
    sep #$20
    .a8
    rts
.endproc

; Run one CRITIQUE + REVISE pass on (DP_G, DP_H, DP_T, DP_F).
; Entry/Exit: A8, I16.
.proc critique_and_revise_once
    .a8
    .i16
    lda #2
    sta a:W_STAGE
    jsr eval_critic

    ; Find weakest field among:
    ;   0 = hook  (term = DP_S_GH)
    ;   1 = twist (term = DP_S_HT)
    ;   2 = feat  (term = DP_S_GF)
    rep #$20
    .a16
    lda z:DP_S_GH
    sta z:DP_TMP0           ; min_val
    sep #$20
    .a8
    stz a:W_WEAK            ; 0 = hook

    rep #$20
    .a16
    lda z:DP_S_HT
    sec
    sbc z:DP_TMP0
    bvc @nv1
    eor #$8000
@nv1:
    bpl @chk_f
    lda z:DP_S_HT
    sta z:DP_TMP0
    sep #$20
    .a8
    lda #1
    sta a:W_WEAK
    rep #$20
    .a16
@chk_f:
    lda z:DP_S_GF
    sec
    sbc z:DP_TMP0
    bvc @nv2
    eor #$8000
@nv2:
    bpl @do_rev
    sep #$20
    .a8
    lda #2
    sta a:W_WEAK

@do_rev:
    sep #$20
    .a8
    lda #3
    sta a:W_STAGE

    ; Keep current best = current pitch
    rep #$20
    .a16
    lda z:DP_SCORE
    sta z:DP_BEST_SC
    sep #$20
    .a8

    lda a:W_WEAK
    beq @rev_hook
    cmp #1
    beq @rev_twist
    jmp @rev_feat

@rev_hook:
    lda z:DP_H
    sta z:DP_BEST_ID
    stz z:DP_CAND
@rh_lp:
    lda z:DP_CAND
    sta z:DP_H
    jsr eval_critic
    rep #$20
    .a16
    lda z:DP_BEST_SC
    sec
    sbc z:DP_SCORE
    bvc @rh_nv
    eor #$8000
@rh_nv:
    bpl @rh_next            ; best >= score -> skip
    lda z:DP_SCORE
    sta z:DP_BEST_SC
    sep #$20
    .a8
    lda z:DP_CAND
    sta z:DP_BEST_ID
@rh_next:
    sep #$20
    .a8
    inc z:DP_CAND
    lda z:DP_CAND
    cmp #8
    bcc @rh_lp
    lda z:DP_BEST_ID
    sta z:DP_H
    rts

@rev_twist:
    lda z:DP_T
    sta z:DP_BEST_ID
    stz z:DP_CAND
@rt_lp:
    lda z:DP_CAND
    sta z:DP_T
    jsr eval_critic
    rep #$20
    .a16
    lda z:DP_BEST_SC
    sec
    sbc z:DP_SCORE
    bvc @rt_nv
    eor #$8000
@rt_nv:
    bpl @rt_next
    lda z:DP_SCORE
    sta z:DP_BEST_SC
    sep #$20
    .a8
    lda z:DP_CAND
    sta z:DP_BEST_ID
@rt_next:
    sep #$20
    .a8
    inc z:DP_CAND
    lda z:DP_CAND
    cmp #8
    bcc @rt_lp
    lda z:DP_BEST_ID
    sta z:DP_T
    rts

@rev_feat:
    lda z:DP_F
    sta z:DP_BEST_ID
    stz z:DP_CAND
@rf_lp:
    lda z:DP_CAND
    sta z:DP_F
    jsr eval_critic
    rep #$20
    .a16
    lda z:DP_BEST_SC
    sec
    sbc z:DP_SCORE
    bvc @rf_nv
    eor #$8000
@rf_nv:
    bpl @rf_next
    lda z:DP_SCORE
    sta z:DP_BEST_SC
    sep #$20
    .a8
    lda z:DP_CAND
    sta z:DP_BEST_ID
@rf_next:
    sep #$20
    .a8
    inc z:DP_CAND
    lda z:DP_CAND
    cmp #4
    bcc @rf_lp
    lda z:DP_BEST_ID
    sta z:DP_F
    rts
.endproc

; Compute CRC-16 CCITT (init $FFFF) over W_CODE_BYTES[0..10] -> W_CODE_BYTES[10..11].
.proc compute_code_crc
    .a8
    .i16
    rep #$20
    .a16
    lda #$ffff
    sta a:W_CRC_ACC
    ldx #0
@b_lp:
    cpx #10
    bcs @done
    lda a:W_CODE_BYTES,x
    and #$00ff
    xba
    eor a:W_CRC_ACC
    ldy #8
@bit:
    asl a
    bcc @nb
    eor #$1021
@nb:
    dey
    bne @bit
    sta a:W_CRC_ACC
    inx
    bra @b_lp
@done:
    lda a:W_CRC_ACC
    sta a:W_CODE_BYTES+10
    sep #$20
    .a8
    rts
.endproc

; Build 12-byte hand-off payload in W_CODE_BYTES and IdeaPitch slot payload in W_SLOT_BUF.
.proc pack_pitch_outputs
    .a8
    .i16
    lda #'I'
    sta a:W_CODE_BYTES+0
    lda #'P'
    sta a:W_CODE_BYTES+1
    lda #1
    sta a:W_CODE_BYTES+2
    lda a:W_GENRE
    sta a:W_CODE_BYTES+3
    lda a:W_HOOK
    sta a:W_CODE_BYTES+4
    lda a:W_TWIST
    sta a:W_CODE_BYTES+5
    lda a:W_FEAT
    sta a:W_CODE_BYTES+6
    lda a:W_ROUNDS
    sta a:W_CODE_BYTES+7
    lda a:W_SEED
    sta a:W_CODE_BYTES+8
    lda a:W_SEED+1
    sta a:W_CODE_BYTES+9
    jsr compute_code_crc

    ; Encode T4S Slot v1 IdeaPitch payload:
    ;   [len, genre_bytes], [len, hook_bytes], [len, twist_bytes], seed_lo, seed_hi
    ldx #W_SLOT_BUF
    stx z:DP_DST

    ; 1. genre string
    lda a:W_GENRE
    asl a
    rep #$20
    .a16
    and #$00ff
    tax
    lda a:genre_ptrs,x
    sta z:DP_PTR
    sep #$20
    .a8
    jsr append_lstr

    ; 2. hook string
    lda a:W_HOOK
    asl a
    rep #$20
    .a16
    and #$00ff
    tax
    lda a:hook_ptrs,x
    sta z:DP_PTR
    sep #$20
    .a8
    jsr append_lstr

    ; 3. twist string
    lda a:W_TWIST
    asl a
    rep #$20
    .a16
    and #$00ff
    tax
    lda a:twist_ptrs,x
    sta z:DP_PTR
    sep #$20
    .a8
    jsr append_lstr

    ; 4. seed u16 LE
    ldx z:DP_DST
    lda a:W_SEED
    sta a:0,x
    inx
    lda a:W_SEED+1
    sta a:0,x
    inx
    stx z:DP_DST

    rep #$20
    .a16
    txa
    sec
    sbc #W_SLOT_BUF
    sta a:W_SLOT_LEN
    sep #$20
    .a8
    rts
.endproc

; Copy length-prefixed string at (DP_PTR) into WRAM at DP_DST, advancing DP_DST.
.proc append_lstr
    .a8
    .i16
    ldx z:DP_PTR
    lda a:0,x               ; len
    rep #$20
    .a16
    and #$00ff
    inc a                   ; copy len + 1 bytes total
    tay
    sep #$20
    .a8
    ldx z:DP_DST
@cp:
    phy
    ldy z:DP_PTR
    lda a:0,y
    iny
    sty z:DP_PTR
    sta a:0,x
    inx
    ply
    dey
    bne @cp
    stx z:DP_DST
    rts
.endproc

; Run the full bounded PLAN -> CRITIQUE -> REVISE agentic pipeline for W_SEED.
; Checks B between Round 1 and Round 2 for live anytime cancellation!
.proc generate_pitch
    .a8
    .i16
    ; Stage 1: PLAN from W_SEED via Galois LFSR
    lda #1
    sta a:W_STAGE
    stz a:W_ROUNDS
    stz a:W_SAVED_OK
    rep #$20
    .a16
    lda a:W_SEED
    bne @s_ok
    lda #$ace1
@s_ok:
    sta a:W_LFSR
    sep #$20
    .a8

    jsr lfsr_step
    lda a:W_LFSR
    and #$03
    sta z:DP_G
    sta a:W_INIT_G

    jsr lfsr_step
    lda a:W_LFSR
    and #$07
    sta z:DP_H
    sta a:W_INIT_H

    jsr lfsr_step
    lda a:W_LFSR
    and #$07
    sta z:DP_T
    sta a:W_INIT_T

    jsr lfsr_step
    lda a:W_LFSR
    and #$03
    sta z:DP_F
    sta a:W_INIT_F

    jsr eval_critic
    rep #$20
    .a16
    lda z:DP_SCORE
    sta a:W_SCORE_INIT
    sep #$20
    .a8

    ; Round 1 CRITIQUE -> REVISE
    jsr critique_and_revise_once
    inc a:W_ROUNDS

    ; Wait 1 frame so whiteboard updates and check B for anytime cancel before Round 2!
    jsr wait_frame
    rep #$20
    .a16
    lda a:W_LAST_PAD
    bit #$8000              ; B held?
    beq @round2
    sep #$20
    .a8
    inc a:W_CANCEL_CNT
    bra @finish

@round2:
    sep #$20
    .a8
    jsr critique_and_revise_once
    inc a:W_ROUNDS

@finish:
    jsr eval_critic
    rep #$20
    .a16
    lda z:DP_SCORE
    sta a:W_SCORE_FIN
    sep #$20
    .a8

    lda z:DP_G
    sta a:W_GENRE
    lda z:DP_H
    sta a:W_HOOK
    lda z:DP_T
    sta a:W_TWIST
    lda z:DP_F
    sta a:W_FEAT
    lda #4
    sta a:W_STAGE

    jsr pack_pitch_outputs
    jsr paint_screen
    rts
.endproc

; Render the 21x21 machine-readable hand-off matrix (tiles 9..29, rows 2..22),
; the 6x6 cover-art panel (tiles 2..7, rows 2..7), and the whiteboard badge
; (tiles 2..7, rows 10..15) into BG1 VRAM during forced blank.
; Tile 0 = field slate, Tile 1 = paper light, Tile 2 = dark ink, Tile 3 = ochre accent.
.proc paint_screen
    .a8
    .i16
    lda #$8f
    sta a:INIDISP           ; forced blank for clean full-screen matrix upload

    ; Clear full 32x32 BG1 tilemap at VRAM $0000 to Tile 0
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

    ; Paint 6x6 cover-art swatch at cols 2..7, rows 2..7 (palette = W_GENRE)
    lda #2
    sta z:DP_ROW
@ca_r:
    lda z:DP_ROW
    cmp #8
    bcs @ca_done
    ; VRAM addr = row * 32 + 2
    rep #$20
    .a16
    and #$00ff
    asl a
    asl a
    asl a
    asl a
    asl a
    clc
    adc #2
    sta a:VMADD
    ; Tile = 3 (accent) or 1 (paper) using palette W_GENRE (bits 10..12)
    lda a:W_GENRE
    and #$0003
    xba                     ; << 8
    asl a                   ; << 9
    asl a                   ; << 10
    ora #$0003              ; tile 3
    ldx #6
@ca_c:
    sta a:VMDATAL
    dex
    bne @ca_c
    sep #$20
    .a8
    inc z:DP_ROW
    bra @ca_r
@ca_done:

    ; Paint 21x21 hand-off matrix at cols 9..29, rows 2..22.
    ; First fill entire 21x21 region with paper light (tile 1) for quiet contrast.
    stz z:DP_ROW
@m_bg_r:
    lda z:DP_ROW
    cmp #21
    bcs @m_finders
    clc
    adc #2                  ; screen row = 2 + r
    rep #$20
    .a16
    and #$00ff
    asl a
    asl a
    asl a
    asl a
    asl a
    clc
    adc #9                  ; screen col = 9
    sta a:VMADD
    lda #$0001              ; light paper tile
    ldx #21
@m_bg_c:
    sta a:VMDATAL
    dex
    bne @m_bg_c
    sep #$20
    .a8
    inc z:DP_ROW
    bra @m_bg_r

@m_finders:
    ; Draw three 5x5 finder patterns at (0,0), (0,16), (16,0) relative to (9,2)
    lda #0
    sta z:DP_ROW
    lda #0
    sta z:DP_COL
    jsr draw_finder

    lda #0
    sta z:DP_ROW
    lda #16
    sta z:DP_COL
    jsr draw_finder

    lda #16
    sta z:DP_ROW
    lda #0
    sta z:DP_COL
    jsr draw_finder

    ; Encode 12 bytes (96 bits) of W_CODE_BYTES across matrix rows 6..11,
    ; 2 bytes (16 bits, MSB-first) per row in matrix cols 2..17.
    stz z:DP_BYTE           ; byte index 0..11 (steps by 2 per row)
    lda #6
    sta z:DP_ROW
@enc_row:
    lda z:DP_ROW
    cmp #12
    bcs @enc_done
    ; VRAM addr = (2 + DP_ROW) * 32 + (9 + 2)
    clc
    adc #2
    rep #$20
    .a16
    and #$00ff
    asl a
    asl a
    asl a
    asl a
    asl a
    clc
    adc #11
    sta a:VMADD
    sep #$20
    .a8

    ; Emit 2 bytes (16 bits MSB-first)
    ldy #2
@two_b:
    phy
    lda z:DP_BYTE
    rep #$20
    .a16
    and #$00ff
    tax
    sep #$20
    .a8
    lda a:W_CODE_BYTES,x
    sta z:DP_TMP0
    inc z:DP_BYTE
    ldx #8
@bit_lp:
    asl z:DP_TMP0
    bcs @emit_dark
    rep #$20
    .a16
    lda #$0001              ; 0 = light paper
    sta a:VMDATAL
    sep #$20
    .a8
    bra @bit_next
@emit_dark:
    rep #$20
    .a16
    lda #$0002              ; 1 = dark ink
    sta a:VMDATAL
    sep #$20
    .a8
@bit_next:
    dex
    bne @bit_lp
    ply
    dey
    bne @two_b

    inc z:DP_ROW
    bra @enc_row

@enc_done:
    lda #$0f
    sta a:INIDISP           ; screen on, full brightness
    rts
.endproc

; Draw a 5x5 finder block at relative (DP_ROW, DP_COL) inside the 21x21 matrix.
; Pattern: row 0/4 = 11111, row 1/3 = 10001, row 2 = 10101.
.proc draw_finder
    .a8
    .i16
    ldy #0
@f_row:
    cpy #5
    bcs @f_done
    tya
    clc
    adc z:DP_ROW
    clc
    adc #2
    rep #$20
    .a16
    and #$00ff
    asl a
    asl a
    asl a
    asl a
    asl a
    sta z:DP_TMP0
    sep #$20
    .a8
    lda z:DP_COL
    clc
    adc #9
    rep #$20
    .a16
    and #$00ff
    clc
    adc z:DP_TMP0
    sta a:VMADD
    sep #$20
    .a8
    lda a:finder_rows,y
    sta z:DP_TMP1
    ldx #5
@f_col:
    asl z:DP_TMP1
    bcs @f_dark
    rep #$20
    .a16
    lda #$0001
    sta a:VMDATAL
    sep #$20
    .a8
    bra @f_cn
@f_dark:
    rep #$20
    .a16
    lda #$0002
    sta a:VMDATAL
    sep #$20
    .a8
@f_cn:
    dex
    bne @f_col
    iny
    bra @f_row
@f_done:
    rts
.endproc

finder_rows:
    .byte %11111000, %10001000, %10101000, %10001000, %11111000

; Upload 4 solid 2bpp/4bpp tiles at VRAM $1000:
;   Tile 0 = color 0 (field slate)
;   Tile 1 = color 1 (bone paper)
;   Tile 2 = color 2 (charcoal ink)
;   Tile 3 = color 3 (ochre accent)
.proc upload_tiles_and_palette
    .a8
    .i16
    lda #$80
    sta a:VMAIN
    rep #$20
    .a16
    lda #$1000
    sta a:VMADD
    ; Tile 0: 16 words of $0000 (color 0)
    ldx #16
    lda #$0000
@t0:
    sta a:VMDATAL
    dex
    bne @t0
    ; Tile 1: bp0=$FF, bp1=$00 (8 words $00FF) then bp2/3=$00 (8 words $0000) -> color 1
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
    ; Tile 2: bp0=$00, bp1=$FF (8 words $FF00) then bp2/3=$00 (8 words $0000) -> color 2
    ldx #8
    lda #$ff00
@t2a:
    sta a:VMDATAL
    dex
    bne @t2a
    ldx #8
    lda #$0000
@t2b:
    sta a:VMDATAL
    dex
    bne @t2b
    ; Tile 3: bp0=$FF, bp1=$FF (8 words $FFFF) then bp2/3=$00 (8 words $0000) -> color 3
    ldx #8
    lda #$ffff
@t3a:
    sta a:VMDATAL
    dex
    bne @t3a
    ldx #8
    lda #$0000
@t3b:
    sta a:VMDATAL
    dex
    bne @t3b
    sep #$20
    .a8

    ; Upload 4 palettes (16 colors each, 64 colors = 128 B) into CGRAM
    stz a:CGADD
    ldx #0
@pal:
    lda a:idea_pal,x
    sta a:CGDATA
    inx
    cpx #128
    bcc @pal
    rts
.endproc

.proc reset
    sei
    clc
    xce
    cld
    rep #$10
    sep #$20
    .a8
    .i16
    ldx #$0fff              ; stack below SS_ACTIVE ($1000..$1FFF)
    txs
    lda #$00
    pha
    plb
    rep #$20
    .a16
    lda #$0000
    tcd
    sep #$20
    .a8

    lda #$8f
    sta a:INIDISP
    stz a:NMITIMEN
    stz a:HDMAEN
    ppu_quiet

    ; Clear WRAM $0180..$03FF cleanly (--power-on random:1 safe)
    ldx #$0180
@clr_w:
    stz a:0,x
    inx
    cpx #$0400
    bcc @clr_w

    rep #$20
    .a16
    lda #CANARY_VAL
    sta a:W_CANARY
    lda #$0101
    sta a:W_SEED
    sep #$20
    .a8

    ; Configure Mode 1, BG1 map at $0000, BG1 tiles at $1000, VOFS = -1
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

    jsr upload_tiles_and_palette

    ; Initialize T4S Slot v1 battery SRAM journal
    jsr slots_init
    lda z:SS_COUNT
    sta a:W_BOOT_SLOTS

    ; Enable NMI + auto joypad before first generation
    lda #$81
    sta a:NMITIMEN
    jsr wait_frame

    ; Generate initial pitch #0 (seed $0101)
    jsr generate_pitch
    lda #1
    sta a:W_CYCLE_CNT
    sta a:W_READY

@main_loop:
    jsr wait_frame
    rep #$20
    .a16
    lda a:W_EDGE
    beq @main_loop

    bit #$0080              ; A: generate next pitch (seed += $0137)
    beq @chk_y
    lda a:W_SEED
    clc
    adc #$0137
    sta a:W_SEED
    sep #$20
    .a8
    jsr generate_pitch
    jmp @main_loop

@chk_y:
    .a16
    bit #$4000              ; Y: cycle through 10 curated seeds (0..9)
    beq @chk_x
    sep #$20
    .a8
    lda a:W_CYCLE_IDX
    inc a
    cmp #10
    bcc @cy_ok
    lda #0
@cy_ok:
    sta a:W_CYCLE_IDX
    asl a
    rep #$20
    .a16
    and #$00ff
    tax
    lda a:cycle_seeds,x
    sta a:W_SEED
    sep #$20
    .a8
    jsr generate_pitch
    lda a:W_CYCLE_CNT
    cmp #10
    bcs @cy_done
    inc a:W_CYCLE_CNT
@cy_done:
    jmp @main_loop

@chk_x:
    .a16
    bit #$0040              ; X: save current IdeaPitch to T4S Slot v1 SRAM
    beq @chk_r
    sep #$20
    .a8
    lda #4                  ; ItemType::IdeaPitch = 4
    sta z:SS_TYPE
    rep #$20
    .a16
    lda #1                  ; model_version = 1
    sta z:SS_MVER
    lda #W_SLOT_BUF
    sta z:SS_SRC
    lda a:W_SLOT_LEN
    sta z:SS_LEN
    sep #$20
    .a8
    jsr slots_append_and_commit
    bcc @save_fail
    lda #1
    sta a:W_SAVED_OK
    jmp @main_loop
@save_fail:
    stz a:W_SAVED_OK
    jmp @main_loop

@chk_r:
    .a16
    bit #$0010              ; R: seed += 1
    beq @chk_l
    inc a:W_SEED
    sep #$20
    .a8
    jsr generate_pitch
    jmp @main_loop

@chk_l:
    .a16
    bit #$0020              ; L: seed -= 1
    beq @done_btn
    dec a:W_SEED
    sep #$20
    .a8
    jsr generate_pitch
@done_btn:
    sep #$20
    .a8
    jmp @main_loop
.endproc

; Ten deterministic cycle seeds
cycle_seeds:
    .word $0101, $0215, $0329, $043d, $0551
    .word $0665, $0779, $088d, $09a1, $0ab5

; Legal vocabularies (length-prefixed ASCII, matching save_slots::IdeaPitch)
genre_ptrs:
    .word g_str0, g_str1, g_str2, g_str3
g_str0: .byte 12, "SIGNAL-WATCH"
g_str1: .byte 12, "NOTICE-BOARD"
g_str2: .byte 14, "HARBOR-MYSTERY"
g_str3: .byte 15, "TOWER-CHRONICLE"

hook_ptrs:
    .word h_str0, h_str1, h_str2, h_str3, h_str4, h_str5, h_str6, h_str7
h_str0: .byte 23, "FOGHORN STOPPED AT DAWN"
h_str1: .byte 23, "COPPER KEY ON THE LEDGE"
h_str2: .byte 23, "TIDE LOG MISSING PAGE 4"
h_str3: .byte 24, "LAMP SHONE GREEN AT DUSK"
h_str4: .byte 22, "BELL RANG WITHOUT ROPE"
h_str5: .byte 22, "POSTMARK FROM OLD PIER"
h_str6: .byte 22, "BAROMETER FELL AT NOON"
h_str7: .byte 22, "STRANGER LEFT A KETTLE"

twist_ptrs:
    .word t_str0, t_str1, t_str2, t_str3, t_str4, t_str5, t_str6, t_str7
t_str0: .byte 25, "KEEPER HID THE SECOND LOG"
t_str1: .byte 25, "WATCHER CHANGED THE GLASS"
t_str2: .byte 24, "MIRA FOUND IT AT SUNRISE"
t_str3: .byte 23, "FERRY CREW SWAPPED TAGS"
t_str4: .byte 24, "BELL CLAPPER HELD A NOTE"
t_str5: .byte 23, "STORM MASKED THE SIGNAL"
t_str6: .byte 22, "CLOCK STOPPED ONE HOUR"
t_str7: .byte 24, "TWO COPIES OF ONE RECORD"

; Period 1991-1995 drafting-board palettes (4 x 16 colors, R4-safe RGB555 words)
idea_pal:
    ; Palette 0 (SIGNAL-WATCH): slate field, bone paper, charcoal ink, ochre accent
    .word $2905, $6b7b, $1084, $1eba, $0000, $0000, $0000, $0000
    .word $0000, $0000, $0000, $0000, $0000, $0000, $0000, $0000
    ; Palette 1 (NOTICE-BOARD): moss accent
    .word $2905, $6b7b, $1084, $2668, $0000, $0000, $0000, $0000
    .word $0000, $0000, $0000, $0000, $0000, $0000, $0000, $0000
    ; Palette 2 (HARBOR-MYSTERY): slate-teal accent
    .word $2905, $6b7b, $1084, $4e0c, $0000, $0000, $0000, $0000
    .word $0000, $0000, $0000, $0000, $0000, $0000, $0000, $0000
    ; Palette 3 (TOWER-CHRONICLE): brick accent
    .word $2905, $6b7b, $1084, $1d17, $0000, $0000, $0000, $0000
    .word $0000, $0000, $0000, $0000, $0000, $0000, $0000, $0000

marker_str:
    .byte "TOKENS4SNES-IDEA-MACHINE",0

model_slot:
    .byte "IDEA-MODEL-SLOT",0
model_data:
    .res 116, 0

.segment "HEADER"
    .byte "IDEA MACHINE PITCH   "
    .byte $20, $02, $05, $03, $01, $00, $00
    .word $0000, $0000

.segment "VECTORS"
    .word $0000, $0000
    .word rti_stub, rti_stub, rti_stub, nmi_handler
    .word $0000, rti_stub
    .word $0000, $0000
    .word rti_stub, $0000, rti_stub, rti_stub
    .word reset, rti_stub
