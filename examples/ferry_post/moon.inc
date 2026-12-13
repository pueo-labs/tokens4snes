; Moon Post. Each delivery has a distinct signature and complement.
; No shared counter to tear, and no write to the voyage or dance records.
PARCEL = $7e376c
KNOCK = $7e376e
POST = SAVE+70
.proc moon
    .a16
    .i16
@bags:
    lda #23
    jsr show
@pick:
    jsr press
    cmp #$8000
    bne :+
    rts
:
    jsr choice
    bcs @pick
    sta f:PARCEL
    tax
    lda f:POST,x
    cmp a:seals,x
    bne @read
    jmp @open
@read:
    lda f:PARCEL
    lsr
    clc
    adc #24
    jsr show
@deliver:
    jsr press
    cmp #$8000
    beq @bags
    jsr choice
    bcs @deliver
    tax
    lda a:address,x
    cmp f:PARCEL
    beq @knock
    txa
    lsr
    clc
    adc #27
    jsr show
    lda #3
    jsr note
@wrong:
    jsr press
    cmp #$8000
    bne @wrong
    bra @read
@knock:
    lda #0
    sta f:KNOCK
    lda #30
    jsr show
@key:
    jsr press
    cmp #$8000
    beq @read
    cmp #$4000
    beq @listen
    cmp #$0080
    beq @high
    cmp #$0040
    bne @key
    lda #2
    bra @try
@high:
    lda #1
@try:
    pha
    jsr note
    jsr tone
    sta f:EXPECTED
    pla
    cmp f:EXPECTED
    bne @miss
    lda f:KNOCK
    inc
    sta f:KNOCK
    cmp #3
    bne :+
    jmp @stamp
:
    clc
    adc #22*32+1
    sta VMADD
    lda #DOT_TILE
    sta VMDATAL
    bra @key
@miss:
    lda #3
    jsr note
    lda #31
    jsr show
@retry:
    jsr press
    cmp #$8000
    beq @knock
    cmp #$4000
    bne @retry
@listen:
    lda #0
    sta f:KNOCK
@next:
    jsr tone
    jsr note
    jsr tone
    clc
    adc #35
    jsr show
    ldy #23
@hold:
    jsr sample_pad
    bit #$8000
    bne @cancel
    dey
    bne @hold
    lda #0
    jsr note
    lda #38
    jsr show
    ldy #6
@gap:
    jsr sample_pad
    bit #$8000
    bne @cancel
    dey
    bne @gap
    lda f:KNOCK
    inc
    sta f:KNOCK
    cmp #3
    bne @next
    jmp @knock
@cancel:
    lda #0
    jsr note
    jmp @read
@stamp:
    lda f:PARCEL
    tax
    lda a:seals,x
    sta f:POST,x
@open:
    lda f:PARCEL
    lsr
    pha
    clc
    adc #4
    jsr note
    pla
    clc
    adc #32
    jsr show
@back:
    jsr press
    cmp #$8000
    bne @back
    ldx #4
@check:
    lda f:POST,x
    cmp a:seals,x
    beq :+
    jmp @more
:
    dex
    dex
    bpl @check
@dance:
    lda #7
    jsr note
    lda #35
    jsr show
    ; A held B from the signature page must not skip the encore.
    lda #0
    sta f:KNOCK
@end:
    jsr sample_pad
    pha
    lda a:$2142
    and #1
    clc
    adc #TILE_BYTES/32-50
    ldx #10*32+6
    ldy #6
@step:
    stx VMADD
    sta VMDATAL
    eor #$4000
    .repeat 4
        inx
    .endrepeat
    dey
    bne @step
    pla
    bne @button
    lda #1
    sta f:KNOCK
    bra @end
@button:
    pha
    lda f:KNOCK
    bne :+
    pla
    bra @end
:
    pla
    cmp #$4000
    beq @dance
    cmp #$8000
    bne @end
    lda #0
    jsr note
@more:
    jmp @bags
choice:
    ldx #0
    cmp #$0080
    beq @ok
    inx
    inx
    cmp #$0040
    beq @ok
    inx
    inx
    cmp #$4000
    beq @ok
    sec
    rts
@ok:
    txa
    clc
    rts
tone:
    lda f:PARCEL
    asl
    clc
    adc f:KNOCK
    tax
    lda a:tones,x
    and #255
    rts
; The cat has the drum, the seal the whistle, the gull the hat.
address: .word 4,0,2
seals: .word $ac53,$b847,$bc43
tones: .byte 2,2,1,0, 1,2,1,0, 1,1,2,0
.endproc

.proc moon_art
    .a16
    cmp #23
    bne picture
    ldx #4
@stamp:
    lda f:POST,x
    cmp a:moon::seals,x
    bne :+
    lda a:slots,x
    sta VMADD
    lda a:letters,x
    sta VMDATAL
:
    dex
    dex
    bpl @stamp
    rts
slots: .word 18*32+26,20*32+26,22*32+26
letters: .word 'S'-64,'G'-64,'C'-64
picture:
    cmp #32
    bcc @done
    cmp #35
    beq @all
    bcs @done
    sec
    sbc #32
    asl
    tax
    ldy #5*32+5
    jmp portrait
@all:
    ldx #4
@next:
    ldy a:places,x
    phx
    jsr portrait
    plx
    dex
    dex
    bpl @next
@done:
    rts
places: .word 5*32+5,5*32+13,5*32+21
portrait:
    ; Three 32 by 32 stamps at the end of the tile bank, row major.
    txa
    asl
    asl
    asl
    clc
    adc #TILE_BYTES/32-48
    ldx #4
@row:
    sty VMADD
    .repeat 4
        sta VMDATAL
        inc
    .endrepeat
    pha
    tya
    clc
    adc #32
    tay
    pla
    dex
    bne @row
    rts
.endproc
