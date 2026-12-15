LIVE_FINISHED=$7e3520
LIVE_PAIR=$7e3522
LIVE_END=$7e3524
LIVE_STACK=$7e3528
LIVE_IDS=$7e352a
LIVE_PROMPT=$7e3540
LIVE_GAME=$7e3580
VOCAB=$7e3640
NOUN=$7e3648
DISPLAY=$7e364a
WAIT_FIELDS=$7e3650
WAIT_LAST=$7e3652
STOP_REASON=$7e3654
TAPS=$7e3656
TAP_POSE=$7e3658
DEADLINE=$7e365a
PROMPT_SOURCE=$7e365c
.proc club_wipe
    .a16
    ; One source byte in ROM clears both work RAM banks from $7e0200 up.
    ; Preserve the game's low state and active stack. Every previous model
    ; prompt, result, card buffer and KV row disappears before the new stage.
    sep #$20
    .a8
    lda #$8f
    sta INIDISP
    stz a:$2181
    lda #2
    sta a:$2182
    stz a:$2183
    lda #8
    sta a:$4300
    lda #$80
    sta a:$4301
    ldx #zero
    stx a:$4302
    lda #$8f
    sta a:$4304
    ldx #0
    stx a:$4305
    lda #1
    sta a:$420b
    ldx #$fe00
    stx a:$4305
    sta a:$420b
    rep #$20
    .a16
    ldx #$2e
@low:
    stz a:0,x
    dex
    dex
    bpl @low
    ldx #$84
@upper:
    stz a:$7a,x
    dex
    dex
    bpl @upper
    rts
zero: .byte 0
.endproc
.proc club_request
    .a16
    jsr silence
    lda #5
    sta a:PHASE
    jsr captions
    sep #$20
    .a8
    lda #$8f
    sta INIDISP
    rep #$20
    .a16
    jsr flush
    sep #$20
    .a8
    lda #15
    sta INIDISP
    rep #$20
    .a16
    lda #1
    sta f:LIVE_FINISHED
    lda #0
    sta f:LIVE_IDS
    sta f:LIVE_IDS+2
    sta f:DISPLAY
    sta f:$7e3660
    sta f:WAIT_FIELDS
    sta f:STOP_REASON
    sta f:TAPS
    sta f:TAP_POSE
.ifdef CLUB_LONG
    sta f:LONG_COUNT
    sta f:LONG_DRAWN
.endif
    lda a:LAST_PAD
    sta f:WAIT_LAST
    lda clock_limit
    sta f:DEADLINE
    lda a:ROOM
    asl
    ora a:PREMISE
    sta f:LIVE_PAIR
    lda a:ROOM
    beq :+
    ldx #late_context
    bra @context
:
    ldx #family_context
@context:
    txa
    clc
    adc #68
    phx
    tax
    ldy #0
@legal:
    lda a:0,x
    phx
    tyx
    sta f:VOCAB,x
    plx
    inx
    inx
    iny
    iny
    cpy #8
    bne @legal
    plx
    lda a:PREMISE
    beq :+
    txa
    clc
    adc #34
    tax
:
    lda a:0,x
    sta a:$1f4e
.ifdef CLUB_LONG
    clc
    adc #4
.else
    inc a
.endif
    sta f:LIVE_END
    ldy #0
@ids:
    lda a:2,x
    phx
    tyx
    sta f:LIVE_PROMPT,x
    plx
    inx
    inx
    iny
    iny
    cpy #32
    bne @ids
.ifdef CLUB_LONG
    jsr prepare_long
.endif
    ldx #0
@save:
    lda a:LAST_PAD,x
    sta f:LIVE_GAME,x
    inx
    inx
    cpx #OBJ_ATTR+2-LAST_PAD
    bne @save
    tsc
    sta f:LIVE_STACK
    stz a:$1f46
    stz a:$1f4a
    stz a:$0004
    lda #1
    sta a:$1f48
    lda #$ffff
    sta a:$1f4c
    lda #$0080
    sta f:$7e3204
    lda #$2100
    tcd
    phk
    plb
    sep #$20
    .a8
    lda #$81
    sta NMITIMEN
    jml f:$808000
.endproc
.ifdef CLUB_LONG
.include "club_long.inc"
.else
.include "scene_live_choose.inc"
.endif
club_cancel:
    rep #$30
    .a16
    .i16
    lda #3
    bra club_restore
club_done:
    rep #$30
    .a16
    .i16
    lda #2
club_restore:
    sta f:LIVE_FINISHED
    ; The inference banks may leave any data bank. NMITIMEN is an absolute
    ; store, so restore the program bank before touching it.
    phk
    plb
    sep #$20
    .a8
    lda #1
    sta NMITIMEN
    lda f:$7e3205
    beq :+
    rep #$20
    .a16
    lda #3
    sta f:LIVE_FINISHED
    sep #$20
    .a8
:
    lda #$8f
    sta INIDISP
    rep #$30
    .a16
    .i16
    lda f:LIVE_STACK
    tcs
    lda #0
    tcd
    ldx #0
@restore:
    lda f:LIVE_GAME,x
    sta a:LAST_PAD,x
    inx
    inx
    cpx #OBJ_ATTR+2-LAST_PAD
    bne @restore
    lda #$ffff
    sta a:LAST_PAD
    lda f:STOP_REASON
    cmp #2
    bne @surface
    lda a:ROOM
    eor #1
    sta a:ROOM
    stz a:PREMISE
    stz a:CHOICE
    stz a:PHASE
    stz a:WAITING
    stz a:EARLY
    stz a:HIT
    stz a:FILED
    stz a:ACT_AT
    inc a:CUTS
    jsr club_wipe
    jsr read_list
    jmp change_view
@surface:
    lda f:LIVE_FINISHED
    cmp #2
    beq @select
    lda #0
    sta f:LIVE_IDS
    sta f:LIVE_IDS+2
    sta f:NOUN
.ifdef CLUB_LONG
    jsr clear_long_ids
.endif
    bra club_present
@select:
    lda f:LIVE_IDS+2
    cmp f:VOCAB+6
    beq :+
    lda #0
    bra @noun
:
    lda #1
@noun:
    sta f:NOUN
    lda f:LIVE_IDS
    cmp f:VOCAB+2
    beq :+
    lda #0
    bra @adjective
:
    lda #2
@adjective:
    ora f:NOUN
    pha
    lda a:ROOM
    asl
    asl
    sta a:OBJ_COLOR
    pla
    ora a:OBJ_COLOR
    asl
    tax
.ifdef CLUB_LONG
    jsr format_live_long
.else
    lda responses,x
.endif
    sta f:DISPLAY
    ; The two scored controls have identical inference and presentation
    ; timing. Their only difference is which room-local tag they deliver.
    lda comparison
    beq club_present
    dec a
    eor a:PREMISE
    sta f:NOUN
    ora a:OBJ_COLOR          ; room offset is four words in response table
    asl
    tax
    lda house_lines,x
    sta f:DISPLAY
club_present:
    lda #2
    sta a:PHASE
    sta a:CHOICE              ; no callback chosen yet
    stz a:EARLY
    lda a:ROOM
    beq :+
    lda #8
:
    clc
    adc #22
    sta a:WAITING
    jsr clap
    jmp change_view

club_reprise:
    jsr filed_tag
    beq @none
    sta f:DISPLAY
    ldx a:PAGE
    lda a:HISTORY,x
    and #255
    beq @none
    dec a
    lsr
    sta a:PREMISE
    lda a:PAGE
    asl
    asl
    tax
    lda f:TOKEN_HISTORY,x
    sta f:LIVE_IDS
    lda f:TOKEN_HISTORY+2,x
    sta f:LIVE_IDS+2
    lda #2
    sta f:LIVE_FINISHED
    stz a:FILED
    jmp club_present
@none:
    rts
club_book_keys: .byte "[] PAGES  "
club_one_keys: .asciiz "R REPRISE  B BACK"
.ifdef CLUB_LONG
club_offer: .asciiz "A HOUSE  Y LONG TAG  B FOLD"
.else
club_offer: .asciiz "A HOUSE TAG  Y MODEL  B FOLD"
.endif
club_working: .asciiz "THE EMCEE IS FINDING A TAG"
club_wait_buttons: .asciiz "A TIP HAT   B USE HOUSE TAG"
club_door: .asciiz "SELECT CHANGES THE ROOM"
responses: .addr bsnail,bmoth,lsnail,lmoth,tbag,tclock,obag,oclock
bsnail: .asciiz "BIG SNAIL   EXPRESS BY SALAD"
bmoth: .asciiz "BIG MOTH   AISLE OR LAMP"
lsnail: .asciiz "LITTLE SNAIL   STAMP FOR ONE"
lmoth: .asciiz "LITTLE MOTH   LAMP FOR ONE"
tbag: .asciiz "THE BAG BOOKED A WINDOW SEAT"
tclock: .asciiz "THE CLOCK TOOK A MINUTE OFF"
obag: .asciiz "ONE BAG   NO ROOM FOR ME"
oclock: .asciiz "ONE CLOCK   HOURS TO SPARE"
house_lines: .addr f0,f1,f0,f1,l0,l1
f0: .asciiz "SNAIL EXPRESS COSTS A LEAF"
f1: .asciiz "THE MOTH SAVED YOU A LAMP"
l0: .asciiz "THE BAG MADE ME CARRY TIPS"
l1: .asciiz "THE CLOCK CLOCKED OUT EARLY"
.byte "CLUB-FAMILY-WORDS",0
family_context: .res 76
.byte "CLUB-LATE-WORDS",0
late_context: .res 76
.byte "CLUB-COMPARISON",0
comparison: .word 0
clock_limit: .word 8192
