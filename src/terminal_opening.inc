; An opening is part of the actual model input. The keyboard draft stays
; untouched so cancel and retry never prefix the same topic twice.
.proc compose_opening
    .a8
    .i16
    ldx #0
    ldy #0
    lda f:OPENING_MODE
    beq @copy
    cmp #1
    beq @prefix
    ldy #night-prefix
@prefix:
    lda prefix,y
    beq @topic
    sta a:INPUT_TEXT,x
    iny
    inx
    bra @prefix
@topic:
    ldy #0
@copy:
    cpy a:$1f70
    beq @suffix
    lda f:OPENING_MODE
    beq @raw
    lda a:$1f72,y
    ora #32
    bra @put
@raw:
    lda a:$1f72,y
@put:
    sta a:INPUT_TEXT,x
    inx
    iny
    bra @copy
@suffix:
    lda f:OPENING_MODE
    cmp #1
    bne @done
    ldy #0
@said:
    lda suffix,y
    sta a:INPUT_TEXT,x
    inx
    iny
    cpy #end-suffix
    bne @said
@done:
    stx a:INPUT_TEXT-2
    lda #0
    sta f:$7e3280,x
@remember:
    cpx #0
    beq :+
    dex
    lda a:INPUT_TEXT,x
    sta f:$7e3280,x
    bra @remember
:
    rts
prefix: .byte "The ",0
night: .byte "One night, a little ",0
suffix: .byte " said, ",34
end:
.assert suffix-night-1+DRAFT_CAP <= INPUT_LIMIT, error, "night opening too long"
.assert night-prefix-1+end-suffix+DRAFT_CAP <= INPUT_LIMIT, error, "speech opening too long"
.endproc
.if TERMINAL_CAPACITY >= 32
.proc draw_opening
    .a8
    .i8
    lda #22
    sta a:ROW
    lda #1
    sta a:COL
    lda f:OPENING_MODE
    .repeat 5
        asl a
    .endrepeat
    tay
    ldx #29
@letter:
    lda labels,y
    and #31
    phy
    phx
    jsr put_tile
    plx
    ply
    iny
    dex
    bne @letter
    rts
labels:
    .byte "L AND R    FREE TEXT"
    .res 32-(*-labels),32
    .byte "L AND R    DIALOGUE"
    .res 64-(*-labels),32
    .byte "L AND R    NIGHT TALE"
    .res 96-(*-labels),32
.endproc
.endif
