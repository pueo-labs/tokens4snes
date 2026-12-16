; Riposte (#160): a fencing salle whose rivals learn your habits inside the bout.
; Original 65816 assembly. Builds cleanly on BOTH:
;   - 4 MiB FastROM HiROM ($31, cfg/hirom4m.cfg): cold rival/habit archive at $C3:0000
;   - 6 MiB FastROM ExHiROM ($35, D24, cfg/exhirom6m.cfg, -D RIPOSTE_EXHIROM):
;     hot code/font in lower FastROM ($80/$C1), cold archive in upper SlowROM ($41:0000).
;
; Aesthetic: period 1900 woodblock fencing salle (Mode 1 BG3):
;   Field = parquet ochre ($2294), Ink = white jacket / piste ($77BD),
;   Highlight = red scoring lamp ($045D).
; Controls (pad only):
;   UP / DOWN : Select line (0=HIGH, 1=MID, 2=LOW)
;   B / Y / A : Exchange action (B=LUNGE, Y=PARRY, A=FEINT)
;   SELECT    : Toggle rival policy (0=Authored Control [default], 1=Adaptive 8-State)
;   L         : Reset rival habit memory cleanly
;   START     : Save 64-byte rival memory & habit card to battery SRAM ($B0:6000)
; Mode-7 safe: zero writes to $211B-$2120 or $4202/$4203.

.p816
.smart
.include "hw.inc"
.include "ppu_init.inc"

RDNMI        = $4210
HVBJOY       = $4212
JOY1L        = $4218
MDMAEN       = $420b

FONT_BANK    = $c1          ; $C1:0000 = 50 2bpp glyphs (800 B)
SRAM_MEM     = $b06000      ; 64-byte CRC-protected rival memory + habit card

; Direct page ($20..$4F, D=$0000)
DP_LAST_PAD  = $20 ; u16
DP_EDGE      = $22 ; u16
DP_TMP0      = $24 ; u16
DP_TMP1      = $26 ; u16
DP_PAL_ATTR  = $28 ; u16
DP_CRC       = $2a ; u16
DP_P_ACT     = $2c ; u8  player action (0=LUNGE, 1=PARRY, 2=FEINT)
DP_R_ACT     = $2d ; u8  rival action
DP_R_LINE    = $2e ; u8  rival line (0=HIGH, 1=MID, 2=LOW)
DP_TOUCH     = $2f ; u8  0=none, 1=player, 2=rival

; WRAM state ($0200..$03FF; verified by riposte-check)
W_CANARY     = $01b0 ; u16 = $AC35
W_READY      = $0200 ; u8  = 1 when booted
W_BOARD_KIND = $0201 ; u8  = 4 (HiROM 4M) or 6 (ExHiROM 6M)
W_COLD_SIG   = $0202 ; u16 = $5250 ("RP") read from cold bank
W_RIVAL_MODE = $0204 ; u8  = 0=Authored Control (default!), 1=Adaptive 8-State
W_P_LINE     = $0205 ; u8  = player selected line (0=HIGH, 1=MID, 2=LOW)
W_P_SCORE    = $0206 ; u8  = 0..5
W_R_SCORE    = $0207 ; u8  = 0..5
W_BOUT_OVER  = $0208 ; u8  = 1 when either reaches 5 touches
W_EXCHANGE   = $0209 ; u8  = total exchanges in bout
W_TELL_LINE  = $020a ; u8  = visible blade-tip stance tell (0=HIGH, 1=MID, 2=LOW)
W_NEXT_R_ACT = $020b ; u8  = rival planned action for next exchange
W_NEXT_R_LN  = $020c ; u8  = rival planned line for next exchange
W_PREV_CTX   = $020d ; u8  = 8-state context (0..7)
W_PREV_P_ACT = $020e ; u8  = previous player action (0..2)
W_MOD3_CNT   = $020f ; u8  = exchange mod 3 (0..2)
W_SRAM_OK    = $0210 ; u8  = 1 if cold boot loaded valid SRAM memory
W_RESET_CNT  = $0211 ; u8  = count of L memory resets
W_NMI_CNT    = $0212 ; u16
W_HUD_DIRTY  = $0214 ; u8
W_LAST_TOUCH = $0215 ; u8  = 0=none, 1=player, 2=rival
W_MEM_CRC    = $0216 ; u16 = CRC-16 of 32-byte rival memory block

; 32-byte rival habit memory block ($0240..$025F):
;   +$00..$17: ctx_line_cnt[8][3] (24 B saturating 0..15)
;   +$18..$1A: habit_line_cnt[3]  (3 B total HIGH/MID/LOW counts)
;   +$1B..$1D: habit_act_cnt[3]   (3 B total LUNGE/PARRY/FEINT counts)
;   +$1E     : prev_ctx (u8)
;   +$1F     : prev_p_act (u8)
W_MEM_BASE   = $0240
W_CTX_CNT    = $0240 ; 24 B
W_HABIT_LN   = $0258 ; 3 B
W_HABIT_ACT  = $025b ; 3 B
W_MEM_CTX    = $025e ; 1 B
W_MEM_PACT   = $025f ; 1 B

; Exchange history log ($0280..$02FF): up to 32 x 4 B = [p_line, p_act, tell_line, touch]
W_HIST_LOG   = $0280
W_SRAM_BUF   = $0300 ; 64 B SRAM staging buffer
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
.ifdef RIPOSTE_EXHIROM
    jml f:fast_entry
.else
    jml f:fast_entry + $800000
.endif
.endproc

marker_str:
    .byte "TOKENS4SNES-RIPOSTE",0

.ifdef RIPOSTE_EXHIROM
.segment "FASTCODE"
.endif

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

; CRC-16 CCITT over bank-0 WRAM [X .. X+Y) -> DP_CRC.
.proc crc16_wram
    .a8
    .i16
    rep #$20
    .a16
    lda #$ffff
    sta z:DP_CRC
    sep #$20
    .a8
@byte:
    cpy #0
    beq @done
    lda a:0,x
    eor z:DP_CRC+1
    sta z:DP_CRC+1
    phx
    ldx #8
@bit:
    rep #$20
    .a16
    lda z:DP_CRC
    asl a
    bcc @nx
    eor #$1021
@nx:
    sta z:DP_CRC
    sep #$20
    .a8
    dex
    bne @bit
    plx
    inx
    dey
    bra @byte
@done:
    rts
.endproc

; Compute rival's visible blade-tip TELL and planned action BEFORE the next exchange!
; Exact match to Rust RiposteTwin::prepare_rival().
.proc prepare_rival
    .a8
    .i16
    lda a:W_RIVAL_MODE
    bne @adaptive

    ; --- Mode 0: Authored state-machine control rival (shipped default!) ---
    lda a:W_MOD3_CNT
    sta a:W_TELL_LINE
    sta a:W_NEXT_R_LN
    inc a
    cmp #3
    bcc @am_ok
    lda #0
@am_ok:
    sta a:W_NEXT_R_ACT
    rts

@adaptive:
    ; --- Mode 1: Adaptive 8-state saturating n-gram predictor ---
    ; Base offset = W_PREV_CTX * 3
    lda a:W_PREV_CTX
    and #$07
    sta z:DP_TMP0
    asl a
    clc
    adc z:DP_TMP0
    rep #$20
    .a16
    and #$00ff
    tax
    sep #$20
    .a8

    ; Find max count and argmax line in ctx_line_cnt[prev_ctx][0..3]
    lda a:W_CTX_CNT+0,x
    sta z:DP_TMP0           ; best_cnt
    lda #0
    sta z:DP_TMP1           ; pred_line
    lda a:W_CTX_CNT+1,x
    cmp z:DP_TMP0
    beq @c2
    bcc @c2
    sta z:DP_TMP0
    lda #1
    sta z:DP_TMP1
@c2:
    lda a:W_CTX_CNT+2,x
    cmp z:DP_TMP0
    beq @got_pred
    bcc @got_pred
    sta z:DP_TMP0
    lda #2
    sta z:DP_TMP1
@got_pred:
    ; If best_cnt == 0, fall back to W_MOD3_CNT as neutral tell
    lda z:DP_TMP0
    bne @have_read
    lda a:W_MOD3_CNT
    sta z:DP_TMP1
@have_read:
    lda z:DP_TMP1
    sta a:W_TELL_LINE       ; visible stance tell drifts toward expected line!

    ; Counter-action policy:
    ; 1) Player spamming FEINT (prev==2 & habit_act[2] >= 2) -> LUNGE on (pred+1)%3!
    lda a:W_PREV_P_ACT
    cmp #2
    bne @chk_parry_spam
    lda a:W_HABIT_ACT+2
    cmp #2
    bcc @chk_parry_spam
    lda #0                  ; LUNGE beats FEINT
    sta a:W_NEXT_R_ACT
    lda z:DP_TMP1
    inc a
    cmp #3
    bcc @l_ok
    lda #0
@l_ok:
    sta a:W_NEXT_R_LN
    rts

@chk_parry_spam:
    ; 2) Player spamming PARRY (prev==1 & habit_act[1] >= 2) -> FEINT on pred_line!
    lda a:W_PREV_P_ACT
    cmp #1
    bne @chk_line_read
    lda a:W_HABIT_ACT+1
    cmp #2
    bcc @chk_line_read
    lda #2                  ; FEINT beats PARRY
    sta a:W_NEXT_R_ACT
    lda z:DP_TMP1
    sta a:W_NEXT_R_LN
    rts

@chk_line_read:
    ; 3) If best_cnt >= 1 -> PARRY on pred_line to score riposte!
    lda z:DP_TMP0
    beq @neutral_lunge
    lda #1                  ; PARRY on expected line
    sta a:W_NEXT_R_ACT
    lda z:DP_TMP1
    sta a:W_NEXT_R_LN
    rts

@neutral_lunge:
    lda #0                  ; opening LUNGE on neutral line
    sta a:W_NEXT_R_ACT
    lda z:DP_TMP1
    sta a:W_NEXT_R_LN
    rts
.endproc

; Resolve one exchange for player (W_P_LINE, DP_P_ACT) vs planned rival (W_NEXT_R_LN, W_NEXT_R_ACT).
.proc resolve_exchange
    .a8
    .i16
    lda a:W_BOUT_OVER
    beq @go
    rts
@go:
    lda a:W_NEXT_R_ACT
    sta z:DP_R_ACT
    lda a:W_NEXT_R_LN
    sta z:DP_R_LINE
    stz z:DP_TOUCH

    lda z:DP_P_ACT
    cmp z:DP_R_ACT
    beq @scored             ; simultaneous same action -> 0 touches

    cmp #0
    beq @p_lunge
    cmp #1
    beq @p_parry

    ; Player FEINT (2): beats PARRY (1), loses to LUNGE (0)
    lda z:DP_R_ACT
    cmp #1
    beq @p_wins
    bra @r_wins

@p_lunge:
    ; Player LUNGE (0): beats FEINT (2); vs PARRY (1) -> rival riposte iff lines match!
    lda z:DP_R_ACT
    cmp #2
    beq @p_wins
    lda a:W_P_LINE
    cmp z:DP_R_LINE
    beq @r_wins
    bra @p_wins

@p_parry:
    ; Player PARRY (1): loses to FEINT (2); vs LUNGE (0) -> player riposte iff lines match!
    lda z:DP_R_ACT
    cmp #2
    beq @r_wins
    lda a:W_P_LINE
    cmp z:DP_R_LINE
    beq @p_wins
    bra @r_wins

@p_wins:
    lda #1
    sta z:DP_TOUCH
    inc a:W_P_SCORE
    bra @scored
@r_wins:
    lda #2
    sta z:DP_TOUCH
    inc a:W_R_SCORE

@scored:
    lda z:DP_TOUCH
    sta a:W_LAST_TOUCH

    ; Log exchange into W_HIST_LOG[exchange * 4] (up to 32 entries)
    lda a:W_EXCHANGE
    cmp #32
    bcs @upd_mem
    asl a
    asl a
    rep #$20
    .a16
    and #$00ff
    tax
    sep #$20
    .a8
    lda a:W_P_LINE
    sta a:W_HIST_LOG+0,x
    lda z:DP_P_ACT
    sta a:W_HIST_LOG+1,x
    lda a:W_TELL_LINE
    sta a:W_HIST_LOG+2,x
    lda z:DP_TOUCH
    sta a:W_HIST_LOG+3,x

@upd_mem:
    ; Update 8-state saturating n-gram counter ctx_line_cnt[prev_ctx][p_line] (cap 15)
    lda a:W_PREV_CTX
    and #$07
    sta z:DP_TMP0
    asl a
    clc
    adc z:DP_TMP0
    clc
    adc a:W_P_LINE
    rep #$20
    .a16
    and #$00ff
    tax
    sep #$20
    .a8
    lda a:W_CTX_CNT,x
    cmp #15
    bcs @no_cinc
    inc a
    sta a:W_CTX_CNT,x
@no_cinc:

    ; Update habit_line_cnt[p_line] and habit_act_cnt[p_act] (cap 255)
    lda a:W_P_LINE
    rep #$20
    .a16
    and #$0003
    tax
    sep #$20
    .a8
    lda a:W_HABIT_LN,x
    cmp #255
    beq @no_hl
    inc a
    sta a:W_HABIT_LN,x
@no_hl:
    lda z:DP_P_ACT
    rep #$20
    .a16
    and #$0003
    tax
    sep #$20
    .a8
    lda a:W_HABIT_ACT,x
    cmp #255
    beq @no_ha
    inc a
    sta a:W_HABIT_ACT,x
@no_ha:

    ; Advance 8-state context: prev_ctx = ((p_act & 1) << 2) | (p_line & 3)
    lda z:DP_P_ACT
    and #1
    asl a
    asl a
    ora a:W_P_LINE
    sta a:W_PREV_CTX
    sta a:W_MEM_CTX
    lda z:DP_P_ACT
    sta a:W_PREV_P_ACT
    sta a:W_MEM_PACT

    ; Advance exchange & mod-3 counter
    inc a:W_EXCHANGE
    lda a:W_MOD3_CNT
    inc a
    cmp #3
    bcc @m3_ok
    lda #0
@m3_ok:
    sta a:W_MOD3_CNT

    ; Check bout completion (first to 5 touches)
    lda a:W_P_SCORE
    cmp #5
    bcs @bout_end
    lda a:W_R_SCORE
    cmp #5
    bcc @cont
@bout_end:
    lda #1
    sta a:W_BOUT_OVER
@cont:
    jsr prepare_rival
    ldx #W_MEM_BASE
    ldy #32
    jsr crc16_wram
    rep #$20
    .a16
    lda z:DP_CRC
    sta a:W_MEM_CRC
    sep #$20
    .a8
    rts
.endproc

.proc reset_bout_scores
    .a8
    .i16
    stz a:W_P_SCORE
    stz a:W_R_SCORE
    stz a:W_BOUT_OVER
    stz a:W_EXCHANGE
    stz a:W_MOD3_CNT
    stz a:W_LAST_TOUCH
    lda #1
    sta a:W_P_LINE
    jsr prepare_rival
    rts
.endproc

.proc reset_rival_memory
    .a8
    .i16
    ldx #0
@clr:
    stz a:W_MEM_BASE,x
    inx
    cpx #32
    bne @clr
    stz a:W_PREV_CTX
    stz a:W_PREV_P_ACT
    inc a:W_RESET_CNT
    jsr reset_bout_scores
    ldx #W_MEM_BASE
    ldy #32
    jsr crc16_wram
    rep #$20
    .a16
    lda z:DP_CRC
    sta a:W_MEM_CRC
    sep #$20
    .a8
    rts
.endproc

; Save 64-byte CRC-protected rival memory to SRAM $B0:6000.
.proc save_sram_mem
    .a8
    .i16
    ldx #0
@clr:
    stz a:W_SRAM_BUF,x
    inx
    cpx #64
    bne @clr
    lda #'R'
    sta a:W_SRAM_BUF+0
    lda #'I'
    sta a:W_SRAM_BUF+1
    lda #'P'
    sta a:W_SRAM_BUF+2
    lda #'1'
    sta a:W_SRAM_BUF+3
    lda a:W_RIVAL_MODE
    sta a:W_SRAM_BUF+4
    ldx #0
@cp:
    lda a:W_MEM_BASE,x
    sta a:W_SRAM_BUF+8,x
    inx
    cpx #32
    bne @cp
    ldx #(W_SRAM_BUF + 4)
    ldy #58
    jsr crc16_wram
    rep #$20
    .a16
    lda z:DP_CRC
    sta a:W_SRAM_BUF+62
    sep #$20
    .a8
    ldx #0
@wr:
    lda a:W_SRAM_BUF,x
    sta f:SRAM_MEM,x
    inx
    cpx #64
    bne @wr
    rts
.endproc

.proc load_sram_mem
    .a8
    .i16
    stz a:W_SRAM_OK
    ldx #0
@rd:
    lda f:SRAM_MEM,x
    sta a:W_SRAM_BUF,x
    inx
    cpx #64
    bne @rd
    lda a:W_SRAM_BUF+0
    cmp #'R'
    bne @done
    lda a:W_SRAM_BUF+1
    cmp #'I'
    bne @done
    lda a:W_SRAM_BUF+2
    cmp #'P'
    bne @done
    lda a:W_SRAM_BUF+3
    cmp #'1'
    bne @done
    ldx #(W_SRAM_BUF + 4)
    ldy #58
    jsr crc16_wram
    rep #$20
    .a16
    lda a:W_SRAM_BUF+62
    cmp z:DP_CRC
    sep #$20
    .a8
    bne @done
    lda a:W_SRAM_BUF+4
    and #1
    sta a:W_RIVAL_MODE
    ldx #0
@cp:
    lda a:W_SRAM_BUF+8,x
    sta a:W_MEM_BASE,x
    inx
    cpx #32
    bne @cp
    lda a:W_MEM_CTX
    sta a:W_PREV_CTX
    lda a:W_MEM_PACT
    sta a:W_PREV_P_ACT
    lda #1
    sta a:W_SRAM_OK
@done:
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

.proc draw_row_32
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
    lda f:str_table,x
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
    lda #$2400              ; red lamp highlight
    sta z:DP_PAL_ATTR
    sep #$20
    .a8
    ldx #0
    ldy #2
    jsr draw_row_32

    rep #$20
    .a16
    lda #$2000              ; white jacket ink
    sta z:DP_PAL_ATTR
    sep #$20
    .a8
    lda a:W_TELL_LINE
    beq @t_hi
    cmp #1
    beq @t_mi
    ldx #96
    bra @draw_t
@t_hi:
    ldx #32
    bra @draw_t
@t_mi:
    ldx #64
@draw_t:
    ldy #10
    jsr draw_row_32

    ; Row 14: Live bout score ("YOU X - Y RIVAL") and mode indicator
    lda a:W_P_SCORE
    clc
    adc #'0'
    jsr ascii_to_tile
    sta a:W_BG3_MAP+(14*32+8)*2
    lda #$24
    sta a:W_BG3_MAP+(14*32+8)*2+1
    lda #'-'
    jsr ascii_to_tile
    sta a:W_BG3_MAP+(14*32+10)*2
    lda #$20
    sta a:W_BG3_MAP+(14*32+10)*2+1
    lda a:W_R_SCORE
    clc
    adc #'0'
    jsr ascii_to_tile
    sta a:W_BG3_MAP+(14*32+12)*2
    lda #$24
    sta a:W_BG3_MAP+(14*32+12)*2+1
    lda a:W_BOUT_OVER
    beq @not_over
    ldx #160
    ldy #18
    jsr draw_row_32
@not_over:

    ldx #128
    ldy #24
    jsr draw_row_32
    lda #1
    sta a:W_HUD_DIRTY
    rts
.endproc

str_table:
    .byte "   RIPOSTE - FENCING SALLE      "
    .byte "  RIVAL BLADE TELL: HIGH LINE   "
    .byte "  RIVAL BLADE TELL: MID LINE    "
    .byte "  RIVAL BLADE TELL: LOW LINE    "
    .byte "B:LUNGE Y:PARRY A:FEINT SEL:MODE"
    .byte "  BOUT COMPLETE - START:REMATCH "

.proc fast_entry
    .a8
    .i16
    lda #$80
    pha
    plb

    rep #$20
    .a16
    lda #CANARY_VAL
    sta a:W_CANARY
    ldx #0
@clr:
    stz a:$0200,x
    inx
    inx
    cpx #$0200
    bne @clr
    sep #$20
    .a8

.ifdef RIPOSTE_EXHIROM
    lda #6
    sta a:W_BOARD_KIND
    rep #$20
    .a16
    lda f:$410000
    sta a:W_COLD_SIG
.else
    lda #4
    sta a:W_BOARD_KIND
    rep #$20
    .a16
    lda f:$c30000
    sta a:W_COLD_SIG
.endif
    sep #$20
    .a8

    lda #1
    sta a:W_P_LINE          ; default MID line
    jsr load_sram_mem
    jsr prepare_rival
    ldx #W_MEM_BASE
    ldy #32
    jsr crc16_wram
    rep #$20
    .a16
    lda z:DP_CRC
    sta a:W_MEM_CRC
    sep #$20
    .a8

    ; Parquet ochre field ($2294), white jacket ink ($77BD), red lamp highlight ($045D)
    stz CGADD
    lda #$94
    sta CGDATA
    lda #$22
    sta CGDATA
    lda #$bd
    sta CGDATA
    lda #$77
    sta CGDATA
    lda #$5d
    sta CGDATA
    lda #$04
    sta CGDATA
    lda #$bd
    sta CGDATA
    lda #$77
    sta CGDATA
    ; Pal 1 (red scoring lamp)
    lda #$94
    sta CGDATA
    lda #$22
    sta CGDATA
    lda #$5d
    sta CGDATA
    lda #$04
    sta CGDATA
    lda #$bd
    sta CGDATA
    lda #$77
    sta CGDATA
    lda #$5d
    sta CGDATA
    lda #$04
    sta CGDATA

    ; DMA 2bpp font from $C1:0000 (800 B) -> VRAM $0000
    lda #$80
    sta VMAIN
    stz VMADD
    stz VMADD+1
    lda #$01
    sta $4300
    lda #$18
    sta $4301
    stz $4302
    stz $4303
    lda #FONT_BANK
    sta $4304
    lda #$20
    sta $4305
    lda #$03
    sta $4306
    lda #$01
    sta MDMAEN

    lda #$09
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
    ; UP ($0800): move line up (2->1->0)
    lda z:DP_EDGE
    bit #$0800
    beq @chk_dn
    sep #$20
    .a8
    lda a:W_P_LINE
    beq @u_done
    dec a
    sta a:W_P_LINE
@u_done:
    jsr refresh_hud
    jmp @main_loop

@chk_dn:
    .a16
    ; DOWN ($0400): move line down (0->1->2)
    lda z:DP_EDGE
    bit #$0400
    beq @chk_sel
    sep #$20
    .a8
    lda a:W_P_LINE
    cmp #2
    bcs @d_done
    inc a
    sta a:W_P_LINE
@d_done:
    jsr refresh_hud
    jmp @main_loop

@chk_sel:
    .a16
    ; SELECT ($2000): toggle Authored Control (0) vs Adaptive 8-State (1) & start fresh bout
    lda z:DP_EDGE
    bit #$2000
    beq @chk_l
    sep #$20
    .a8
    lda a:W_RIVAL_MODE
    eor #1
    sta a:W_RIVAL_MODE
    jsr reset_bout_scores
    jsr refresh_hud
    jmp @main_loop

@chk_l:
    .a16
    ; L ($0020): reset rival habit memory cleanly
    lda z:DP_EDGE
    bit #$0020
    beq @chk_st
    sep #$20
    .a8
    jsr reset_rival_memory
    jsr refresh_hud
    jmp @main_loop

@chk_st:
    .a16
    ; START ($1000): save 64-byte rival memory to SRAM; if bout is over, start a fresh bout!
    lda z:DP_EDGE
    bit #$1000
    beq @chk_act
    sep #$20
    .a8
    jsr save_sram_mem
    lda a:W_BOUT_OVER
    beq @st_done
    jsr reset_bout_scores
    jsr refresh_hud
@st_done:
    jmp @main_loop

@chk_act:
    .a16
    ; B ($8000)=LUNGE(0), Y ($4000)=PARRY(1), A ($0080)=FEINT(2)
    lda z:DP_EDGE
    bit #$8000
    bne @act_lunge
    bit #$4000
    bne @act_parry
    bit #$0080
    bne @act_feint
    sep #$20
    .a8
    jmp @main_loop

@act_lunge:
    sep #$20
    .a8
    lda #0
    bra @do_ex
@act_parry:
    sep #$20
    .a8
    lda #1
    bra @do_ex
@act_feint:
    sep #$20
    .a8
    lda #2
@do_ex:
    sta z:DP_P_ACT
    jsr resolve_exchange
    jsr refresh_hud
    jmp @main_loop
.endproc

.segment "HEADER"
.ifdef RIPOSTE_EXHIROM
    .byte "RIPOSTE 6M EXHIROM   "
    .byte $35, $02, $0d, $05, $01, $00, $00
.else
    .byte "RIPOSTE 4M HIROM     "
    .byte $31, $02, $0c, $05, $01, $00, $00
.endif
    .word 0, 0

.segment "VECTORS"
    .word 0, 0, rti_stub, rti_stub, rti_stub, nmi_handler, 0, rti_stub
    .word 0, 0, rti_stub, 0, rti_stub, nmi_handler, reset, rti_stub

.ifdef RIPOSTE_EXHIROM
.segment "FASTHEADER"
    .byte "RIPOSTE 6M EXHIROM   "
    .byte $35, $02, $0d, $05, $01, $00, $00
    .word 0, 0

.segment "FASTVECTORS"
    .word 0, 0, rti_stub, rti_stub, rti_stub, nmi_handler, 0, rti_stub
    .word 0, 0, rti_stub, 0, rti_stub, nmi_handler, reset, rti_stub
.endif
