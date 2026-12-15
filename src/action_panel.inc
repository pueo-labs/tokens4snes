; Compact native proposal inspector. An explicit A edge accepts once.
; B returns to the retained draft. The five observations are authored.
.proc action_line
    .a16
    .i16
@char:
    lda a:0,y
    and #255
    beq @done
    cmp #32
    bne :+
    lda #64
:
    sec
    sbc #64
    sta f:$7e2800,x
    iny
    inx
    inx
    bra @char
@done:
    rts
.endproc

.proc show_action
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
    ldx #0
    lda #0
@clear:
    sta f:$7e2800,x
    inx
    inx
    cpx #2048
    bne @clear
    ldy #desk
    ldx #2*64+2
    jsr action_line
    ldx #0
@prompt:
    txa
    lsr a
    cmp a:$1f70
    bcs @route
    tay
    lda a:$1f72,y
    and #255
    sec
    sbc #64
    sta f:$7e2902,x
    inx
    inx
    bra @prompt
@route:
    lda f:$7e38b4
    beq @method_line
    dec a
    asl a
    tax
    lda a:replies,x
    pha
    ldy #reply
    ldx #5*64+2
    jsr action_line
    ply
    jsr action_line
@method_line:
    lda f:$7e3822
    beq @first
    ldy #phrase
    bra @method
@first:
    ldy #single
@method:
    ldx #7*64+2
    jsr action_line
    lda f:$7e381c
    cmp #5
    bcs @back
    asl a
    tax
    lda a:names,x
    tay
    ldx #10*64+2
    jsr action_line
    ldy #confirm
    ldx #15*64+2
    jsr action_line
    jsr upload
    rep #$20
    .a16
    lda f:$7e38b4
    beq :+
    lda #3
    bra @publish
:
    lda #1
@publish:
    sta f:$7e38b0
    lda #$ffff
    sta a:$0540
    bra @poll
@back:
    jml f:$008003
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
@finish:
    lda a:$4212
    and #1
    bne @finish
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
    bne @back
    bit #$0040
    beq @accept
    jmp @follow
@accept:
    bit #$0080
    beq @poll
    lda f:$7e38b0
    cmp #1
    beq :+
    cmp #3
    bne @poll
:
    lda f:$7e381c
    cmp #5
    bcs @back
    inc a
    sta f:$7e38b2
    dec a
    asl a
    tax
    lda a:replies,x
    pha
    ldy #reply
    ldx #13*64+2
    jsr action_line
    ply
    jsr action_line
    ldy #again
    ldx #15*64+2
    jsr action_line
    lda f:$7e38b4
    bne @show_accept
    lda f:$7e38b2
    cmp #5
    beq @show_accept
    ldy #follow
    ldx #17*64+2
    jsr action_line
@show_accept:
    jsr upload
    rep #$20
    .a16
    lda #2
    sta f:$7e38b0
    jmp @poll
@follow:
    lda f:$7e38b0
    cmp #2
    bne @stay
    lda f:$7e38b4
    bne @stay
    lda f:$7e38b2
    beq @stay
    cmp #5
    bcs @stay
    sta f:$7e38b4
    ; Each allowlisted observation has a length word and up to six token IDs.
    dec a
    asl a
    tax
    lda a:observations,x
    tay
    lda a:0,y
    beq @stay
    cmp #7
    bcs @stay
    sta a:$70
    lda a:$1f4e
    cmp #6
    bcs @stay
    sta f:$7e38b6
    asl a
    tax
@append:
    iny
    iny
    lda a:0,y
    sta f:$7e3900,x
    inx
    inx
    dec a:$70
    bne @append
    txa
    lsr a
    sta a:$1f4e
    lda #0
    sta f:$7e38b0
    sta f:$7e38b2
    sta f:PROGRESS_COUNT
    ; The follow-up runs the model again. Say so before the long wait and
    ; retire the X hint, which does nothing until the next proposal.
    ldx #2*29
@retire:
    sta f:$7e2800+15*64+2,x
    sta f:$7e2800+17*64+2,x
    dex
    dex
    bpl @retire
    ldy #scoring
    ldx #15*64+2
    jsr action_line
    jsr upload
    rep #$30
    .a16
    .i16
    jml f:$008006
@stay:
    jmp @poll
upload:
    sep #$20
    .a8
@wait:
    lda a:$4212
    bmi @wait
@vblank:
    lda a:$4212
    bpl @vblank
    lda #$80
    sta VMAIN
    rep #$20
    .a16
    stz VMADD
    lda #$2800
    sta a:$4302
    lda #2048
    sta a:$4305
    sep #$20
    .a8
    lda #$7e
    sta a:$4304
    lda #1
    sta a:$4300
    lda #$18
    sta a:$4301
    lda #1
    sta a:$420b
@visible:
    lda a:$4212
    bmi @visible
@field:
    lda a:$4212
    bpl @field
    rts
desk: .asciiz "STATION ACTION DESK"
single: .asciiz "CLEAR CHOICE"
phrase: .asciiz "CLOSE CALL"
confirm: .asciiz "A  ACCEPT   B  EDIT"
again: .asciiz "ACCEPTED    B  EDIT"
follow: .asciiz "X  FOLLOW UP"
reply: .asciiz "REPLY  "
scoring: .asciiz "SCORING     B  EDIT"
observations: .word obs,obs+14,obs+28,obs+42,obs+56
.byte "STATION-OBSERVATIONS",0
obs: .res 70
names: .word see,say,hold,play,want
see: .asciiz "SEE"
say: .asciiz "SAY"
hold: .asciiz "HOLD"
play: .asciiz "PLAY"
want: .asciiz "WANT"
replies: .word on,yes,set,safe,done
on: .asciiz "ON"
yes: .asciiz "YES"
set: .asciiz "SET"
safe: .asciiz "SAFE"
done: .asciiz "DONE"
.endproc
