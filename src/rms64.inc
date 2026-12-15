; Full-width attention RMSNorm, using the same fixed-point steps as rms_one.
; EMB_OUT is 64 signed Q11 words. N_INPUT is the resulting signed byte vector.
N_PEAK  = $0098
N_SHIFT = $009a
N_SUM   = $009c
N_HIGH  = $009e
N_R     = $00a0
N_M     = $00a2
N_E     = $00a4
N_GAIN  = $00a6
N_TMP   = $1600
N_INPUT = $0b80
N_SAT   = $0bc0
N_LIMIT = $00b2
N_QBITS = $00b4
PACK_M  = $00b6
PACK_E  = $00b8
PACK_TMP = $0f00
N_SOURCE = $00c0
N_GAIN_OFFSET = $00c2

.proc norm_magnitude
    .a16
    stz a:RS_SIGN
    cmp #$8000
    bcc @done
    inc a:RS_SIGN
    eor #$ffff
    inc a
@done:
    rts
.endproc

; Round a signed word using the current shared shift.
.proc norm_shift
    .a16
    jsr norm_magnitude
    sta a:RS_PROD
    stz a:RS_TOP
    lda a:N_SHIFT
    sta a:RS_SHIFT
    jmp scale_round
.endproc

; Signed A times signed RS_MUL, then round by RS_SHIFT.
.proc signed_magnitude_product
    .a16
    jsr norm_magnitude
    sta a:RS_LOW
    stz a:RS_HIGH
    lda a:RS_MUL
    bpl @multiply
    eor #$ffff
    inc a
    sta a:RS_MUL
    lda a:RS_SIGN
    eor #1
    sta a:RS_SIGN
@multiply:
    jmp scale_multiply
.endproc

.proc norm_product
    .a16
    jsr signed_magnitude_product
    jmp scale_round
.endproc

.proc clamp_byte
    .a16
    cmp #128
    bcc @done
    cmp #$ff81
    bcs @done
    cmp #$8000
    bcs @negative
    lda #127
    rts
@negative:
    lda #$ff81
@done:
    rts
.endproc

.proc rms64
    .a8
    .i16
    lda #NL_BANK
    pha
    plb
    rep #$20
    .a16
    stz a:RS_SAT
    stz a:N_PEAK
    stz a:N_SUM
    stz a:N_HIGH
    stz a:N_SHIFT
    ldx #0
@peak:
    txa
    clc
    adc a:N_SOURCE
    tay
    lda a:$0000,y
    jsr norm_magnitude
    cmp a:N_PEAK
    bcc @next
    sta a:N_PEAK
@next:
    inx
    inx
    cpx #128
    bne @peak
    lda a:N_PEAK
    bne @reduce
    jmp @zero
@reduce:
    cmp #128
    bcc @raise
    lsr a
    inc a:N_SHIFT
    bra @reduce
@raise:
    cmp #64
    bcs @square
    asl a
    dec a:N_SHIFT
    bra @raise
@square:
    ldx #0
@lane:
    txa
    clc
    adc a:N_SOURCE
    tay
    lda a:$0000,y
    jsr norm_shift
    jsr clamp_byte
    sta a:N_TMP,x
    jsr norm_magnitude
    asl a
    tay
    lda NL_ADDR,y
    clc
    adc a:N_SUM
    sta a:N_SUM
    bcc @more
    inc a:N_HIGH
@more:
    inx
    inx
    cpx #128
    bne @lane
    ; Normalize the 32-bit sum in base four, keeping its signed exponent.
    stz a:N_SHIFT
    lda a:N_SUM
    ora a:N_HIGH
    bne @range
    jmp @zero
@range:
    lda a:N_HIGH
    bne @divide
    lda a:N_SUM
    cmp #1024
    bcc @small
@divide:
    ldy #2
@half:
    lda a:N_HIGH
    lsr a
    sta a:N_HIGH
    lda a:N_SUM
    ror a
    sta a:N_SUM
    dey
    bne @half
    inc a:N_SHIFT
    bra @range
@small:
    cmp #256
    bcs @lookup
    asl a
    asl a
    dec a:N_SHIFT
    bra @small
@lookup:
    ; rsqrt starts at byte 512 and its first index is m - 256.
    asl a
    tay
    lda NL_ADDR,y
    sta a:N_R
    inc a:N_SHIFT
    sep #$20
    .a8
    lda #NG_BANK
    pha
    plb
    rep #$20
    .a16
    stz a:N_PEAK
    ldx #0
@gains:
.if .defined(TERMINAL_SETTINGS) .and .defined(DRY_HISTORY)
    check_edit
    rep #$20
    .a16
.endif
    lda a:N_SHIFT
    sta a:RS_SHIFT
    lda a:N_R
    sta a:RS_MUL
    lda a:N_TMP,x
    jsr norm_product
    sta a:N_GAIN
    txa
    clc
    adc a:N_GAIN_OFFSET
    tay
    lda NG_ADDR,y
    sta a:RS_MUL
    lda #11
    sta a:RS_SHIFT
    lda a:N_GAIN
    jsr norm_product
    sta a:N_TMP,x
    jsr norm_magnitude
    cmp a:N_PEAK
    bcc @gain_next
    sta a:N_PEAK
@gain_next:
    inx
    inx
    cpx #128
    bne @gains
    bra @pack
@zero:
    stz a:N_PEAK
@pack:
    lda #128
    sta a:N_LIMIT
    lda #11
    sta a:N_QBITS
    jsr quantize_words
    lda a:PACK_M
    sta a:N_M
    lda a:PACK_E
    sta a:N_E
    ldx #0
@copy:
    lda a:PACK_TMP,x
    sta a:N_INPUT,x
    inx
    inx
    cpx #64
    bne @copy
    lda a:RS_SAT
    sta a:N_SAT
    sep #$20
    .a8
    phk
    plb
    rts
.endproc

; N_TMP contains N_LIMIT bytes of signed words, with unsigned peak N_PEAK.
; Return packed signed bytes at PACK_TMP and a byte mantissa/exponent pair.
.proc quantize_words
    .a16
    .i16
    lda a:N_PEAK
    bne :+
    jmp @zero
:
    stz a:N_SHIFT
@down:
    cmp #256
    bcc @up
    lsr a
    inc a:N_SHIFT
    bra @down
@up:
    cmp #128
    bcs @recip
    asl a
    dec a:N_SHIFT
    bra @up
@recip:
    sec
    sbc #128
    asl a
    tay
    sep #$20
    .a8
    lda #NL_BANK
    pha
    plb
    rep #$20
    .a16
    lda NL_ADDR+13824,y
    sta a:N_R
    xba
    and #255
    sta a:PACK_M
    lda a:N_QBITS
    clc
    adc #7
    sec
    sbc a:N_SHIFT
    sta a:PACK_E
    ; Single-rounding activation quantization (#94):
    ; n = |v| << (8 - sh) in 0..=65535, m = PACK_M in 129..=255.
    ; Exact floor((n + m) / (2 * m)) == ((n / m) + 1) >> 1 via 5A22 $4204-$4206.
    lda #8
    sec
    sbc a:N_SHIFT
    sta a:N_SHIFT
    ldx #0
@quant:
.if .defined(TERMINAL_SETTINGS) .and .defined(DRY_HISTORY)
    check_edit
    rep #$20
    .a16
.endif
    stz a:N_GAIN
    lda a:N_TMP,x
    bpl @pos
    eor #$ffff
    inc a
    inc a:N_GAIN
@pos:
    ldy a:N_SHIFT
    beq @div_go
@shl:
    asl a
    dey
    bne @shl
@div_go:
    sta f:$004204
    sep #$20
    .a8
    lda a:PACK_M
    sta f:$004206
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    rep #$20
    .a16
    lda f:$004214
    inc a
    lsr a
    cmp #128
    bcc @clamped
    lda #127
@clamped:
    ldy a:N_GAIN
    beq @store
    eor #$ffff
    inc a
@store:
    sta a:N_GAIN
    txa
    lsr a
    tay
    sep #$20
    .a8
    lda a:N_GAIN
    sta a:PACK_TMP,y
    rep #$20
    .a16
    inx
    inx
    txa
    cmp a:N_LIMIT
    bne @quant
    bra @done
@zero:
    stz a:PACK_M
    stz a:PACK_E
    ldx #0
    lda #0
@clear:
    sta a:PACK_TMP,x
    inx
    inx
    txa
    asl a
    cmp a:N_LIMIT
    lda #0
    bcc @clear
@done:
    rts
.endproc
