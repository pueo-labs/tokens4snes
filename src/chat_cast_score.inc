; Sparse int8 intent scorer. DBR is bank $0c and D is zero.
; Bank $0b holds 1,024 feature-major rows of 20 signed coefficients.
; The scores are signed words at $0640, with the fallback row always zero.
CAST_SCORES = $0640
CAST_LEN    = $0668
CAST_POS    = $066a
CAST_FIRST  = $066c
CAST_MID    = $066e
CAST_LAST   = $0670
CAST_HASH   = $0672
CAST_ID     = $0674
CAST_TEMP   = $0676
CAST_BEST   = $0678
CAST_SECOND = $067a
CAST_CHOICE = $067c
CAST_BITS   = $0700
CAST_WEIGHT = $0bb000

; A16 holds a feature ID. Deduplicate using a 1,024-bit union bitmap.
; Scores fit in signed 16 bits: at most 31 features times 127.
.proc cast_hit
    .a16
    .i16
    sta a:CAST_ID
    and #7
    asl a
    tax
    lda masks,x
    sta a:CAST_TEMP
    lda a:CAST_ID
    lsr a
    lsr a
    lsr a
    tax
    lda a:CAST_BITS,x
    bit a:CAST_TEMP
    bne done
    ora a:CAST_TEMP
    sep #$20
    .a8
    sta a:CAST_BITS,x
    rep #$20
    .a16
    ; Skip coefficient zero: it is the fixed fallback.
    lda a:CAST_ID
    asl a
    asl a
    sta a:CAST_TEMP
    asl a
    asl a
    clc
    adc a:CAST_TEMP
    inc a
    tax
    ldy #2
class:
    sep #$20
    .a8
    lda f:CAST_WEIGHT,x
    rep #$20
    .a16
    and #$00ff
    eor #$0080
    sec
    sbc #$0080
    clc
    adc a:CAST_SCORES,y
    sta a:CAST_SCORES,y
    inx
    iny
    iny
    cpy #40
    bne class
done:
    rts
masks:
    .word 1,2,4,8,16,32,64,128
.endproc

; A8 and I8 on entry and exit. A is the accepted class or zero.
.proc cast_score
    rep #$30
    .a16
    .i16
    ldx #0
clear_scores:
    stz a:CAST_SCORES,x
    inx
    inx
    cpx #40
    bne clear_scores
    ldx #0
clear_bits:
    stz a:CAST_BITS,x
    inx
    inx
    cpx #128
    bne clear_bits
    lda a:PLEN
    and #$00ff
    beq invalid_length
    cmp #31
    bcc valid_length
invalid_length:
    jmp abstain
valid_length:
    sta a:CAST_LEN
    ldx #0
validate:
    lda a:PROMPT,x
    and #$00ff
    cmp #27
    bcc valid_tile
    jmp abstain
valid_tile:
    inx
    cpx a:CAST_LEN
    bne validate

    stz a:CAST_POS
seek_word:
    ldx a:CAST_POS
    cpx a:CAST_LEN
    bne next_tile
    jmp rank
next_tile:
    lda a:PROMPT,x
    and #$00ff
    bne start_word
    inc a:CAST_POS
    bra seek_word
start_word:
    stz a:CAST_FIRST
    stz a:CAST_HASH
letter:
    sta a:CAST_MID
    ldx a:CAST_POS
    inx
    cpx a:CAST_LEN
    beq suffix
    lda a:PROMPT,x
    and #$00ff
    bra save_last
suffix:
    lda #0
save_last:
    sta a:CAST_LAST
    lda a:CAST_HASH
    .repeat 5
        asl a
    .endrepeat
    clc
    adc a:CAST_HASH
    clc
    adc a:CAST_MID
    and #1023
    sta a:CAST_HASH

    lda a:CAST_FIRST
    .repeat 6
        asl a
    .endrepeat
    sta a:CAST_TEMP
    lda a:CAST_MID
    .repeat 4
        asl a
    .endrepeat
    clc
    adc a:CAST_MID
    clc
    adc a:CAST_TEMP
    clc
    adc a:CAST_LAST
    clc
    adc #317
    and #1023
    jsr cast_hit
    inc a:CAST_POS
    lda a:CAST_MID
    sta a:CAST_FIRST
    lda a:CAST_LAST
    bne letter
    lda a:CAST_HASH
    jsr cast_hit
    jmp seek_word

rank:
    ; Include the zero fallback in the ranking. Ties then have margin 0.
    stz a:CAST_BEST
    stz a:CAST_SECOND
    stz a:CAST_CHOICE
    ldx #2
scan:
    lda a:CAST_SCORES,x
    bmi next
    cmp a:CAST_BEST
    bcc runner
    beq runner
    pha
    lda a:CAST_BEST
    sta a:CAST_SECOND
    pla
    sta a:CAST_BEST
    txa
    lsr a
    sta a:CAST_CHOICE
    bra next
runner:
    cmp a:CAST_SECOND
    bcc next
    sta a:CAST_SECOND
next:
    inx
    inx
    cpx #40
    bne scan
    lda a:CAST_BEST
    cmp #256
    bcc abstain
    sec
    sbc a:CAST_SECOND
    cmp #96
    bcc abstain
    lda a:CAST_CHOICE
    bra finish
abstain:
    lda #0
finish:
    sep #$30
    .a8
    .i8
    rts
.endproc
