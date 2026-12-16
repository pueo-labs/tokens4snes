; Fair Copy (#164): pad-only writing desk with word chips, opt-in ROM rhyme helper,
; explicit before/after rewrite preview, and exact token-ID battery SRAM export.
; Builds cleanly on BOTH:
;   - 4 MiB FastROM HiROM ($31, cfg/hirom4m.cfg): cold archive sig at $C3:0000
;   - 6 MiB FastROM ExHiROM ($35, D24, cfg/exhirom6m.cfg, -D FAIRCOPY_EXHIROM):
;     hot code/rhyme table in lower FastROM ($80/$C2), cold archive at $41:0000.
;
; Aesthetic: warm paper ($6B7B), blue-black ink ($2082), red pencil ($045D). Mode-7 safe.
; Controls (pad only):
;   UP / DOWN : Select word token ID (0..15) in desk palette
;   A         : Append selected word (OR accept staged rhyme/rewrite chip explicitly!)
;   X         : Propose opt-in Rhyme helper chip for previous line's end word (never auto-inserts!)
;   L         : Stage before/after Tighten rewrite on last token (A accepts, B rejects!)
;   B         : Reject staged helper/rewrite chip without altering the poem
;   START     : Commit token-ID poem to CRC-16 battery SRAM ($B0:6000) for exact PC export

.p816
.smart
.include "hw.inc"
.include "ppu_init.inc"

RDNMI         = $4210
HVBJOY        = $4212
JOY1L         = $4218

RHYME_TBL     = $c20000      ; 16 B: RHYME_PARTNER[tok_id] -> rhyming token ID
SRAM_POEM     = $b06000      ; 48 B: ["FC01"(4B), tok_len(1B), accepted_chips(1B),
                             ;        rewrites_ok(1B), rewrites_rej(1B), toks[32], pad(6B), crc16(2B)]
CANARY_VAL    = $ac35
MAX_TOKS      = 32

; Direct page ($20..$3F)
DP_LAST_PAD   = $20 ; u16
DP_EDGE       = $22 ; u16
DP_CRC        = $24 ; u16

; WRAM state ($0200..$02FF; verified by faircopy-check)
W_CANARY      = $01b0 ; u16 = $AC35
W_READY       = $0200 ; u8  = 1
W_BOARD_KIND  = $0201 ; u8  = 4 or 6
W_COLD_SIG    = $0202 ; u16 = $4643 ("FC")
W_CUR_WORD    = $0204 ; u8  = 0..15 cursor
W_TOK_LEN     = $0205 ; u8  = 0..32 committed poem token count
W_MODEL_ON    = $0206 ; u8  = 0 (MODEL OFF usable default)
W_PENDING_MD  = $0207 ; u8  = 0=none, 1=RHYME_CHIP, 2=REWRITE_DIFF
W_PENDING_TOK = $0208 ; u8  = proposed token ID (only inserted on explicit A!)
W_CHIPS_ACC   = $0209 ; u8  = opt-in rhyme chips explicitly accepted
W_REWR_ACC    = $020a ; u8  = before/after rewrites explicitly accepted
W_REWR_REJ    = $020b ; u8  = staged chips/rewrites rejected with B
W_SRAM_OK     = $020c ; u8  = 1 if cold boot restored valid poem SRAM
W_SRAM_CRC    = $020e ; u16
W_NMI_CNT     = $0210 ; u16
W_POEM_TOKS   = $0240 ; 32 B saved poem token IDs (0..15)
W_SRAM_BUF    = $0280 ; 48 B staging buffer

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
    sta $420d
    lda #$80
    sta INIDISP
    ppu_quiet
    stz NMITIMEN
    stz HDMAEN
.ifdef FAIRCOPY_EXHIROM
    jml f:fast_entry
.else
    jml f:fast_entry + $800000
.endif
.endproc

marker_str:
    .byte "TOKENS4SNES-FAIR-COPY",0

.ifdef FAIRCOPY_EXHIROM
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

.proc save_sram
    .a8
    .i16
    ldx #0
@z:
    stz a:W_SRAM_BUF,x
    inx
    cpx #48
    bne @z
    lda #$46                ; 'F'
    sta a:W_SRAM_BUF+0
    lda #$43                ; 'C'
    sta a:W_SRAM_BUF+1
    lda #$30                ; '0'
    sta a:W_SRAM_BUF+2
    lda #$31                ; '1'
    sta a:W_SRAM_BUF+3
    lda a:W_TOK_LEN
    sta a:W_SRAM_BUF+4
    lda a:W_CHIPS_ACC
    sta a:W_SRAM_BUF+5
    lda a:W_REWR_ACC
    sta a:W_SRAM_BUF+6
    lda a:W_REWR_REJ
    sta a:W_SRAM_BUF+7
    ldx #0
@cp:
    lda a:W_POEM_TOKS,x
    sta a:W_SRAM_BUF+8,x
    inx
    cpx #MAX_TOKS
    bne @cp
    ldx #W_SRAM_BUF
    ldy #46
    jsr crc16_wram
    rep #$20
    .a16
    lda z:DP_CRC
    sta a:W_SRAM_BUF+46
    sta a:W_SRAM_CRC
    sep #$20
    .a8
    ldx #0
@wr:
    lda a:W_SRAM_BUF,x
    sta f:SRAM_POEM,x
    inx
    cpx #48
    bne @wr
    rts
.endproc

.proc load_sram
    .a8
    .i16
    ldx #0
@rd:
    lda f:SRAM_POEM,x
    sta a:W_SRAM_BUF,x
    inx
    cpx #48
    bne @rd
    lda a:W_SRAM_BUF+0
    cmp #$46
    bne @bad
    lda a:W_SRAM_BUF+1
    cmp #$43
    bne @bad
    lda a:W_SRAM_BUF+2
    cmp #$30
    bne @bad
    lda a:W_SRAM_BUF+3
    cmp #$31
    bne @bad
    ldx #W_SRAM_BUF
    ldy #46
    jsr crc16_wram
    rep #$20
    .a16
    lda z:DP_CRC
    cmp a:W_SRAM_BUF+46
    bne @bad16
    sta a:W_SRAM_CRC
    sep #$20
    .a8
    lda a:W_SRAM_BUF+4
    cmp #(MAX_TOKS + 1)
    bcs @bad
    sta a:W_TOK_LEN
    lda a:W_SRAM_BUF+5
    sta a:W_CHIPS_ACC
    lda a:W_SRAM_BUF+6
    sta a:W_REWR_ACC
    lda a:W_SRAM_BUF+7
    sta a:W_REWR_REJ
    ldx #0
@cp:
    lda a:W_SRAM_BUF+8,x
    sta a:W_POEM_TOKS,x
    inx
    cpx #MAX_TOKS
    bne @cp
    lda #1
    sta a:W_SRAM_OK
    rts
@bad16:
    sep #$20
    .a8
@bad:
    stz a:W_SRAM_OK
    rts
.endproc

.proc append_tok_a
    .a8
    .i16
    pha
    lda a:W_TOK_LEN
    cmp #MAX_TOKS
    bcs @full
    rep #$20
    .a16
    and #$00ff
    tax
    sep #$20
    .a8
    pla
    sta a:W_POEM_TOKS,x
    inc a:W_TOK_LEN
    rts
@full:
    pla
    rts
.endproc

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
    cpx #$0100
    bne @clr
    sep #$20
    .a8

.ifdef FAIRCOPY_EXHIROM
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

    ; Period paper palette: Paper ($6B7B), Blue-Black ($2082), Red Pencil ($045D)
    stz CGADD
    lda #$7b
    sta CGDATA
    lda #$6b
    sta CGDATA
    lda #$82
    sta CGDATA
    lda #$20
    sta CGDATA
    lda #$5d
    sta CGDATA
    lda #$04
    sta CGDATA

    stz BGMODE
    stz TM
    stz TS
    rep #$20
    .a16
    stz z:DP_LAST_PAD
    sep #$20
    .a8
    lda #$0f
    sta INIDISP
    lda #1
    sta a:W_READY
    lda #$81
    sta NMITIMEN

@main_loop:
    jsr poll_frame
    rep #$20
    .a16
    lda z:DP_EDGE
    bne @has_btn
    sep #$20
    .a8
    jmp @main_loop

@has_btn:
    .a16
    bit #$0400              ; DOWN: next word
    bne @b_dn
    bit #$0800              ; UP: prev word
    bne @b_up
    bit #$0040              ; X: propose opt-in rhyme chip (never auto-inserts!)
    bne @b_x
    bit #$0020              ; L: stage before/after rewrite on last token
    bne @b_l
    bit #$0080              ; A: accept staged chip/rewrite OR insert cursor word
    beq :+
    jmp @b_a
:
    bit #$8000              ; B: reject staged chip/rewrite
    beq :+
    jmp @b_b
:
    bit #$1000              ; START: save poem token IDs to battery SRAM
    beq :+
    jmp @b_st
:
    sep #$20
    .a8
    jmp @main_loop

@b_dn:
    sep #$20
    .a8
    lda a:W_CUR_WORD
    inc a
    and #$0f
    sta a:W_CUR_WORD
    jmp @main_loop

@b_up:
    sep #$20
    .a8
    lda a:W_CUR_WORD
    dec a
    and #$0f
    sta a:W_CUR_WORD
    jmp @main_loop

@b_x:
    ; Propose opt-in rhyme partner for last poem token via ROM RHYME_TBL (never auto-inserts!)
    sep #$20
    .a8
    lda a:W_TOK_LEN
    beq @x_done
    dec a
    rep #$20
    .a16
    and #$00ff
    tax
    sep #$20
    .a8
    lda a:W_POEM_TOKS,x
    rep #$20
    .a16
    and #$000f
    tax
    sep #$20
    .a8
    lda f:RHYME_TBL,x
    sta a:W_PENDING_TOK
    lda #1                  ; RHYME_CHIP staged
    sta a:W_PENDING_MD
@x_done:
    jmp @main_loop

@b_l:
    ; Stage before/after Tighten rewrite replacing last token with W_CUR_WORD
    sep #$20
    .a8
    lda a:W_TOK_LEN
    beq @l_done
    lda a:W_CUR_WORD
    sta a:W_PENDING_TOK
    lda #2                  ; REWRITE_DIFF staged
    sta a:W_PENDING_MD
@l_done:
    jmp @main_loop

@b_a:
    sep #$20
    .a8
    lda a:W_PENDING_MD
    beq @ins_cur
    cmp #1
    beq @acc_rhyme
    ; Accept REWRITE_DIFF (replace last token explicitly!)
    lda a:W_TOK_LEN
    dec a
    rep #$20
    .a16
    and #$00ff
    tax
    sep #$20
    .a8
    lda a:W_PENDING_TOK
    sta a:W_POEM_TOKS,x
    inc a:W_REWR_ACC
    stz a:W_PENDING_MD
    jmp @main_loop
@acc_rhyme:
    lda a:W_PENDING_TOK
    jsr append_tok_a
    inc a:W_CHIPS_ACC
    stz a:W_PENDING_MD
    jmp @main_loop
@ins_cur:
    lda a:W_CUR_WORD
    jsr append_tok_a
    jmp @main_loop

@b_b:
    sep #$20
    .a8
    lda a:W_PENDING_MD
    beq @b_done
    stz a:W_PENDING_MD
    inc a:W_REWR_REJ
@b_done:
    jmp @main_loop

@b_st:
    sep #$20
    .a8
    jsr save_sram
    jmp @main_loop
.endproc

.segment "HEADER"
.ifdef FAIRCOPY_EXHIROM
    .byte "FAIR COPY 6M EXHIROM "
    .byte $35, $02, $0d, $05, $01, $00, $00
.else
    .byte "FAIR COPY 4M HIROM   "
    .byte $31, $02, $0c, $05, $01, $00, $00
.endif
    .word 0, 0

.segment "VECTORS"
    .word 0, 0, rti_stub, rti_stub, rti_stub, nmi_handler, 0, rti_stub
    .word 0, 0, rti_stub, 0, rti_stub, nmi_handler, reset, rti_stub

.ifdef FAIRCOPY_EXHIROM
.segment "FASTHEADER"
    .byte "FAIR COPY 6M EXHIROM "
    .byte $35, $02, $0d, $05, $01, $00, $00
    .word 0, 0

.segment "FASTVECTORS"
    .word 0, 0, rti_stub, rti_stub, rti_stub, nmi_handler, 0, rti_stub
    .word 0, 0, rti_stub, 0, rti_stub, nmi_handler, reset, rti_stub
.endif
