; Stage 0 awaits the signal call; stage 1 awaits the dial lock. WRAM stores
; the stage, both filed actions, and the count of completed model proposals.
; Proposal IDs are 0 abstain, 1 SEE, 2 SAY, 3 HOLD, 4 PLAY and 5 WANT.

.proc station_order
    .a16
    .i16
    lda a:$1f70
    cmp #2
    bne @none
    lda f:SHIFT_STAGE
    beq @signal
    cmp #1
    bne @none
    lda a:$1f72
    cmp #$5141
    bne @none
    lda #3
    rts
@signal:
    lda a:$1f72
    cmp #$5341
    bne @none
    lda #2
    rts
@none:
    lda #0
    rts
.endproc

.proc station_prepare
    rep #$30
    .a16
    .i16
    lda #0
    sta f:$7e38b0
    sta f:SHIFT_ROW_BYTES
    sta f:SHIFT_MESSAGE
    jsr station_order
    sta f:SHIFT_PROPOSAL
    beq @direct
.ifdef STATION_GUIDE
    bra @direct
.else
    clc
    rts
.endif
@direct:
    sec
    rts
.endproc

.proc station_editor_hint
    rep #$30
    .a16
    .i16
    lda f:SHIFT_STAGE
    asl a
    tax
    lda a:jobs,x
    tay
    ldx #13*64+2
@letters:
    lda a:0,y
    and #255
    beq @done
    cmp #32
    bne :+
    lda #64
:
    sec
    sbc #64
    sta a:MAP,x
    iny
    inx
    inx
    bra @letters
@done:
    sep #$30
    .a8
    .i8
    rts
jobs: .word first,second,end_job
first: .asciiz "TYPE AS  FOR THE CALL SIGN"
second: .asciiz "TYPE AQ  FOR THE DIAL"
end_job: .asciiz "SHIFT COMPLETE"
.endproc

.proc station_panel
    rep #$30
    .a16
    .i16
    phk
    plb
    lda #0
    tcd
    sep #$20
    .a8
    lda #1
    sta NMITIMEN
    lda f:$7e3205
    beq :+
    jml f:$008003
:
    rep #$20
    .a16
    lda f:SHIFT_PROPOSAL
    sta f:SHIFT_CURSOR
    lda f:SHIFT_STAGE
    sta f:SHIFT_REVISION
    lda #$ffff
    sta a:$0540
@paint:
    rep #$20
    .a16
    ldx #0
    lda #0
@clear:
    sta f:$7e2800,x
    inx
    inx
    cpx #2048
    bne @clear
    ldy #title
    ldx #2*64+2
    jsr action_line
    lda f:SHIFT_STAGE
    asl a
    tax
    lda a:scores,x
    tay
    ldx #4*64+2
    jsr action_line
    lda f:SHIFT_STAGE
    asl a
    tax
    lda a:station_editor_hint::jobs,x
    tay
    ldx #3*64+2
    jsr action_line
    ldy #method
    ldx #6*64+2
    jsr action_line
    ; A filing or a draft that is not the open order has nothing to choose.
    ; Name the reason in place of a stale proposal and selection.
    lda f:SHIFT_MESSAGE
    cmp #2
    beq @no_choice
    jsr station_order
    bne @choice
    ldy #not_order
    lda f:SHIFT_STAGE
    cmp #2
    bcc :+
    ldy #all_filed
:
    ldx #18*64+2
    jsr action_line
@no_choice:
    jmp @edit
@choice:
    ldy #proposed
    ldx #8*64+2
    jsr action_line
    lda f:SHIFT_PROPOSAL
    asl a
    tax
    lda a:names,x
    tay
    ldx #9*64+2
    jsr action_line
    ldy #chosen
    ldx #11*64+2
    jsr action_line
    lda f:SHIFT_CURSOR
    asl a
    tax
    lda a:names,x
    tay
    ldx #12*64+2
    jsr action_line
    ldy #controls
    ldx #15*64+2
    jsr action_line
@edit:
    ldy #edit
    ldx #16*64+2
    jsr action_line
    lda f:SHIFT_MESSAGE
    asl a
    tax
    lda a:messages,x
    tay
    ldx #18*64+2
    jsr action_line
    jsr show_action::upload
    rep #$20
    .a16
    lda #1
    sta f:$7e38b0
    lda f:SHIFT_MESSAGE
    cmp #2
    bne :+
    lda #2
    sta f:$7e38b0
:
    lda f:SHIFT_STAGE
    cmp #2
    bne @poll
    lda f:SHIFT_PROPOSAL
    bne @poll
    lda #1
    sta a:$0010
@poll:
    sep #$20
    .a8
@active:
    lda a:$4212
    bmi @active
@blank:
    lda a:$4212
    bpl @blank
@start:
    lda a:$4212
    bpl @active
    and #1
    beq @start
@read:
    lda a:$4212
    and #1
    bne @read
    rep #$20
    .a16
    lda a:$0540
    eor #$ffff
    and a:$4218
    tax
    lda a:$4218
    sta a:$0540
    txa
    bit #$8000
    beq :+
    jml f:$008003
:
    tax
    lda f:SHIFT_STAGE
    cmp f:SHIFT_REVISION
    bne @poll
    jsr station_order
    beq @poll
    txa
    bit #$0100
    bne @right
    bit #$0200
    bne @left
    bit #$0080
    beq @poll
    jsr station_order
    cmp f:SHIFT_CURSOR
    bne @wrong
    lda f:SHIFT_STAGE
    asl a
    tax
    lda f:SHIFT_CURSOR
    sta f:SHIFT_FILINGS,x
    lda f:SHIFT_STAGE
    inc a
    sta f:SHIFT_STAGE
    lda #2
    sta f:SHIFT_MESSAGE
    jmp @paint
@wrong:
    lda #1
    sta f:SHIFT_MESSAGE
    jmp @paint
@right:
    lda f:SHIFT_CURSOR
    inc a
    cmp #6
    bcc :+
    lda #0
:
    cmp #2
    bne @select
    tax
    lda f:SHIFT_STAGE
    tay
    txa
    cpy #0
    beq @select
    inc a
    bra @select
@left:
    lda f:SHIFT_CURSOR
    bne :+
    lda #6
:
    dec a
    cmp #2
    bne @select
    tax
    lda f:SHIFT_STAGE
    tay
    txa
    cpy #0
    beq @select
    dec a
@select:
    sta f:SHIFT_CURSOR
    lda #0
    sta f:SHIFT_MESSAGE
    jmp @paint
title: .asciiz "STATION SHIFT"
proposed: .asciiz "PROPOSAL"
chosen: .asciiz "SELECTED"
controls: .asciiz "LEFT RIGHT CHOOSE   A FILE"
edit: .asciiz "B RETURN TO DRAFT"
.ifdef STATION_GUIDE
method: .asciiz "AUTHORED GUIDE"
.elseif .defined(STATION_SPARSE)
method: .asciiz "INDEXED MODEL"
.else
method: .asciiz "FULL HEAD MODEL"
.endif
scores: .word zero,one,two
zero: .asciiz "SCORE ZERO OF TWO"
one: .asciiz "SCORE ONE OF TWO"
two: .asciiz "SCORE TWO OF TWO"
names: .word wait,see,say,hold,play,want
wait: .asciiz "WAIT"
see: .asciiz "SEE"
say: .asciiz "SAY"
hold: .asciiz "HOLD"
play: .asciiz "PLAY"
want: .asciiz "WANT"
messages: .word empty,wrong,filed
empty: .asciiz ""
wrong: .asciiz "CHECK THE ORDER"
filed: .asciiz "FILED"
not_order: .asciiz "NOT THE OPEN ORDER"
all_filed: .asciiz "ALL ORDERS FILED"
.endproc
