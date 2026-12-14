; Fresh presses only. The audio processor consumes the most recent tap
; on the next sixteenth and keeps the other three controller ports intact.
.proc send_tap
    .a8
    lda a:PAD+1
    bit #$80
    beq :+
    lda #8
    bra @send
:
    and #$4c
    cmp #$04
    beq @low
    cmp #$40
    beq @middle
    cmp #$08
    beq @high
    lda #0
    bra @hold
@low:
    lda #1
    bra @hold
@middle:
    lda #2
    bra @hold
@high:
    lda #3
@hold:
    pha
    lda a:PAD
    and #$10
    beq :+
    pla
    ora #4
    bra @send
:
    pla
@send:
    sta a:$2143
    rts
.endproc

; Only touch the two cells that actually sounded. The player can see
; the previous bar ahead of the cursor and the new one behind it.
.proc jam_lamps
    .a16
    lda a:STEP
    and #15
    clc
    adc #17*32+10
    sta VMADD
    lda a:JAM
    and #3
    tax
    lda a:lamps,x
    and #$ff
    sta VMDATAL
    lda a:STEP
    and #15
    clc
    adc #18*32+10
    sta VMADD
    lda a:JAM
    lsr
    lsr
    and #3
    tax
    lda a:lamps,x
    and #$ff
    sta VMDATAL
    ldx #18*32+27
    stx VMADD
    lda a:JAM
    and #16
    beq :+
    lda #2
:
    inc
    sta VMDATAL
keep_light:
    ldx #9*32+27
    stx VMADD
    lda a:ARMED
    ora a:TRANSFER
    bne @pending
    lda a:STORED
    asl
    inc
    bra @put
@pending:
    lda #2
@put:
    sta VMDATAL
    ; Swap the instruction strip only when the question opens or closes.
    ; Row 28 is below the visible screen. Row 25 holds the usual controls.
    lda a:READ_ONLY
    beq @question
    lda #2
    bra @strip_id
@question:
    lda a:CONFIRM
    beq @strip_id
    lda #1
@strip_id:
    cmp a:PROMPT
    beq @done
    sta a:PROMPT
    ldx #25*64
    cmp #0
    beq :+
    ldx #28*64
    cmp #1
    beq :+
    ldx #29*64
:
    ldy #25*32
    sty VMADD
    ldy #32
@strip:
    lda a:backdrop,x
    sta VMDATAL
    inx
    inx
    dey
    bne @strip
@done:
    rts
lamps: .byte 1,9,10,11,0
.endproc
