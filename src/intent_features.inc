; Intent text fixture. Raw ASCII is 1..256 bytes. Normalized text includes
; two boundary bytes and one spare byte for safe 16-bit reads and writes.
; Each request records a 257-byte feature bitmap beginning at $7e:4000.

BIT_OUT = $0040
NEND    = $0042
DIGITS  = $0044
DIG_VAL = $0046
CHAR    = $0048
HASH    = $004a
HASH_TMP = $004c
ID      = $004e
MASK    = $0050
FIRST   = $0052
LAST    = $0054
PREV    = $0056
PREV_END = $0058
TRI     = $005a

BITMAP  = $0200
NORM    = $0e00
RECEIPT = $7e4000

.assert RESULTS+128*18 <= NORM, error, "intent WRAM overlap"
.assert BITMAP+257 <= RESULTS, error, "intent bitmap overlap"
.assert RECEIPT+128*257 <= $7f0000, error, "intent receipt bank overflow"
.assert INTENT_RANGED = 0 .or INTENT_RANGED = 1, error, "invalid intent digit mode"

.proc text_byte
    .a16
    .i16
    ldy z:CURSOR
    lda a:requests,y
    and #$00ff
    inc z:CURSOR
    rts
.endproc

; X is the next normalized byte. DIGITS tracks whether the first digit was zero.
.proc emit_digits
    .a16
    .i16
    lda z:DIGITS
    beq done
    stz z:DIGITS
.if ::INTENT_RANGED
    cmp #2
    beq zero
    lda z:DIG_VAL
    cmp #11
    bcc one
    cmp #100
    bcc two
    beq three
    cmp #601
    bcc four
    lda #'5'
    bra store
four:
    lda #'4'
    bra store
three:
    lda #'3'
    bra store
two:
    lda #'2'
    bra store
one:
    lda #'1'
    bra store
zero:
.endif
    lda #'0'
store:
    sta a:NORM,x
    inx
done:
    rts
.endproc

.proc normalize
    .a16
    .i16
    lda #1
    sta a:NORM
    ldx #1
    stz z:DIGITS
next:
    jsr text_byte
    cmp #32
    bcs :+
    jmp invalid
:
    cmp #127
    bcc :+
    jmp invalid
:
    cmp #'0'
    bcc other
    cmp #':'
    bcs other
.if ::INTENT_RANGED
    sec
    sbc #'0'
    sta z:CHAR
    lda z:DIGITS
    bne extend
    stz z:DIG_VAL
    lda z:CHAR
    beq leading_zero
    lda #1
    sta z:DIGITS
    bra accumulate
leading_zero:
    lda #2
    sta z:DIGITS
    bra consumed
extend:
    cmp #2
    beq consumed
accumulate:
    lda z:DIG_VAL
    cmp #601
    bcs consumed
    asl a
    sta z:HASH_TMP
    asl a
    asl a
    clc
    adc z:HASH_TMP
    clc
    adc z:CHAR
    cmp #601
    bcc store_digit_value
    lda #601
store_digit_value:
    sta z:DIG_VAL
.else
    lda #1
    sta z:DIGITS
.endif
    bra consumed
other:
    cmp #'A'
    bcc lowered
    cmp #'Z'+1
    bcs lowered
    ora #32
lowered:
    sta z:CHAR
    jsr emit_digits
    lda z:CHAR
    sta a:NORM,x
    inx
consumed:
    dec z:LEFT
    beq :+
    jmp next
:
    jsr emit_digits
    stx z:NEND
    lda #2
    sta a:NORM,x
    clc
    rts
invalid:
    sec
    rts
.endproc

; A holds one zero-extended input byte. X and Y remain unchanged.
.proc hash_byte
    .a16
    .i16
    eor z:HASH
    sta z:HASH_TMP
    xba
    and #$ff00
    clc
    adc z:HASH_TMP
    .repeat 5
        asl a
        adc #0
    .endrepeat
    sta z:HASH
    rts
.endproc

; Hash normalized bytes from X to exclusive offset Y.
.proc hash_span
    .a16
    .i16
next:
    lda a:NORM,x
    and #$00ff
    jsr hash_byte
    inx
    stx z:HASH_TMP
    cpy z:HASH_TMP
    bne next
    rts
.endproc

.proc mark_hash
    .a16
    .i16
    lda z:HASH
    .repeat 11
        lsr a
    .endrepeat
    eor z:HASH
    and #2047
    ; Fall through to mark_id.
.endproc

.proc mark_id
    .a16
    .i16
    sta z:ID
    and #7
    asl a
    tax
    lda a:bit_masks,x
    sta z:MASK
    lda z:ID
    lsr a
    lsr a
    lsr a
    tax
    lda a:BITMAP,x
    bit z:MASK
    bne done
    ora z:MASK
    sep #$20
    .a8
    sta a:BITMAP,x
    rep #$20
    .a16
    ldx z:ID
    jsr score_feature
done:
    rts
.endproc

.proc is_alnum
    .a16
    .i16
    cmp #'0'
    bcc no
    cmp #':'
    bcc yes
    cmp #'a'
    bcc no
    cmp #'z'+1
    bcc yes
no:
    clc
    rts
yes:
    sec
    rts
.endproc

.proc word_features
    .a16
    .i16
    ldx #1
    stz z:PREV
next:
    cpx z:NEND
    beq done
    lda a:NORM,x
    and #$00ff
    cmp #' '
    bne word
    inx
    bra next
word:
    stx z:FIRST
    inx
    jsr is_alnum
    bcc end_word
extend:
    cpx z:NEND
    beq end_word
    lda a:NORM,x
    and #$00ff
    jsr is_alnum
    bcc end_word
    inx
    bra extend
end_word:
    stx z:LAST
    lda #$811d
    sta z:HASH
    ldx z:FIRST
    ldy z:LAST
    jsr hash_span
    jsr mark_hash
    ldx z:PREV
    beq remember
    lda #$811e
    sta z:HASH
    ldy z:PREV_END
    jsr hash_span
    lda #0
    jsr hash_byte
    ldx z:FIRST
    ldy z:LAST
    jsr hash_span
    jsr mark_hash
remember:
    lda z:FIRST
    sta z:PREV
    ldx z:LAST
    stx z:PREV_END
    bra next
done:
    rts
.endproc

.proc trigram_features
    .a16
    .i16
    stz z:TRI
next:
    lda #$811f
    sta z:HASH
    ldx z:TRI
    .repeat 3, lane
        lda a:NORM+lane,x
        and #$00ff
        jsr hash_byte
    .endrepeat
    jsr mark_hash
    inc z:TRI
    lda z:TRI
    inc a
    cmp z:NEND
    bcc next
    rts
.endproc

.proc text_features
    .a16
    .i16
    jsr normalize
    bcs invalid
    ldx #0
clear:
    stz a:BITMAP,x
    inx
    inx
    cpx #258
    bne clear
    jsr word_features
    jsr trigram_features
    lda #2048
    jsr mark_id
    ldx z:BIT_OUT
    ldy #0
    sep #$20
    .a8
copy:
    lda a:BITMAP,y
    sta f:RECEIPT,x
    iny
    inx
    cpy #257
    bne copy
    rep #$20
    .a16
    stx z:BIT_OUT
    clc
invalid:
    rts
.endproc

bit_masks:
    .word 1, 2, 4, 8, 16, 32, 64, 128
