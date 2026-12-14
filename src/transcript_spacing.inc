; Keep the canonical 30 x 16 transcript compact. Before a short page
; goes to VRAM, insert leading between lines from the bottom up. Undo
; the layout after DMA. The ninth line uses the full window instead.
.proc reading_space
    .a16
    .i16
    lda f:$7e3200
    cmp #898
    bcc @spread
    ; The first compact frame must erase every old interline space.
    lda f:$7e323a
    bne @done
    lda #1
    sta f:$7e323a
    bra @all
@spread:
    ldx #510
    ldy #1022
@move:
    lda f:$7e2980,x
    pha
    lda #0
    sta f:$7e2980,x
    pla
    phx
    tyx
    sta f:$7e2980,x
    plx
    tya
    and #63
    bne :+
    tya
    sec
    sbc #64
    tay
:
    dey
    dey
    dex
    dex
    bpl @move
@all:
    lda a:$1f42
    beq @done
    lda #384
    sta a:$6c
    lda #1024
    sta a:$6e
@done:
    rts
.endproc
.proc reading_compact
    .a16
    .i16
    lda f:$7e323a
    bne @done
    ldx #0
    ldy #64
@move:
    phx
    tyx
    lda f:$7e2980,x
    pha
    lda #0
    sta f:$7e2980,x
    pla
    plx
    sta f:$7e2980,x
    iny
    iny
    inx
    inx
    txa
    and #63
    bne :+
    tya
    clc
    adc #64
    tay
:
    cpx #512
    bcc @move
@done:
    rts
.endproc
