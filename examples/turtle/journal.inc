.include "pond_slot.inc"
.pushseg
.segment "SAVE_LAYOUT"
.byte "T4SR",1,5
.faraddr POND_SAVE
.word POND_STRIDE,POND_BYTES
.byte 2
.popseg
.proc read_journal
    .a16
    sep #$20
    .a8
    ldx #0
    jsr valid_slot
    bcs @first
    ldx #POND_STRIDE
    jsr valid_slot
    bcs @load
    stx a:SLOT
    bra @done
@first:
    ldx #POND_STRIDE
    jsr valid_slot
    bcc @use_first
    lda f:POND_SAVE+POND_STRIDE+2
    sec
    sbc f:POND_SAVE+2
    cmp #1
    beq @load
@use_first:
    ldx #0
@load:
    stx a:SLOT
    lda f:POND_SAVE+2,x
    sta a:DAY
    ldy #0
@lines:
    lda f:POND_SAVE+3,x
    sta a:HISTORY,y
    inx
    iny
    cpy #4
    bne @lines
@done:
    rep #$20
    .a16
    rts
.endproc
.proc write_journal
    .a16
    lda a:SLOT
    eor #POND_STRIDE
    sta a:SLOT
    tax
    sep #$20
    .a8
    inc a:DAY
    lda a:HISTORY+2
    sta a:HISTORY+3
    lda a:HISTORY+1
    sta a:HISTORY+2
    lda a:HISTORY
    sta a:HISTORY+1
    lda a:DRAFT
    sta a:HISTORY
    lda #0
    jsr store
    inx
    lda #1
    jsr store
    inx
    lda a:DAY
    jsr store
    ldy #0
@words:
    inx
    lda a:HISTORY,y
    jsr store
    iny
    cpy #4
    bne @words
    inx
    lda a:DAY
    eor #255
    jsr store
    ldy #0
@inverse:
    inx
    lda a:HISTORY,y
    eor #255
    jsr store
    iny
    cpy #4
    bne @inverse
    ldx a:SLOT
    lda #$54
    jsr store
    rep #$20
    .a16
    rts
.endproc
.proc store
    .a8
    sta f:POND_SAVE,x
.ifdef TRACE_STORES
    phy
    ldy a:TRACE_N
    sta a:$0701,y
    txa
    sta a:$0700,y
    iny
    iny
    sty a:TRACE_N
    ply
.endif
    rts
.endproc
