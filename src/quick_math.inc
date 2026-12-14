; The editor supplies a draft of alphabet tiles and spaces.
; Only a completely parsed request can publish a result or receipt.
; Entry and return use A8/I8, DP zero and DBR in the editor ROM bank.
QM_RESULT = $0500
QM_OP     = $0520
QM_LHS    = $0521
QM_RHS    = $0522
QM_MAG    = $0523
QM_NEG    = $0525
QM_REM    = $0526

QM_POS   = $0580
QM_START = $0581
QM_LEN   = $0582
QM_COUNT = $0583
QM_PTR   = $0584
QM_TENS  = $0586
QM_LEFT  = $0587
QM_RIGHT = $0588
QM_CODE  = $0589
QM_QUOT  = $058a
QM_OUT   = $058c
QM_WORDS = $0590

QM_WHAT       = 100
QM_IS         = 101
QM_HOW        = 102
QM_MUCH       = 103
QM_CALCULATE  = 104
QM_PLUS       = 105
QM_MINUS      = 106
QM_TIMES      = 107
QM_DIVIDED    = 108
QM_BY         = 109
QM_DOUBLE     = 110
QM_HALF       = 111
QM_OF         = 112
QM_END        = 255

.proc quick_math
    .a8
    .i8
    lda a:PLEN
    beq @bad_length
    cmp #31
    bcc @valid_length
@bad_length:
    lda #0
    rts
@valid_length:
    jsr qm_lex
    bcs :+
    jmp @reject
:
    ldx #0
    lda a:QM_WORDS,x
    cmp #QM_WHAT
    bne @how
    inx
    bra @require_is
@how:
    cmp #QM_HOW
    bne @calculate
    inx
    lda a:QM_WORDS,x
    cmp #QM_MUCH
    bne @reject
    inx
@require_is:
    lda a:QM_WORDS,x
    cmp #QM_IS
    bne @reject
    inx
    bra @body
@calculate:
    cmp #QM_CALCULATE
    bne @body
    inx
@body:
    lda a:QM_WORDS,x
    cmp #QM_DOUBLE
    beq @double
    cmp #QM_HALF
    beq @half
    jsr qm_number
    bcc @reject
    sta a:QM_LEFT
    lda a:QM_WORDS,x
    inx
    cmp #QM_PLUS
    bcc @reject
    cmp #QM_DIVIDED+1
    bcs @reject
    sec
    sbc #QM_PLUS-1
    sta a:QM_CODE
    cmp #4
    bne @right
    lda a:QM_WORDS,x
    cmp #QM_BY
    bne @reject
    inx
@right:
    jsr qm_number
    bcc @reject
    sta a:QM_RIGHT
    bra @end
@half:
    inx
    lda a:QM_WORDS,x
    cmp #QM_OF
    bne @reject
    lda #4
    bra @unary
@double:
    lda #3
@unary:
    sta a:QM_CODE
    inx
    jsr qm_number
    bcc @reject
    sta a:QM_LEFT
    lda #2
    sta a:QM_RIGHT
@end:
    lda a:QM_WORDS,x
    cmp #QM_END
    bne @reject
    jmp qm_execute
@reject:
    lda #0
    rts
.endproc

; Convert significant words to small numeric and keyword IDs. A 30-byte
; draft can have at most ten recognized words (each is at least two bytes).
.proc qm_lex
    .a8
    .i8
    stz a:QM_POS
    stz a:QM_COUNT
@next:
    ldx a:QM_POS
    cpx a:PLEN
    beq @done
    lda a:PROMPT,x
    bne @word
    inc a:QM_POS
    bra @next
@word:
    stx a:QM_START
    stz a:QM_LEN
@scan:
    lda a:PROMPT,x
    beq @lookup
    cmp #27
    bcs @bad
    inc a:QM_LEN
    inx
    cpx a:PLEN
    bne @scan
@lookup:
    stx a:QM_POS
    jsr qm_word
    bcc @bad
    ldx a:QM_COUNT
    sta a:QM_WORDS,x
    inc a:QM_COUNT
    bra @next
@done:
    ldx a:QM_COUNT
    lda #QM_END
    sta a:QM_WORDS,x
    sec
    rts
@bad:
    clc
    rts
.endproc

.proc qm_word
    .a8
    .i8
    rep #$10
    .i16
    ldy #0
@entry:
    sty a:QM_PTR
    lda qm_dictionary,y
    beq @missing
    cmp a:QM_LEN
    bne @advance
    sta a:QM_TENS
    rep #$20
    .a16
    lda a:QM_START
    and #255
    tax
    sep #$20
    .a8
    iny
    iny
@compare:
    lda a:PROMPT,x
    clc
    adc #64
    cmp qm_dictionary,y
    bne @advance
    inx
    iny
    dec a:QM_TENS
    bne @compare
    ldy a:QM_PTR
    lda qm_dictionary+1,y
    sep #$10
    .i8
    sec
    rts
@advance:
    .i16
    ldy a:QM_PTR
    rep #$20
    .a16
    lda qm_dictionary,y
    and #255
    clc
    adc #2
    adc a:QM_PTR
    tay
    sep #$20
    .a8
    bra @entry
@missing:
    sep #$10
    .i8
    clc
    rts
.endproc

; The dictionary has no entries for composite values above nineteen except
; multiples of ten. A tens word can consume only ONE through NINE.
.proc qm_number
    .a8
    .i8
    lda a:QM_WORDS,x
    cmp #100
    bcs @bad
    inx
    cmp #20
    bcc @done
    sta a:QM_TENS
    lda a:QM_WORDS,x
    beq @tens
    cmp #10
    bcs @tens
    inx
    clc
    adc a:QM_TENS
    bra @done
@tens:
    lda a:QM_TENS
@done:
    sec
    rts
@bad:
    clc
    rts
.endproc

; The 5A22 multiplies in 8 CPU cycles and divides in 16 CPU cycles.
; One NOP takes at least two cycles. Wait 8 or 16 NOPs respectively,
; with no other writer to the math unit in this editor.
.macro qm_divide divisor
    lda divisor
    sta a:$4206
    .repeat 16
        nop
    .endrepeat
.endmacro

.proc qm_execute
    .a8
    .i8
    lda a:QM_CODE
    sta a:QM_OP
    lda a:QM_LEFT
    sta a:QM_LHS
    lda a:QM_RIGHT
    sta a:QM_RHS
    lda a:QM_CODE
    cmp #2
    beq @minus
    cmp #3
    beq @times
    cmp #4
    beq @divide
    lda a:QM_LEFT
    clc
    adc a:QM_RIGHT
    bra @one_byte
@minus:
    lda a:QM_LEFT
    sec
    sbc a:QM_RIGHT
    bcs @one_byte
    lda #1
    sta a:QM_NEG
    lda a:QM_RIGHT
    sec
    sbc a:QM_LEFT
@one_byte:
    sta a:QM_MAG
    bra @format
@times:
    lda a:QM_LEFT
    sta a:$4202
    lda a:QM_RIGHT
    sta a:$4203
    .repeat 8
        nop
    .endrepeat
    lda a:$4216
    sta a:QM_MAG
    lda a:$4217
    sta a:QM_MAG+1
    bra @format
@divide:
    lda a:QM_RIGHT
    beq @zero
    lda a:QM_LEFT
    sta a:$4204
    stz a:$4205
    qm_divide a:QM_RIGHT
    lda a:$4214
    sta a:QM_MAG
    lda a:$4216
    sta a:QM_REM
@format:
    stz a:QM_OUT
    lda a:QM_NEG
    beq @magnitude
    ldx #0
@negative:
    lda qm_minus_tiles,x
    sta a:QM_RESULT,x
    inx
    cpx #6
    bne @negative
    stx a:QM_OUT
@magnitude:
    lda a:QM_MAG
    sta a:QM_QUOT
    lda a:QM_MAG+1
    sta a:QM_QUOT+1
    jsr qm_decimal
    lda a:QM_REM
    beq @success
    sta a:QM_QUOT
    stz a:QM_QUOT+1
    ldx a:QM_OUT
    stz a:QM_RESULT,x
    lda #18
    sta a:QM_RESULT+1,x
    stz a:QM_RESULT+2,x
    inx
    inx
    inx
    stx a:QM_OUT
    jsr qm_decimal
@success:
    lda #1
    rts
@zero:
    ldx #0
@zero_text:
    lda qm_zero_tiles,x
    sta a:QM_RESULT,x
    inx
    cpx #21
    bne @zero_text
    lda #2
    rts
.endproc

; Successive quotient/remainder pairs place at most four digits on the
; stack (maximum magnitude 99*99). Pop them in rendering order.
.proc qm_decimal
    .a8
    .i8
    ldy #0
@digit:
    lda a:QM_QUOT
    sta a:$4204
    lda a:QM_QUOT+1
    sta a:$4205
    qm_divide #10
    lda a:$4216
    clc
    adc #45
    pha
    iny
    lda a:$4214
    sta a:QM_QUOT
    lda a:$4215
    sta a:QM_QUOT+1
    ora a:QM_QUOT
    bne @digit
    ldx a:QM_OUT
@write:
    pla
    sta a:QM_RESULT,x
    inx
    dey
    bne @write
    stx a:QM_OUT
    rts
.endproc

qm_minus_tiles: .byte 13,9,14,21,19,0
qm_zero_tiles:  .byte 3,1,14,14,15,20,0,4,9,22,9,4,5,0,2,25,0,26,5,18,15

qm_dictionary:
    .byte 4, 0, "ZERO"
    .byte 3, 1, "ONE"
    .byte 3, 2, "TWO"
    .byte 5, 3, "THREE"
    .byte 4, 4, "FOUR"
    .byte 4, 5, "FIVE"
    .byte 3, 6, "SIX"
    .byte 5, 7, "SEVEN"
    .byte 5, 8, "EIGHT"
    .byte 4, 9, "NINE"
    .byte 3, 10, "TEN"
    .byte 6, 11, "ELEVEN"
    .byte 6, 12, "TWELVE"
    .byte 8, 13, "THIRTEEN"
    .byte 8, 14, "FOURTEEN"
    .byte 7, 15, "FIFTEEN"
    .byte 7, 16, "SIXTEEN"
    .byte 9, 17, "SEVENTEEN"
    .byte 8, 18, "EIGHTEEN"
    .byte 8, 19, "NINETEEN"
    .byte 6, 20, "TWENTY"
    .byte 6, 30, "THIRTY"
    .byte 5, 40, "FORTY"
    .byte 5, 50, "FIFTY"
    .byte 5, 60, "SIXTY"
    .byte 7, 70, "SEVENTY"
    .byte 6, 80, "EIGHTY"
    .byte 6, 90, "NINETY"
    .byte 4, QM_WHAT, "WHAT"
    .byte 2, QM_IS, "IS"
    .byte 3, QM_HOW, "HOW"
    .byte 4, QM_MUCH, "MUCH"
    .byte 9, QM_CALCULATE, "CALCULATE"
    .byte 4, QM_PLUS, "PLUS"
    .byte 5, QM_MINUS, "MINUS"
    .byte 5, QM_TIMES, "TIMES"
    .byte 7, QM_DIVIDED, "DIVIDED"
    .byte 2, QM_BY, "BY"
    .byte 6, QM_DOUBLE, "DOUBLE"
    .byte 4, QM_HALF, "HALF"
    .byte 2, QM_OF, "OF"
    .byte 0
