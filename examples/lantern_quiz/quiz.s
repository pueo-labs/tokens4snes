; Lantern Quiz (#162): zero-stall SNES parlor quiz backed by the #146 ROM fact deck.
; Original 65816 assembly. Builds cleanly on BOTH:
;   - 4 MiB FastROM HiROM ($31, cfg/hirom4m.cfg): cold archive sig at $C3:0000
;   - 6 MiB FastROM ExHiROM ($35, D24, cfg/exhirom6m.cfg, -D QUIZ_EXHIROM):
;     hot code/font/deck in lower FastROM ($80/$C1/$C2), cold archive at $41:0000.
;
; Aesthetic: period 1991-1995 SNES quiz hall (Mode 1 BG3):
;   Field = slate hall ($18C6), Ink = cream parchment ($77BD),
;   Highlight = lantern gold ($1EFE).
; Controls (pad only):
;   B / Y / X / A : Buzz Choice 0 / 1 / 2 / 3 (supports equivalent-answer acceptance)
;   L             : Fact-Card Challenge (opens verified ROM card citation + CHECKED stamp)
;   SELECT        : Switch active parlor seat (P1 <-> P2)
;   R             : Toggle optional host-flavor banner (MODEL OFF default = 0)
;   START         : Rematch (advances to fresh disjoint 8-question slice + commits SRAM)
; Mode-7 safe: zero writes to $211B-$2120 or $4202/$4203.

.p816
.smart
.include "hw.inc"
.include "ppu_init.inc"

RDNMI         = $4210
HVBJOY        = $4212
JOY1L         = $4218
MDMAEN        = $420b

FONT_BANK     = $c1          ; $C1:0000 = 50 2bpp glyphs (800 B)
DECK_ADDR     = $c20000      ; $C2:0000 = Quiz header + 16x64B questions + 128x32B #146 cards
Q_TABLE_BASE  = $c20010      ; 16 x 64 B question records
CARD_TBL_BASE = $c20500      ; 128 x 32 B ROM fact cards: [subj_h(u16), val_h(u16), 28B text]
SRAM_SAVE     = $b06000      ; 32-byte CRC-16 protected parlor high-score record

; Direct page ($20..$4F, D=$0000)
DP_LAST_PAD   = $20 ; u16
DP_EDGE       = $22 ; u16
DP_TMP0       = $24 ; u16
DP_TMP1       = $26 ; u16
DP_PAL_ATTR   = $28 ; u16
DP_CRC        = $2a ; u16
DP_CHOICE     = $2c ; u8  (0..3)
DP_Q_ABS      = $2d ; u8  absolute question index (0..15)
DP_Q_OFF      = $2e ; u16 question byte offset (q_abs * 64)
DP_CARD_OFF   = $30 ; u16 card byte offset (card_id * 32)
DP_BIT        = $32 ; u8

; WRAM state ($0200..$03FF; verified by quiz-check)
W_CANARY      = $01b0 ; u16 = $AC35
W_READY       = $0200 ; u8  = 1 when booted
W_BOARD_KIND  = $0201 ; u8  = 4 (HiROM 4M) or 6 (ExHiROM 6M)
W_COLD_SIG    = $0202 ; u16 = $4C51 ("LQ") read from cold bank
W_SLICE_BASE  = $0204 ; u8  = 0 or 8 (non-repeating rematch slices!)
W_Q_IN_ROUND  = $0205 ; u8  = 0..8
W_ROUND_OVER  = $0206 ; u8  = 1 when 8 questions answered
W_ACTIVE_PLR  = $0207 ; u8  = 0 (P1) or 1 (P2)
W_P1_SCORE    = $0208 ; u8
W_P2_SCORE    = $0209 ; u8
W_MODEL_ON    = $020a ; u8  = 0 (MODEL OFF default) or 1
W_LAST_RESULT = $020b ; u8  = 0=none, 1=exact right, 2=equiv right, 3=wrong
W_CHALL_OPEN  = $020c ; u8  = 1 when Fact-Card Challenge drawer is open
W_LAST_CARD   = $020d ; u8  = last challenged ROM card_id (0..127)
W_LAST_CHECK  = $020e ; u8  = 1 when ROM card guard verified CHECKED
W_CHALLENGES  = $020f ; u8  = total Fact-Card Challenges opened
W_SRAM_OK     = $0210 ; u8  = 1 if cold boot restored valid CRC SRAM
W_BEST_P1     = $0211 ; u8  = career best P1 score (SRAM)
W_BEST_P2     = $0212 ; u8  = career best P2 score (SRAM)
W_MATCHES     = $0213 ; u8  = completed matches (SRAM)
W_REMATCHES   = $0214 ; u8  = START rematches pressed
W_NMI_CNT     = $0216 ; u16
W_HUD_DIRTY   = $0218 ; u8
W_LAST_Q_IDX  = $0219 ; u8  = last answered question index (for L challenge)
W_SRAM_CRC    = $021a ; u16 = CRC-16 of saved SRAM record

; Answer log ($0280..$02BF): up to 16 x 4 B = [q_abs, choice, result, card_id]
W_ANS_LOG     = $0280
W_ANS_CNT     = $02c0 ; u8
W_SRAM_BUF    = $0300 ; 32 B SRAM staging buffer
W_BG3_MAP     = $1000 ; 2 KiB BG3 tilemap mirror

CANARY_VAL    = $ac35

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
.ifdef QUIZ_EXHIROM
    jml f:fast_entry
.else
    jml f:fast_entry + $800000
.endif
.endproc

marker_str:
    .byte "TOKENS4SNES-LANTERN-QUIZ",0

.ifdef QUIZ_EXHIROM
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

; Save 32-byte parlor record to battery SRAM ($B0:6000) with CRC-16.
.proc save_sram
    .a8
    .i16
    ldx #0
@z:
    stz a:W_SRAM_BUF,x
    inx
    cpx #32
    bne @z
    lda #$4c                ; 'L'
    sta a:W_SRAM_BUF+0
    lda #$51                ; 'Q'
    sta a:W_SRAM_BUF+1
    lda #$30                ; '0'
    sta a:W_SRAM_BUF+2
    lda #$31                ; '1'
    sta a:W_SRAM_BUF+3
    lda a:W_BEST_P1
    sta a:W_SRAM_BUF+4
    lda a:W_BEST_P2
    sta a:W_SRAM_BUF+5
    lda a:W_MATCHES
    sta a:W_SRAM_BUF+6
    lda a:W_CHALLENGES
    sta a:W_SRAM_BUF+7
    lda a:W_SLICE_BASE
    sta a:W_SRAM_BUF+8

    ldx #W_SRAM_BUF
    ldy #30
    jsr crc16_wram
    rep #$20
    .a16
    lda z:DP_CRC
    sta a:W_SRAM_BUF+30
    sta a:W_SRAM_CRC
    sep #$20
    .a8
    ldx #0
@cp:
    lda a:W_SRAM_BUF,x
    sta f:SRAM_SAVE,x
    inx
    cpx #32
    bne @cp
    rts
.endproc

; Load 32-byte parlor record from battery SRAM ($B0:6000) if magic + CRC match.
.proc load_sram
    .a8
    .i16
    ldx #0
@cp:
    lda f:SRAM_SAVE,x
    sta a:W_SRAM_BUF,x
    inx
    cpx #32
    bne @cp
    lda a:W_SRAM_BUF+0
    cmp #$4c
    bne @invalid
    lda a:W_SRAM_BUF+1
    cmp #$51
    bne @invalid
    lda a:W_SRAM_BUF+2
    cmp #$30
    bne @invalid
    lda a:W_SRAM_BUF+3
    cmp #$31
    bne @invalid
    ldx #W_SRAM_BUF
    ldy #30
    jsr crc16_wram
    rep #$20
    .a16
    lda z:DP_CRC
    cmp a:W_SRAM_BUF+30
    bne @invalid_a16
    sta a:W_SRAM_CRC
    sep #$20
    .a8
    lda a:W_SRAM_BUF+4
    sta a:W_BEST_P1
    lda a:W_SRAM_BUF+5
    sta a:W_BEST_P2
    lda a:W_SRAM_BUF+6
    sta a:W_MATCHES
    lda a:W_SRAM_BUF+7
    sta a:W_CHALLENGES
    lda a:W_SRAM_BUF+8
    and #$08
    sta a:W_SLICE_BASE
    lda #1
    sta a:W_SRAM_OK
    rts
@invalid_a16:
    sep #$20
    .a8
@invalid:
    stz a:W_SRAM_OK
    rts
.endproc

; Handle player buzzing choice DP_CHOICE (0..3) on current question!
.proc handle_buzz
    .a8
    .i16
    lda a:W_ROUND_OVER
    beq @active
    rts
@active:
    ; Compute absolute question index = (W_SLICE_BASE + W_Q_IN_ROUND) & $0F
    lda a:W_SLICE_BASE
    clc
    adc a:W_Q_IN_ROUND
    and #$0f
    sta z:DP_Q_ABS
    sta a:W_LAST_Q_IDX

    ; Q byte offset = q_abs * 64
    rep #$20
    .a16
    and #$00ff
    asl
    asl
    asl
    asl
    asl
    asl
    sta z:DP_Q_OFF
    tax
    sep #$20
    .a8

    ; Compute choice bit = (1 << DP_CHOICE)
    lda z:DP_CHOICE
    beq @bit_ready
    cmp #1
    beq @b1
    cmp #2
    beq @b2
    lda #$08
    bra @bit_store
@b1:
    lda #$02
    bra @bit_store
@b2:
    lda #$04
    bra @bit_store
@bit_ready:
    lda #$01
@bit_store:
    sta z:DP_BIT

    ; Check equiv_mask at Q_TABLE_BASE + 2,x
    lda f:Q_TABLE_BASE+2,x
    and z:DP_BIT
    beq @wrong

    ; Accepted! Distinguish canonical choice (result=1) vs equivalent answer (result=2)!
    lda f:Q_TABLE_BASE+1,x
    cmp z:DP_CHOICE
    beq @canon_ok
    lda #2
    bra @award
@canon_ok:
    lda #1
@award:
    sta a:W_LAST_RESULT
    lda a:W_ACTIVE_PLR
    bne @p2_pt
    inc a:W_P1_SCORE
    bra @log_ans
@p2_pt:
    inc a:W_P2_SCORE
    bra @log_ans

@wrong:
    lda #3
    sta a:W_LAST_RESULT

@log_ans:
    ; Append [q_abs, choice, result, card_id] to W_ANS_LOG if W_ANS_CNT < 16
    lda a:W_ANS_CNT
    cmp #16
    bcs @adv_q
    rep #$20
    .a16
    and #$00ff
    asl
    asl
    tay
    sep #$20
    .a8
    lda z:DP_Q_ABS
    sta a:W_ANS_LOG+0,y
    lda z:DP_CHOICE
    sta a:W_ANS_LOG+1,y
    lda a:W_LAST_RESULT
    sta a:W_ANS_LOG+2,y
    ldx z:DP_Q_OFF
    lda f:Q_TABLE_BASE+0,x  ; card_id
    sta a:W_ANS_LOG+3,y
    inc a:W_ANS_CNT

@adv_q:
    stz a:W_CHALL_OPEN
    inc a:W_Q_IN_ROUND
    lda a:W_Q_IN_ROUND
    cmp #8
    bcc @done
    ; Round finished! Update career bests & commit SRAM
    lda #1
    sta a:W_ROUND_OVER
    lda a:W_P1_SCORE
    cmp a:W_BEST_P1
    bcc @chk_b2
    sta a:W_BEST_P1
@chk_b2:
    lda a:W_P2_SCORE
    cmp a:W_BEST_P2
    bcc @inc_m
    sta a:W_BEST_P2
@inc_m:
    inc a:W_MATCHES
    jsr save_sram
@done:
    rts
.endproc

; L button: Fact-Card Challenge! Verifies ROM card guard natively on 65816!
.proc handle_challenge
    .a8
    .i16
    ; Challenge current question if none answered yet, else last answered question
    lda a:W_ANS_CNT
    bne @use_last
    lda a:W_SLICE_BASE
    clc
    adc a:W_Q_IN_ROUND
    and #$0f
    bra @have_q
@use_last:
    lda a:W_LAST_Q_IDX
@have_q:
    sta z:DP_Q_ABS
    rep #$20
    .a16
    and #$00ff
    asl
    asl
    asl
    asl
    asl
    asl
    sta z:DP_Q_OFF
    tax
    sep #$20
    .a8
    lda f:Q_TABLE_BASE+0,x  ; card_id (0..127)
    sta a:W_LAST_CARD

    ; Look up CARD_TBL_BASE + card_id * 32 and verify (subj_hash, val_hash) match!
    rep #$20
    .a16
    and #$007f
    asl
    asl
    asl
    asl
    asl
    sta z:DP_CARD_OFF
    lda f:Q_TABLE_BASE+4,x  ; q.subj_hash
    sta z:DP_TMP0
    lda f:Q_TABLE_BASE+6,x  ; q.val_hash
    sta z:DP_TMP1
    ldx z:DP_CARD_OFF
    lda f:CARD_TBL_BASE+0,x ; card.subj_hash
    cmp z:DP_TMP0
    bne @guard_fail
    lda f:CARD_TBL_BASE+2,x ; card.val_hash
    cmp z:DP_TMP1
    bne @guard_fail
    sep #$20
    .a8
    lda #1
    sta a:W_LAST_CHECK
    bra @open_drawer
@guard_fail:
    sep #$20
    .a8
    stz a:W_LAST_CHECK
@open_drawer:
    lda #1
    sta a:W_CHALL_OPEN
    inc a:W_CHALLENGES
    rts
.endproc

; START button: Rematch! Advance cleanly to disjoint 8-question slice + save SRAM.
.proc handle_rematch
    .a8
    .i16
    lda a:W_SLICE_BASE
    clc
    adc #8
    and #$0f
    sta a:W_SLICE_BASE
    stz a:W_Q_IN_ROUND
    stz a:W_ROUND_OVER
    stz a:W_P1_SCORE
    stz a:W_P2_SCORE
    stz a:W_LAST_RESULT
    stz a:W_CHALL_OPEN
    lda a:W_ANS_CNT
    cmp #16
    bcc @keep_log
    stz a:W_ANS_CNT
@keep_log:
    inc a:W_REMATCHES
    jsr save_sram
    rts
.endproc

; ASCII -> 2bpp glyph index (A-Z=1..26, 0-9=27..36, ':'=37, '-'=38, space=0)
.proc ascii_to_tile
    .a8
    .i16
    cmp #$41
    bcc @not_let
    cmp #$5b
    bcs @not_let
    sec
    sbc #$40
    rts
@not_let:
    cmp #$30
    bcc @not_dig
    cmp #$3a
    bcs @not_dig
    sec
    sbc #$15
    rts
@not_dig:
    cmp #$3a
    beq @colon
    cmp #$2d
    beq @dash
    lda #0
    rts
@colon:
    lda #37
    rts
@dash:
    lda #38
    rts
.endproc

; Draw 32-char string from f:str_table+X at BG3 row Y.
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

; Draw 32-char question text from f:Q_TABLE_BASE+8+X at BG3 row Y.
.proc draw_q_prompt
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
    lda f:Q_TABLE_BASE+8,x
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

; Draw 28-char ROM card citation from f:CARD_TBL_BASE+4+X at BG3 row Y (col 2).
.proc draw_card_line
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
    clc
    adc #4
    tay
    sep #$20
    .a8
    lda #28
    sta z:DP_TMP0
@lp:
    lda f:CARD_TBL_BASE+4,x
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
    lda #$2400              ; lantern gold highlight
    sta z:DP_PAL_ATTR
    sep #$20
    .a8
    ldx #0
    ldy #2
    jsr draw_row_32

    rep #$20
    .a16
    lda #$2000              ; parchment ink
    sta z:DP_PAL_ATTR
    sep #$20
    .a8
    ; Draw current question prompt (or round-complete banner once Q7 finishes)
    lda a:W_ROUND_OVER
    beq @draw_cur_q
    ldx #96
    ldy #8
    jsr draw_row_32
    bra @chk_chall
@draw_cur_q:
    lda a:W_SLICE_BASE
    clc
    adc a:W_Q_IN_ROUND
    and #$0f
    rep #$20
    .a16
    and #$00ff
    asl
    asl
    asl
    asl
    asl
    asl
    tax
    sep #$20
    .a8
    ldy #8
    jsr draw_q_prompt

@chk_chall:
    ; If Fact-Card Challenge open, draw exact CHECKED or GUARD FAILED banner
    lda a:W_CHALL_OPEN
    beq @footer
    rep #$20
    .a16
    lda #$2400
    sta z:DP_PAL_ATTR
    sep #$20
    .a8
    lda a:W_LAST_CHECK
    bne @chall_ok
    ldx #128
    bra @chall_draw
@chall_ok:
    ldx #32
@chall_draw:
    ldy #14
    jsr draw_row_32
    lda a:W_LAST_CARD
    rep #$20
    .a16
    and #$007f
    asl
    asl
    asl
    asl
    asl
    tax
    sep #$20
    .a8
    ldy #16
    jsr draw_card_line

@footer:
    rep #$20
    .a16
    lda #$2000
    sta z:DP_PAL_ATTR
    sep #$20
    .a8
    ldx #64
    ldy #24
    jsr draw_row_32
    lda #1
    sta a:W_HUD_DIRTY
    rts
.endproc

str_table:
    .byte "  LANTERN QUIZ - PARLOR HALL    "
    .byte "  ROM FACT CARD: CHECKED        "
    .byte "B/Y/X/A:BUZZ L:CARD START:NEW   "
    .byte "  ROUND COMPLETE - START:NEW    "
    .byte "  ROM FACT CARD: GUARD FAILED   "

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

.ifdef QUIZ_EXHIROM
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

    jsr load_sram

    ; Period quiz hall palette: Slate ($18C6), Cream ($77BD), Lantern Gold ($1EFE)
    stz CGADD
    lda #$c6
    sta CGDATA
    lda #$18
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
    ; Pal 1 (lantern gold highlight)
    lda #$c6
    sta CGDATA
    lda #$18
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
    ; L ($0020): Fact-Card Challenge
    lda z:DP_EDGE
    bit #$0020
    beq @chk_sel
    sep #$20
    .a8
    jsr handle_challenge
    jsr refresh_hud
    jmp @main_loop

@chk_sel:
    .a16
    ; SELECT ($2000): switch active seat (P1 <-> P2)
    lda z:DP_EDGE
    bit #$2000
    beq @chk_r
    sep #$20
    .a8
    lda a:W_ACTIVE_PLR
    eor #1
    sta a:W_ACTIVE_PLR
    jsr refresh_hud
    jmp @main_loop

@chk_r:
    .a16
    ; R ($0010): toggle optional MODEL ON/OFF (MODEL OFF default = 0)
    lda z:DP_EDGE
    bit #$0010
    beq @chk_st
    sep #$20
    .a8
    lda a:W_MODEL_ON
    eor #1
    sta a:W_MODEL_ON
    jsr refresh_hud
    jmp @main_loop

@chk_st:
    .a16
    ; START ($1000): Rematch (fresh disjoint 8-question slice + SRAM commit)
    lda z:DP_EDGE
    bit #$1000
    beq @chk_buzz
    sep #$20
    .a8
    jsr handle_rematch
    jsr refresh_hud
    jmp @main_loop

@chk_buzz:
    .a16
    ; B ($8000)=0, Y ($4000)=1, X ($0040)=2, A ($0080)=3
    lda z:DP_EDGE
    bit #$8000
    bne @ch0
    bit #$4000
    bne @ch1
    bit #$0040
    bne @ch2
    bit #$0080
    bne @ch3
    sep #$20
    .a8
    jmp @main_loop

@ch0:
    sep #$20
    .a8
    lda #0
    bra @do_buzz
@ch1:
    sep #$20
    .a8
    lda #1
    bra @do_buzz
@ch2:
    sep #$20
    .a8
    lda #2
    bra @do_buzz
@ch3:
    sep #$20
    .a8
    lda #3
@do_buzz:
    sta z:DP_CHOICE
    jsr handle_buzz
    jsr refresh_hud
    jmp @main_loop
.endproc

.segment "HEADER"
.ifdef QUIZ_EXHIROM
    .byte "LANTERN QUIZ 6M EXHI "
    .byte $35, $02, $0d, $05, $01, $00, $00
.else
    .byte "LANTERN QUIZ 4M HIROM"
    .byte $31, $02, $0c, $05, $01, $00, $00
.endif
    .word 0, 0

.segment "VECTORS"
    .word 0, 0, rti_stub, rti_stub, rti_stub, nmi_handler, 0, rti_stub
    .word 0, 0, rti_stub, 0, rti_stub, nmi_handler, reset, rti_stub

.ifdef QUIZ_EXHIROM
.segment "FASTHEADER"
    .byte "LANTERN QUIZ 6M EXHI "
    .byte $35, $02, $0d, $05, $01, $00, $00
    .word 0, 0

.segment "FASTVECTORS"
    .word 0, 0, rti_stub, rti_stub, rti_stub, nmi_handler, 0, rti_stub
    .word 0, 0, rti_stub, 0, rti_stub, nmi_handler, reset, rti_stub
.endif
