; Native VBlank may interrupt a matrix with any accumulator width, direct
; page or weight bank. Only read system I/O and the saved input bit here.
.proc terminal_nmi
    rep #$20
    .a16
    pha
    sep #$20
    .a8
    lda f:$004210
.ifdef NIGHT_ENTRY
    sweep_beam
.endif
    ; At the leading edge VBlank can precede the automatic joypad read.
    ; Leave without sampling if a delayed NMI already missed this VBlank.
@poll_start:
    lda f:$004212
    bmi :+
    jmp @return
:
    and #1
    beq @poll_start
@auto_read:
    lda f:$004212
    and #1
    bne @auto_read
.ifdef CLUB_LIVE
.if .defined(TURTLE_LIVE) .or .defined(NIGHT_ENTRY)
.error "club_nmi.inc falls through to @return and cannot share the handler"
.endif
.include "club_nmi.inc"
.endif
.ifdef TURTLE_LIVE
    ; Single producer for the foreground game service. Each controller
    ; sample is committed after its two bytes. No kernel register or shared
    ; Mode 7 latch is borrowed. The foreground publishes complete OAM words.
    rep #$30
    .a16
    .i16
    phx
    lda f:$7e3670
    inc a
    sta f:$7e3670
    lda f:$7e3690
    tax
    inc a
    inc a
    and #30
    cmp f:$7e3692
    beq @overflow
    pha
    lda f:$004218
    sta f:$7e3700,x
    pla
    sta f:$7e3690
    sec
    sbc f:$7e3692
    and #30
    cmp f:$7e3694
    bcc @pose
    sta f:$7e3694
    bra @pose
@overflow:
    lda #1
    sta f:$7e3696
    sep #$20
    .a8
    sta f:$7e3205
    rep #$20
    .a16
@pose:
    lda f:$7e3698
    tax
    sep #$20
    .a8
    lda #0
    sta f:$002102
    sta f:$002103
    lda f:$7e36a0,x
    sta f:$002104
    lda f:$7e36a1,x
    sta f:$002104
    lda f:$7e36a2,x
    sta f:$002104
    lda f:$7e36a3,x
    sta f:$002104
    lda #0
    sta f:$002102
    lda #1
    sta f:$002103
    lda #10
    sta f:$002104
    lda #0
    sta f:$002104
    sta f:$002102
    sta f:$002103
    plx
    bra @return
.endif
.ifdef NIGHT_ENTRY
    rep #$20
    .a16
    lda f:$004218
    eor f:$7e3312
    and f:$004218
    pha
    lda f:$004218
    sta f:$7e3312
    pla
    bit #$0f00
    beq @file
    lda f:$7e3302
    eor #1
    sta f:$7e3302
    ; Only the two cursor tiles change. Mode 1 BG3 is resident at word $0400.
    lda #$06c2
    sta f:$002116
    lda f:$7e3302
    beq @first
    lda #0
    bra @paint
@first:
    lda #$201b
@paint:
    sta f:$002118
    eor #$201b
    pha
    lda #$0702
    sta f:$002116
    pla
    sta f:$002118
    ; A direction consumes this edge, just as it does in the watch input loop.
    bra @return
@file:
    ; A filing button or B always wins a simultaneous flash.
    bit #$9080
    bne @file_or_back
    bit #$4000
    beq @file_or_back
    rep #$10
    .i16
    phx
    lda f:$7e3310
    and #$0070
    ora f:$7e33c6
    tax
    lda f:flash_steps,x
    sta f:$7e33c6
    lsr a
    clc
    adc #$20c0
    pha
    ; Lamp progress mark at row 20, column 29, after the hint's LAMP label.
    lda #$069d
    sta f:$002116
    pla
    sta f:$002118
    plx
    bra @return
@file_or_back:
    bit #$1080
    sep #$20
    .a8
    beq @back
    lda #2
    sta f:$7e3205
    bra @return
@back:
.endif
.ifndef CLUB_LIVE
    ; The club handler owns B itself and falls through to the return.
    lda f:$004219
    and #$80
    beq @released
    lda f:$7e3204
    bne @return
    lda #1
    sta f:$7e3205
    bra @return
@released:
    lda #0
    sta f:$7e3204
.endif
@return:
.if .defined(MUSEUM_LIVE) .and .defined(MUSEUM_PLANT_M7_OVERLAP)
    ; Diagnostic negative control only: plant a Mode 7 / PPU multiplier write
    ; during live inference NMI to prove static preflight and dynamic parity catch it.
    sep #$20
    .a8
    lda #$11
    sta f:$00211b
    lda #0
    sta f:$00211b
    lda #$03
    sta f:$00211c
.endif
    rep #$20
    .a16
    pla
    rti
.endproc
