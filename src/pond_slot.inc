; Two sixteen-byte slots in the first 32 bytes of ordinary LoROM SRAM.
; Marker, revision, day, four newest observations, inverse day and history.
POND_SAVE=$700000
POND_STRIDE=16
POND_INVERSE=7
POND_BYTES=POND_INVERSE+5
.proc valid_slot
    .a8
    lda f:POND_SAVE,x
    cmp #$54
    bne @bad
    lda f:POND_SAVE+1,x
    cmp #1
    bne @bad
    phx
    ldy #5
@pair:
    lda f:POND_SAVE+2,x
    cpy #5
    beq :+
    cmp #6
    bcs @reject
:
    eor f:POND_SAVE+POND_INVERSE,x
    cmp #255
    bne @reject
    inx
    dey
    bne @pair
    plx
    sec
    rts
@reject:
    plx
@bad:
    clc
    rts
.endproc
