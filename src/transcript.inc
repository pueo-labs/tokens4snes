; X is the new row. If the next glyph continues a word, move just the
; trailing fragment. No delimiter in 30 cells means a hard break.
.proc reading_wrap
    .a16
    .i16
    cpx #386
    beq @done
    lda a:$64
    bne @done
    lda display_pieces+1,y
    and #255
    beq @done
    phy
    phx
    ldy #30
@scan:
    dex
    dex
    lda f:$7e27fc,x
    and #255
    beq @found
    dey
    bne @scan
    plx
    ply
    rts
@found:
    plx
    cpy #30
    beq @return
    sty a:$64
    lda #30
    sec
    sbc a:$64
    sta a:$64
    asl a
    sta a:$72
    txa
    sec
    sbc #4
    sbc a:$72
    tay
    inc a:$70
@move:
    phx
    tyx
    lda f:$7e2800,x
    pha
    lda #0
    sta f:$7e2800,x
    pla
    plx
    sta f:$7e2800,x
    iny
    iny
    inx
    inx
    dec a:$72
    dec a:$72
    bne @move
@return:
    ply
@done:
    rts
.endproc
