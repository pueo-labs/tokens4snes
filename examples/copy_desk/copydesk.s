; Copy Desk (#170): newspaper wire-copy fact-checking desk over the #146 ROM clippings file.
; Original 65816 assembly. Builds cleanly on BOTH:
;   - 4 MiB FastROM HiROM ($31, cfg/hirom4m.cfg): cold archive sig at $C3:0000
;   - 6 MiB FastROM ExHiROM ($35, D24, cfg/exhirom6m.cfg, -D COPYDESK_EXHIROM):
;     hot code/font/wire/clippings in lower FastROM ($80/$C1/$C2), cold archive at $41:0000.
;
; Aesthetic: period 1991-1995 newsprint desk (Mode 1 BG3):
;   Field = newsprint cream ($56B5), Ink = press charcoal ($0842),
;   Highlight = editor's red grease pencil ($045D).
; Controls (pad only):
;   X     : Open Clippings File (live 65816 ROM card check -> CARD SUPPORTS / CONTRADICTS)
;   A     : STRIKE copy (mark FALSE with red grease pencil)
;   B     : PASS copy (send to Morning Edition press)
;   START : Print Morning Edition (commits career record to SRAM & starts fresh shift)
;   L     : Reset career battery SRAM record cleanly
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
WIRE_TBL_BASE = $c20010      ; 20 x 64 B wire item records
CARD_TBL_BASE = $c20600      ; 128 x 32 B #146 Clippings File cards
SRAM_SAVE     = $b06000      ; 32-byte CRC-16 protected career record

; Direct page ($20..$4F, D=$0000)
DP_LAST_PAD   = $20 ; u16
DP_EDGE       = $22 ; u16
DP_TMP0       = $24 ; u16
DP_TMP1       = $26 ; u16
DP_PAL_ATTR   = $28 ; u16
DP_CRC        = $2a ; u16
DP_ITEM_OFF   = $2c ; u16 (W_ITEM_IDX * 64)
DP_CARD_OFF   = $2e ; u16 (card_id * 32)
DP_ACTION     = $30 ; u8  (0=PASS, 1=STRIKE)
DP_IS_FALSE   = $31 ; u8
DP_CELL       = $32 ; u8  (0=clean_pass, 1=caught, 2=false_strike, 3=missed)

; WRAM state ($0200..$03FF; verified by copydesk-check)
W_CANARY      = $01b0 ; u16 = $AC35
W_READY       = $0200 ; u8  = 1 when booted
W_BOARD_KIND  = $0201 ; u8  = 4 (HiROM 4M) or 6 (ExHiROM 6M)
W_COLD_SIG    = $0202 ; u16 = $4344 ("CD") read from cold bank
W_ITEM_IDX    = $0204 ; u8  = 0..20
W_SHIFT_OVER  = $0205 ; u8  = 1 when all 20 items decided or printed
W_FILE_OPEN   = $0206 ; u8  = 1 when Clippings File drawer is open
W_CARD_VERD   = $0207 ; u8  = 0=closed, 1=CARD SUPPORTS, 2=CARD CONTRADICTS
W_LAST_CARD   = $0208 ; u8  = last opened card_id (0..127)
W_CAUGHT      = $0209 ; u8  = struck FALSE item (true positive)
W_FALSE_STRK  = $020a ; u8  = struck TRUE item (false positive)
W_MISSED      = $020b ; u8  = passed FALSE item (false negative)
W_CLEAN_PASS  = $020c ; u8  = passed TRUE item (true negative)
W_FILE_OPENS  = $020d ; u8  = Clippings File opens this shift
W_SHIFT_SCORE = $020e ; u16 = saturating non-negative shift score
W_SRAM_OK     = $0210 ; u8  = 1 if cold boot restored valid CRC SRAM
W_SHIFTS_PRNT = $0211 ; u8  = Morning Editions printed (SRAM)
W_BEST_SCORE  = $0212 ; u16 = career best score (SRAM)
W_TOT_CAUGHT  = $0214 ; u16 = career caught falsehoods (SRAM)
W_TOT_MISSED  = $0216 ; u16 = career missed falsehoods (SRAM)
W_RESET_CNT   = $0218 ; u8  = L career reset count
W_HUD_DIRTY   = $0219 ; u8
W_NMI_CNT     = $021a ; u16
W_SRAM_CRC    = $021c ; u16 = CRC-16 of saved SRAM record
W_PRINTED     = $021e ; u8  = 1 once current shift has been committed to career SRAM

; Shift decision log ($0280..$02CF): 20 x 4 B = [item_idx, action, cell, card_id]
W_DEC_LOG     = $0280
W_DEC_CNT     = $02d0 ; u8
W_SRAM_BUF    = $0300 ; 32 B SRAM staging buffer
W_BG3_MAP     = $1000 ; 2 KiB BG3 tilemap mirror

CANARY_VAL    = $ac35
NUM_ITEMS     = 20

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
.ifdef COPYDESK_EXHIROM
    jml f:fast_entry
.else
    jml f:fast_entry + $800000
.endif
.endproc

marker_str:
    .byte "TOKENS4SNES-COPY-DESK",0

.ifdef COPYDESK_EXHIROM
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

; Save 32-byte Copy Desk career record to battery SRAM ($B0:6000) with CRC-16.
.proc save_sram
    .a8
    .i16
    ldx #0
@z:
    stz a:W_SRAM_BUF,x
    inx
    cpx #32
    bne @z
    lda #$43                ; 'C'
    sta a:W_SRAM_BUF+0
    lda #$44                ; 'D'
    sta a:W_SRAM_BUF+1
    lda #$30                ; '0'
    sta a:W_SRAM_BUF+2
    lda #$31                ; '1'
    sta a:W_SRAM_BUF+3
    lda a:W_SHIFTS_PRNT
    sta a:W_SRAM_BUF+4
    rep #$20
    .a16
    lda a:W_BEST_SCORE
    sta a:W_SRAM_BUF+6
    lda a:W_TOT_CAUGHT
    sta a:W_SRAM_BUF+8
    lda a:W_TOT_MISSED
    sta a:W_SRAM_BUF+10
    sep #$20
    .a8
    lda a:W_FILE_OPENS
    sta a:W_SRAM_BUF+12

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

; Load 32-byte career record from battery SRAM ($B0:6000) if magic + CRC match.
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
    cmp #$43
    bne @invalid
    lda a:W_SRAM_BUF+1
    cmp #$44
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
    lda a:W_SRAM_BUF+6
    sta a:W_BEST_SCORE
    lda a:W_SRAM_BUF+8
    sta a:W_TOT_CAUGHT
    lda a:W_SRAM_BUF+10
    sta a:W_TOT_MISSED
    sep #$20
    .a8
    lda a:W_SRAM_BUF+4
    sta a:W_SHIFTS_PRNT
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

; X button: open Clippings File for current wire item & run live 65816 ROM card check!
.proc handle_open_file
    .a8
    .i16
    lda a:W_SHIFT_OVER
    beq @active
    rts
@active:
    lda a:W_ITEM_IDX
    rep #$20
    .a16
    and #$00ff
    asl
    asl
    asl
    asl
    asl
    asl
    sta z:DP_ITEM_OFF
    tax
    sep #$20
    .a8
    lda f:WIRE_TBL_BASE+0,x ; card_id (0..127)
    sta a:W_LAST_CARD

    ; Compare wire item's (claim_subj_hash, claim_val_hash) vs CARD_TBL_BASE[card_id]!
    rep #$20
    .a16
    and #$007f
    asl
    asl
    asl
    asl
    asl
    sta z:DP_CARD_OFF
    lda f:WIRE_TBL_BASE+2,x ; claim_subj_hash
    sta z:DP_TMP0
    lda f:WIRE_TBL_BASE+4,x ; claim_val_hash
    sta z:DP_TMP1
    ldx z:DP_CARD_OFF
    lda f:CARD_TBL_BASE+0,x ; card.subj_hash
    cmp z:DP_TMP0
    bne @contradicts
    lda f:CARD_TBL_BASE+2,x ; card.val_hash
    cmp z:DP_TMP1
    bne @contradicts
    sep #$20
    .a8
    lda #1                  ; CARD SUPPORTS!
    sta a:W_CARD_VERD
    bra @open_done
@contradicts:
    sep #$20
    .a8
    lda #2                  ; CARD CONTRADICTS!
    sta a:W_CARD_VERD
@open_done:
    lda #1
    sta a:W_FILE_OPEN
    inc a:W_FILE_OPENS
    rts
.endproc

; Handle editor decision DP_ACTION (0=PASS [B], 1=STRIKE [A]) on current wire item!
.proc handle_decision
    .a8
    .i16
    lda a:W_SHIFT_OVER
    beq @active
    rts
@active:
    lda a:W_ITEM_IDX
    rep #$20
    .a16
    and #$00ff
    asl
    asl
    asl
    asl
    asl
    asl
    sta z:DP_ITEM_OFF
    tax
    sep #$20
    .a8
    lda f:WIRE_TBL_BASE+1,x ; is_false (0=true, 1=false)
    sta z:DP_IS_FALSE

    lda z:DP_ACTION
    bne @do_strike

    ; --- PASS (B) ---
    lda z:DP_IS_FALSE
    bne @missed
    ; Clean pass (+1)
    stz z:DP_CELL
    inc a:W_CLEAN_PASS
    rep #$20
    .a16
    inc a:W_SHIFT_SCORE
    sep #$20
    .a8
    bra @log_dec

@missed:
    ; Missed falsehood (-3, saturating at 0)
    lda #3
    sta z:DP_CELL
    inc a:W_MISSED
    rep #$20
    .a16
    lda a:W_SHIFT_SCORE
    cmp #3
    bcc @zero_sc
    sec
    sbc #3
    sta a:W_SHIFT_SCORE
    bra @sc_done
@zero_sc:
    stz a:W_SHIFT_SCORE
@sc_done:
    sep #$20
    .a8
    bra @log_dec

@do_strike:
    ; --- STRIKE (A) ---
    lda z:DP_IS_FALSE
    beq @false_strike
    ; Caught falsehood (+2)
    lda #1
    sta z:DP_CELL
    inc a:W_CAUGHT
    rep #$20
    .a16
    lda a:W_SHIFT_SCORE
    clc
    adc #2
    sta a:W_SHIFT_SCORE
    sep #$20
    .a8
    bra @log_dec

@false_strike:
    ; Struck true copy (-2, saturating at 0)
    lda #2
    sta z:DP_CELL
    inc a:W_FALSE_STRK
    rep #$20
    .a16
    lda a:W_SHIFT_SCORE
    cmp #2
    bcc @zero_sc2
    sec
    sbc #2
    sta a:W_SHIFT_SCORE
    bra @sc_done2
@zero_sc2:
    stz a:W_SHIFT_SCORE
@sc_done2:
    sep #$20
    .a8

@log_dec:
    ; Append [item_idx, action, cell, card_id] to W_DEC_LOG
    lda a:W_DEC_CNT
    cmp #NUM_ITEMS
    bcs @adv
    rep #$20
    .a16
    and #$00ff
    asl
    asl
    tay
    sep #$20
    .a8
    lda a:W_ITEM_IDX
    sta a:W_DEC_LOG+0,y
    lda z:DP_ACTION
    sta a:W_DEC_LOG+1,y
    lda z:DP_CELL
    sta a:W_DEC_LOG+2,y
    ldx z:DP_ITEM_OFF
    lda f:WIRE_TBL_BASE+0,x
    sta a:W_DEC_LOG+3,y
    inc a:W_DEC_CNT

@adv:
    stz a:W_FILE_OPEN
    stz a:W_CARD_VERD
    inc a:W_ITEM_IDX
    lda a:W_ITEM_IDX
    cmp #NUM_ITEMS
    bcc @done
    lda #1
    sta a:W_SHIFT_OVER
@done:
    rts
.endproc

; START button: Print Morning Edition! First press commits career record to SRAM;
; a second press after printing starts a fresh shift without double-counting.
.proc handle_print_edition
    .a8
    .i16
    lda a:W_PRINTED
    beq @do_commit
    ; Already printed this shift: start a fresh shift cleanly!
    stz a:W_ITEM_IDX
    stz a:W_SHIFT_OVER
    stz a:W_PRINTED
    stz a:W_FILE_OPEN
    stz a:W_CARD_VERD
    stz a:W_CAUGHT
    stz a:W_FALSE_STRK
    stz a:W_MISSED
    stz a:W_CLEAN_PASS
    stz a:W_FILE_OPENS
    stz a:W_DEC_CNT
    rep #$20
    .a16
    stz a:W_SHIFT_SCORE
    sep #$20
    .a8
    rts
@do_commit:
    inc a:W_SHIFTS_PRNT
    rep #$20
    .a16
    lda a:W_SHIFT_SCORE
    cmp a:W_BEST_SCORE
    bcc @add_tot
    sta a:W_BEST_SCORE
@add_tot:
    lda a:W_CAUGHT
    and #$00ff
    clc
    adc a:W_TOT_CAUGHT
    sta a:W_TOT_CAUGHT
    lda a:W_MISSED
    and #$00ff
    clc
    adc a:W_TOT_MISSED
    sta a:W_TOT_MISSED
    sep #$20
    .a8
    lda #1
    sta a:W_SHIFT_OVER
    sta a:W_PRINTED
    jsr save_sram
    rts
.endproc

; L button: Clean reset of career battery SRAM record.
.proc handle_reset_career
    .a8
    .i16
    stz a:W_SHIFTS_PRNT
    rep #$20
    .a16
    stz a:W_BEST_SCORE
    stz a:W_TOT_CAUGHT
    stz a:W_TOT_MISSED
    sep #$20
    .a8
    inc a:W_RESET_CNT
    jsr save_sram
    rts
.endproc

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

.proc draw_wire_headline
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
    lda f:WIRE_TBL_BASE+8,x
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

.proc draw_clipping_card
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
    lda #$2400              ; editor's red grease pencil
    sta z:DP_PAL_ATTR
    sep #$20
    .a8
    ldx #0
    ldy #2
    jsr draw_row_32

    rep #$20
    .a16
    lda #$2000              ; press charcoal ink
    sta z:DP_PAL_ATTR
    sep #$20
    .a8
    lda a:W_ITEM_IDX
    cmp #NUM_ITEMS
    bcc @draw_item
    ldx #96                 ; EDITION READY
    ldy #8
    jsr draw_row_32
    bra @chk_file
@draw_item:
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
    jsr draw_wire_headline

@chk_file:
    lda a:W_FILE_OPEN
    beq @footer
    rep #$20
    .a16
    lda #$2400
    sta z:DP_PAL_ATTR
    sep #$20
    .a8
    lda a:W_CARD_VERD
    cmp #1
    beq @verd_ok
    ldx #64                 ; CARD CONTRADICTS
    bra @draw_v
@verd_ok:
    ldx #32                 ; CARD SUPPORTS
@draw_v:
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
    jsr draw_clipping_card

@footer:
    rep #$20
    .a16
    lda #$2000
    sta z:DP_PAL_ATTR
    sep #$20
    .a8
    ldx #128
    ldy #24
    jsr draw_row_32
    lda #1
    sta a:W_HUD_DIRTY
    rts
.endproc

str_table:
    .byte "  COPY DESK - MORNING EDITION   "
    .byte "  CLIPPINGS FILE: CARD SUPPORTS "
    .byte "  CLIPPINGS: CARD CONTRADICTS   "
    .byte "  SHIFT COMPLETE - PRESS START  "
    .byte "X:FILE A:STRIKE B:PASS ST:PRINT "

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

.ifdef COPYDESK_EXHIROM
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

    ; Period newsprint desk palette: Newsprint ($56B5), Charcoal ($0842), Editor Red ($045D)
    stz CGADD
    lda #$b5
    sta CGDATA
    lda #$56
    sta CGDATA
    lda #$42
    sta CGDATA
    lda #$08
    sta CGDATA
    lda #$5d
    sta CGDATA
    lda #$04
    sta CGDATA
    lda #$42
    sta CGDATA
    lda #$08
    sta CGDATA
    ; Pal 1 (editor's red grease pencil)
    lda #$b5
    sta CGDATA
    lda #$56
    sta CGDATA
    lda #$5d
    sta CGDATA
    lda #$04
    sta CGDATA
    lda #$42
    sta CGDATA
    lda #$08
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
    ; X ($0040): Open Clippings File
    lda z:DP_EDGE
    bit #$0040
    beq @chk_a
    sep #$20
    .a8
    jsr handle_open_file
    jsr refresh_hud
    jmp @main_loop

@chk_a:
    .a16
    ; A ($0080): STRIKE false copy
    lda z:DP_EDGE
    bit #$0080
    beq @chk_b
    sep #$20
    .a8
    lda #1
    sta z:DP_ACTION
    jsr handle_decision
    jsr refresh_hud
    jmp @main_loop

@chk_b:
    .a16
    ; B ($8000): PASS true copy
    lda z:DP_EDGE
    bit #$8000
    beq @chk_st
    sep #$20
    .a8
    stz z:DP_ACTION
    jsr handle_decision
    jsr refresh_hud
    jmp @main_loop

@chk_st:
    .a16
    ; START ($1000): Print Morning Edition (commits career record to battery SRAM)
    lda z:DP_EDGE
    bit #$1000
    beq @chk_l
    sep #$20
    .a8
    jsr handle_print_edition
    jsr refresh_hud
    jmp @main_loop

@chk_l:
    .a16
    ; L ($0020): Reset career battery SRAM record
    lda z:DP_EDGE
    bit #$0020
    beq @idle
    sep #$20
    .a8
    jsr handle_reset_career
    jsr refresh_hud
    jmp @main_loop

@idle:
    sep #$20
    .a8
    jmp @main_loop
.endproc

.segment "HEADER"
.ifdef COPYDESK_EXHIROM
    .byte "COPY DESK 6M EXHIROM "
    .byte $35, $02, $0d, $05, $01, $00, $00
.else
    .byte "COPY DESK 4M HIROM   "
    .byte $31, $02, $0c, $05, $01, $00, $00
.endif
    .word 0, 0

.segment "VECTORS"
    .word 0, 0, rti_stub, rti_stub, rti_stub, nmi_handler, 0, rti_stub
    .word 0, 0, rti_stub, 0, rti_stub, nmi_handler, reset, rti_stub

.ifdef COPYDESK_EXHIROM
.segment "FASTHEADER"
    .byte "COPY DESK 6M EXHIROM "
    .byte $35, $02, $0d, $05, $01, $00, $00
    .word 0, 0

.segment "FASTVECTORS"
    .word 0, 0, rti_stub, rti_stub, rti_stub, nmi_handler, 0, rti_stub
    .word 0, 0, rti_stub, 0, rti_stub, nmi_handler, reset, rti_stub
.endif
