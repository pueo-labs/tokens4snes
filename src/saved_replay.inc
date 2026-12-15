; The diagnostic and both ferry routes share one checkpoint after position 3.
; SRAM: commit word, identity (32), four input IDs and pending ID (10),
; next sampler state (2), CRC16 (2). The base record uses 48 bytes.
; Ferry Post adds a route card and delivery receipt in bytes 48 through 55.
SAVE = $700000
SAVE_IDENTITY = $0e8000
SAVE_ROUTE = $7e3700
LONG_INPUTS = $7e3800
LONG_STATES = $7e3840
SAVE_INPUTS = $7e3702
SAVE_STATES = $7e3710
SAVE_CRC = $7e3720

.proc saved_crc
    .a16
    .i16
    lda a:SEQ_CRC
    sta f:SAVE_CRC
    lda #$ffff
    sta a:SEQ_CRC
    ldx #2
@byte:
    lda f:SAVE,x
    jsr sequence_crc_byte
    inx
    cpx #46
    bne @byte
    lda a:SEQ_CRC
    pha
    lda f:SAVE_CRC
    sta a:SEQ_CRC
    pla
    rts
.endproc

.if ::FIRST_LAYER = 0
.proc saved_boot
    .a16
    .i16
    lda #$ace1
    sta f:PULSE_STATE
    lda #0
    sta f:SAVE_ROUTE
    sta f:$7e3722
    lda f:SAVE
    cmp #$c156
    bne @fresh
    jsr saved_crc
    cmp f:SAVE+46
    bne @fresh
    ldx #0
@identity:
    lda f:SAVE+2,x
    cmp f:SAVE_IDENTITY,x
    bne @fresh
    inx
    inx
    cpx #32
    bne @identity
    ldx #0
    ldy a:seq_prompt_len
@prompt:
    lda f:SAVE+34,x
    cmp a:seq_prompt_ids,x
    bne @fresh
    inx
    inx
    dey
    bne @prompt
    ldx #0
@id:
    lda f:SAVE+34,x
    cmp #512
    bcs @fresh
    inx
    inx
    cpx #10
    bne @id
    lda f:SAVE+44
    beq @fresh
.ifdef FERRY_CARD
    lda f:SAVE+48
    cmp #$0102
    bne @fresh
    eor #$ffff
    cmp f:SAVE+50
    bne @fresh
    jsl f:$8f8003
.else
    ; Valid battery waits for Start to restore or B to discard the request.
    jsr saved_boot_prompt
    bcs @cancel
.endif
    lda #1
    sta f:SAVE_ROUTE
    lda f:SAVE+44
    sta f:PULSE_STATE
    rts
.ifndef FERRY_CARD
@cancel:
    lda #2
    sta f:SAVE_ROUTE
.endif
@fresh:
.ifdef FERRY_CARD
    jsl f:$8f8000
.endif
    rts
.endproc

.ifndef FERRY_CARD
.proc saved_boot_prompt
    .a16
    .i16
    sep #$20
    .a8
    lda #1
    sta a:$4200
    rep #$20
    .a16
    ; Let one auto-read finish, then wait for release, so a button held
    ; through power-on does not answer the prompt.
@auto:
    lda a:$4212
    and #$0001
    beq @auto
@read:
    lda a:$4212
    and #$0001
    bne @read
@held:
    lda a:$4218
    bne @held
@pad:
    lda a:$4218
    bit #$8000
    bne @cancel
    bit #$1000
    beq @pad
    clc
    rts
@cancel:
    sec
    rts
.endproc
.endif

.proc saved_input
    .a16
    .i16
    lda a:SEQ_POS
    asl a
    tax
    cmp #10
    bcs @record
    lda f:SAVE_ROUTE
    cmp #1
    bne @record
    lda f:SAVE+34,x
    sta a:SEQ_TOKEN
@record:
    lda a:SEQ_TOKEN
.ifdef FERRY_LONG
    sta f:LONG_INPUTS,x
.else
    sta f:SAVE_INPUTS,x
.endif
    rts
.endproc
.endif

.if ::FIRST_LAYER = 4
.proc saved_sample
    .a16
    .i16
    lda a:SEQ_POS
    inc a
    cmp a:SEQ_PREFIX_LEN
    bcc @record
    lda f:SAVE_ROUTE
    cmp #1
    bne @draw
    lda a:SEQ_POS
    cmp #4
    bcs @draw
    ; At an already sampled position use the recorded next input.
    asl a
    tax
    lda f:SAVE+36,x
    sta a:$1c00
    bra @record
@draw:
    jsr radio_sample
.ifdef FERRY_LONG
    lda a:SEQ_POS
    cmp #4
    bne @record
    sep #$20
    .a8
    lda #1
    sta f:$004200
    lda f:$7e3759
    beq :+
    jml f:$008003
:
    rep #$20
    .a16
    jsl f:$8f800f
.endif
@record:
    lda a:SEQ_POS
    asl a
    tax
    lda f:PULSE_STATE
.ifdef FERRY_LONG
    sta f:LONG_STATES,x
.else
    sta f:SAVE_STATES,x
.endif
    rts
.endproc

.proc saved_checkpoint
    .a16
    .i16
    lda a:SEQ_POS
.ifdef FERRY_CARD
    cmp #SEQ_COUNT
    bne :+
    jsl f:$8f800c
:
.endif
    cmp #4
    bne @done
    lda f:SAVE_ROUTE
    bne @done
    lda #0
    sta f:SAVE
.ifdef FERRY_CARD
    ; A corrected, player-filed order is the only resumable game state.
    sta f:SAVE+52
    jsl f:$8f8006
    lda f:$7e3744
    ora #$0100
    sta f:SAVE+48
    eor #$ffff
    sta f:SAVE+50
.endif
    ldx #0
@identity:
    lda f:SAVE_IDENTITY,x
    sta f:SAVE+2,x
    inx
    inx
    cpx #32
    bne @identity
    ldx #0
@ids:
.ifdef FERRY_LONG
    lda f:LONG_INPUTS,x
.else
    lda f:SAVE_INPUTS,x
.endif
    sta f:SAVE+34,x
    inx
    inx
    cpx #8
    bne @ids
    lda a:SEQ_TOKEN
    sta f:SAVE+42
    lda f:PULSE_STATE
    sta f:SAVE+44
    jsr saved_crc
    sta f:SAVE+46
    lda #$c156
    sta f:SAVE
    lda #$ca
    sta f:$7e3722
.ifdef FERRY_CARD
    jsl f:$8f8009
.endif
@done:
    rts
.endproc
.endif
