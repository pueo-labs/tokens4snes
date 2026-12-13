; The Last Waltz. No calls back to the receiver. The three two-byte
; souvenirs at $70:0040 are independent of the sealed mail receipt.
LEAD = $7e376a
EXPECTED = $7e3768
HEARD = $7e3760
BEAT = $7e3762
ROUND = $7e3764
EPOCH = $7e3766
STAMPS = SAVE+64
APU_IMAGE_BYTES = 1424
.include "station_audio.inc"

.proc note
    .a16
    sep #$20
    .a8
    sta a:$2141
    lda f:EPOCH
    inc a
    sta f:EPOCH
    sta a:$2140
    rep #$20
    .a16
    rts
.endproc

.proc souvenir
    .a16
    .i16
    ; An initial appears only for an intact pair.
    ldx #4
@seal:
    lda f:STAMPS,x
    cmp a:signatures,x
    bne @next
    lda a:positions,x
    sta VMADD
    lda a:initials,x
    sta VMDATAL
@next:
    dex
    dex
    bpl @seal
    rts
signatures: .word $b14e,$bd42,$a857
positions: .word 26*32+11,26*32+15,26*32+19
initials: .word 'N'-64,'B'-64,'W'-64
.endproc

.proc waltz
    .a16
    .i16
    sep #$20
    .a8
    jsr install_station_audio
    sta f:EPOCH
    rep #$20
    .a16
@start:
    lda #0
    sta f:HEARD
@home:
    lda #11
    jsr show
@talk:
    jsr press
    cmp #$2000
    bne :+
    jsr moon
    jmp @home
:
    cmp #$0080
    beq @nell
    cmp #$0040
    beq @bo
    bra @talk
@nell:
    lda #1
    bra @visit
@bo:
    lda #2
@visit:
    pha
    lda f:HEARD
    bne :+
    pla
    sta f:LEAD
    pha
:
    pla
    sta f:BEAT
    jsr note
    lda f:HEARD
    ora f:BEAT
    sta f:HEARD
    lda f:BEAT
    clc
    adc #11
    jsr show
@seat:
    jsr press
    cmp #$1000
    beq @solo
    cmp #$8000
    bne @seat
    lda f:HEARD
    cmp #3
    bne @home
    lda f:LEAD
    cmp #2
    beq :+
    lda #14
    bra @idea
:
    lda #22
@idea:
    jsr show
@offer:
    jsr press
    cmp #$4000
    beq @play
    cmp #$8000
    bne @offer
    jmp @home
@solo:
    lda f:BEAT
    dec a
    jmp @ending
@play:
    lda #0
    sta f:ROUND
@listen:
    lda #0
    sta f:BEAT
@next:
    jsr pitch
    jsr note
    jsr pitch
    clc
    adc #14
    jsr show
    ; Leave the cue on screen for a third of a second. Allow B even
    ; during the call and wait for release before taking an answer.
    ldy #20
@wait:
    jsr sample_pad
    bit #$8000
    beq :+
    jmp @leave
:
    dey
    bne @wait
    ; Clear only the cue row during VBlank between repeated notes.
    lda #0
    jsr note
    lda #14*32+2
    sta VMADD
    ldx #24
    lda #0
@rub:
    sta VMDATAL
    dex
    bne @rub
    ldy #5
@gap:
    jsr sample_pad
    dey
    bne @gap
    jsr advance
    bne @next
    lda #0
    sta f:BEAT
    lda #17
    jsr show
@reply:
    jsr press
    cmp #$8000
    beq @leave
    cmp #$0080
    beq @bell
    cmp #$0040
    bne @reply
    lda #2
    bra @check
@bell:
    lda #1
@check:
    pha
    jsr note
    jsr pitch
    sta f:EXPECTED
    pla
    cmp f:EXPECTED
    bne @miss
    jsr advance
    beq @matched
    lda #17
    jsr show
    bra @reply
@miss:
    lda #3
    jsr note
    lda #18
    jsr show
@again:
    jsr press
    cmp #$8000
    beq @leave
    cmp #$4000
    bne @again
    jmp @listen
@leave:
    lda #0
    jsr note
    jmp @home
@matched:
    lda f:ROUND
    bne @both
    lda #3
    sta f:ROUND
    ldy #18
@pause:
    jsr sample_pad
    bit #$8000
    bne @leave
    dey
    bne @pause
    jmp @listen
@both:
    lda #2
@ending:
    pha
    asl
    tax
    lda a:souvenir::signatures,x
    sta f:STAMPS,x
    pla
    pha
    clc
    adc #4
    jsr note
    pla
    clc
    adc #19
    jsr show
@replay:
    jsr press
    cmp #$1000
    bne @replay
    lda #0
    jsr note
    jmp @start
.endproc

.proc pitch
    .a16
    lda f:ROUND
    clc
    adc f:BEAT
    tax
    lda f:LEAD
    cmp #2
    bne :+
    lda a:answer,x
    bra @tone
:
    lda a:pattern,x
@tone:
    and #$ff
    rts
pattern: .byte 1,2,1, 2,1,2,2,1,0
answer: .byte 2,1,2, 1,1,2,1,2,0
.endproc
.proc advance
    .a16
    lda f:BEAT
    inc a
    sta f:BEAT
    ldx #0
    lda f:ROUND
    beq :+
    inx
:
    lda f:BEAT
    cpx #0
    bne :+
    cmp #3
    rts
:
    cmp #5
    rts
.endproc

.proc progress
    .a16
    lda #22*32+2
    sta VMADD
    lda f:BEAT
    tax
    beq @done
    lda #DOT_TILE
@dot:
    sta VMDATAL
    dex
    bne @dot
@done:
    rts
.endproc
