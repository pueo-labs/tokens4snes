; Additional T4S Chat editor code. Only $0c:b000..ffbf is installed.
; Entry A8, I8 (except portrait, I16), D=0. Preserve caller DBR.
.p816
.smart
.include "hw.inc"
PLEN = $0024
PROMPT = $0440
MAP = $0800
STARTER = $0548
RESULT = $0500
VALUE = $0523
KIND = $0527
ACTOR = $0610
REPLY = $0611
PIER = $0612
POSE = $0613
OP = $0614
SWITCH = $0616
SPAN = $0618
FROM = $061a
LIMIT = $061c
; Private, explicitly shared, then one dialogue and one numeric slot per actor.
NOTE = $7e33f0
SHARED = $7e33f1
THREAD = $7e33f1       ; +1 Rune, +2 Mara
ANSWER = $7e33f3       ; +1 Rune, +2 Mara. Zero = absent, else value + 1.
TEXT = $0ab000
RULES = $0ad000
; Three disjoint 80-byte records in chat-only WRAM. Slot zero is the
; free writer. Slots one and two also hold a verified reply for redisplay.
SLOT = $7e3a00

.segment "CODE"
    jmp change
    jmp send
    jmp refresh
    jmp portrait
    jmp starter
    jmp prepare
    jmp general

.proc offset
    .a8
    .i8
    lda a:ACTOR
    beq zero
    cmp #1
    beq one
    ldx #160
    rts
one:
    ldx #80
    rts
zero:
    ldx #0
    rts
.endproc

.proc change
    .a8
    .i8
    jsr offset
    lda a:PLEN
    sta f:SLOT,x
    lda a:$0020
    sta f:SLOT+1,x
    lda a:$0022
    sta f:SLOT+2,x
    lda a:STARTER
    sta f:SLOT+3,x
    ldy #0
save:
    lda a:PROMPT,y
    sta f:SLOT+4,x
    iny
    inx
    cpy #30
    bne save
    lda a:ACTOR
    inc a
    cmp #3
    bcc :+
    lda #0
:
    sta a:ACTOR
    jsr offset
    lda f:SLOT,x
    sta a:PLEN
    lda f:SLOT+1,x
    sta a:$0020
    lda f:SLOT+2,x
    sta a:$0022
    lda f:SLOT+3,x
    sta a:STARTER
    ldy #0
load:
    lda f:SLOT+4,x
    sta a:PROMPT,y
    iny
    inx
    cpy #30
    bne load
    inc a:SWITCH
    rtl
.endproc

; The two actors share the editor's sprite layout and three poses.
; Replace the sheet and palette only on a contact change in forced blank.
.proc portrait
    .a8
    .i16
    lda a:ACTOR
    cmp #2
    bne done
    lda #$80
    sta CGADD
    ldx #$4000
    stx VMADD
    lda #$0a
    sta a:$4304
    stz a:$4300
    lda #.lobyte(CGDATA)
    sta a:$4301
    ldx #$e000
    stx a:$4302
    ldx #32
    stx a:$4305
    lda #1
    sta a:$420b
    ldx #$1801
    stx a:$4300
    ldx #$e020
    stx a:$4302
    ldx #768
    stx a:$4305
    sta a:$420b
done:
    rtl
.endproc

; A8 row -> X16 offset. A record has two lines of 30 cells and four pad bytes.
.proc record
    .a8
    .i16
    pha
    lda a:ACTOR
    cmp #2
    pla
    bcc :+
    ora #64
:
    rep #$20
    .a16
    and #127
    .repeat 6
        asl a
    .endrepeat
    tax
    sep #$20
    .a8
    rts
.endproc

.proc pick
    .a8
    .i16
    lda a:STARTER
    beq first
    cmp #3
    beq second
    lda #37
    bra load
first:
    lda #35
    bra load
second:
    lda #36
load:
    jmp record
.endproc

.proc starter
    .a8
    .i8
    rep #$10
    .i16
    jsr pick
    ldy #0
copy:
    lda f:TEXT,x
    sta a:PROMPT,y
    inx
    iny
    cpy #30
    bne copy
trim:
    dey
    lda a:PROMPT,y
    beq trim
    iny
    tya
    sta a:PLEN
    sep #$10
    .i8
    rtl
.endproc

; X indexes 32-byte rules. Exact commands precede whole-word rejection
; guards. Only exact matches can produce a positive operation.
.proc command
    .a8
    .i8
    rep #$30
    .a16
    .i16
    lda a:PLEN
    and #255
    sta a:LIMIT
    ldx #0
next:
    stz a:FROM
    lda f:RULES+1,x
    and #255
    sta a:SPAN
    sep #$20
    .a8
    lda f:RULES,x
    beq done
    cmp #14
    beq word
    cmp #15
    beq word
    lda a:SPAN
    cmp a:LIMIT
    beq word
    bra skip
word:
    phx
    ldy a:FROM
    clc
    tya
    adc a:SPAN
    cmp a:LIMIT
    beq match
    bcs fail
match:
    lda a:PROMPT,y
    cmp f:RULES+2,x
    bne fail
    iny
    inx
    dec a:SPAN
    bne match
    cpy a:LIMIT
    beq found
    lda a:PROMPT,y
    beq found
fail:
    plx
    lda f:RULES,x
    cmp #14
    beq advance
    cmp #15
    bne skip
advance:
    ldy a:FROM
scan:
    cpy a:LIMIT
    beq skip
    lda a:PROMPT,y
    iny
    cmp #0
    bne scan
    sty a:FROM
    lda f:RULES+1,x
    sta a:SPAN
    bra word
skip:
    rep #$20
    .a16
    txa
    clc
    adc #32
    tax
    jmp next
found:
    .a8
    plx
    lda f:RULES,x
done:
    sep #$10
    .i8
    rts
.endproc

; A successful follow-up starts a second real calculator invocation. Do
; not round a fractional result, truncate a high byte or reuse stale data.
.proc prepare
    .a8
    .i8
    jsr command
    sta a:OP
    cmp #16
    bcc plain
    ldx a:ACTOR
    lda f:ANSWER,x
    beq plain
    dec a
    sta a:$0587            ; QM_LEFT
    lda #2
    sta a:$0588            ; QM_RIGHT
    lda a:OP
    sec
    sbc #13                ; 16 -> times, 17 -> divide
    sta a:$0589            ; QM_CODE
    lda #1
    rtl
plain:
    lda #0
    rtl
.endproc

.proc send
    .a8
    .i8
    phb
    phk
    plb
    stz a:PIER
    ldx a:ACTOR
    lda a:KIND
    cmp #3
    beq card
    bcs other
    pha
    lda #0
    sta f:ANSWER,x
    pla
    cmp #1
    bne calc
    ; High byte, sign and remainder must all be zero.
    lda a:VALUE+1
    ora a:VALUE+2
    ora a:VALUE+3
    bne calc
    lda a:VALUE
    cmp #100
    bcs calc
    inc a
    sta f:ANSWER,x
calc:
    lda #32
    jmp publish
card:
    lda #33
    jmp publish
other:
    lda a:OP
    bne action
    jsr cast_score
    cmp #17
    beq follow
    cmp #18
    beq follow
    jmp publish
follow:
    ldx a:ACTOR
    pha
    lda f:THREAD,x
    cmp #10
    beq story
    cmp #9
    beq joke
    pla
    jmp publish
story:
    pla
    lda #20
    jmp publish
joke:
    pla
    lda #21
    jmp publish
action:
    cmp #15
    bcc note
    pha
    lda #0
    sta f:ANSWER,x
    pla
    cmp #16
    bcc incomplete
    lda #53
    jmp publish
incomplete:
    lda #34
    jmp publish
note:
    cmp #14
    beq ambiguous
    cmp #10
    beq recall
    cmp #13
    beq signoff
    cmp #12
    beq confirm
    cpx #1
    bne wrong
confirm:
    pha
    lda a:$0540
    and #$30
    cmp #$10
    beq authorized
    pla
    lda #54
    jmp publish
authorized:
    pla
    cmp #12
    beq erase
    cmp #11
    beq share
    sta a:PIER
    lda f:NOTE
    beq fresh
    lda #24
    bra save
fresh:
    lda #23
save:
    pha
    lda a:PIER
    sta f:NOTE
    pla
    bra publish
ambiguous:
    lda #31
    bra publish
recall:
    lda f:NOTE-1,x
    beq absent
    sta a:PIER
    lda #25
    bra publish
share:
    lda f:NOTE
    beq absent
    sta f:SHARED
    sta a:PIER
    lda #27
    bra publish
erase:
    lda #0
    sta f:NOTE-1,x
    lda #29
    bra publish
signoff:
    cpx #2
    bne wrong
    lda f:SHARED
    beq absent
    sta a:PIER
    lda #28
    bra publish
wrong:
    lda #30
    bra publish
absent:
    lda #26
publish:
    ldx a:ACTOR
    sta f:THREAD,x
    sta a:REPLY
    jsr offset
    lda a:REPLY
    inc a
    sta f:SLOT+34,x
    lda a:PIER
    sta f:SLOT+35,x
    ldy #0
remember:
    lda a:RESULT,y
    sta f:SLOT+36,x
    iny
    inx
    cpy #30
    bne remember
    lda #2
    sta a:POSE
    plb
    jmp display
.endproc

.proc general
    .a8
    .i8
    rep #$10
    .i16
    lda #38
    jsr controls
    sep #$10
    .i8
    rtl
.endproc

.proc refresh
    .a8
    .i8
    lda a:ACTOR
    bne contact
    jmp general
contact:
    stz a:PIER
    lda #22
    sta a:REPLY
    jsr offset
    lda f:SLOT+34,x
    beq ready
    dec a
    sta a:REPLY
    lda f:SLOT+35,x
    sta a:PIER
    ldy #0
restore:
    lda f:SLOT+36,x
    sta a:RESULT,y
    iny
    inx
    cpy #30
    bne restore
ready:
    stz a:POSE
    lda a:PLEN
    beq :+
    inc a:POSE
:
    jmp display
.endproc

.proc controls
    .a8
    .i16
    jsr record
    ldy #0
copy:
    lda f:TEXT,x
    sta a:MAP+19*64+2,y
    inx
    iny
    iny
    cpy #60
    bne copy
    lda #55
    jsr record
    ldy #0
clear_hint:
    lda f:TEXT,x
    sta a:MAP+17*64+2,y
    inx
    iny
    iny
    cpy #60
    bne clear_hint
    rts
.endproc

.proc display
    .a8
    .i8
    rep #$10
    .i16
    lda #39
    jsr controls
    jsr pick
    ldy #0
label:
    lda f:TEXT,x
    sta a:MAP+13*64+22,y
    inx
    iny
    iny
    cpy #28
    bne label
    lda a:REPLY
    cmp #54
    beq note
    cmp #32
    bcc written
    cmp #33
    beq reference
    lda #42
    bra header
reference:
    lda #43
    bra header
written:
    cmp #23
    bcc talk
note:
    lda #41
    bra header
talk:
    lda #40
header:
    jsr record
    ldy #0
title:
    lda f:TEXT,x
    sta a:MAP+21*64+2,y
    lda #4
    sta a:MAP+21*64+3,y
    inx
    iny
    iny
    cpy #60
    bne title
    lda a:POSE
    cmp #2
    beq current
    lda a:REPLY
    cmp #22
    beq current
    ; Earlier reply stays readable alongside an independent unsent draft.
    lda #12
    sta a:MAP+21*64+54
    lda #1
    sta a:MAP+21*64+56
    lda #19
    sta a:MAP+21*64+58
    lda #20
    sta a:MAP+21*64+60
current:
    lda a:REPLY
    jsr record
    ldy #0
body:
    lda f:TEXT,x
    sta a:MAP+23*64+2,y
    lda f:TEXT+30,x
    sta a:MAP+25*64+2,y
    inx
    iny
    iny
    cpy #60
    bne body
    lda a:PIER
    beq tool
    clc
    adc #43
    jsr record
    ldy #0
number:
    lda f:TEXT,x
    sta a:MAP+25*64+2,y
    inx
    iny
    iny
    cpy #10
    bne number
tool:
    lda a:REPLY
    cmp #32
    beq output
    cmp #33
    bne done
output:
    ldx #0
    ldy #0
value:
    lda a:RESULT,x
    sta a:MAP+23*64+2,y
    inx
    iny
    iny
    cpy #60
    bne value
done:
    sep #$10
    .i8
    rtl
.endproc

.include "chat_cast_score.inc"
.byte "CHAT-CAST-1",0
.proc rti_stub
    rti
.endproc
.segment "HEADER"
title:
    .byte "T4S CHAT CAST"
    .res 21 - (* - title), $20
    .byte $20, $00, $05, $00, $01, $00, $00
    .word $0000, $0000
.segment "VECTORS"
    .repeat 16
        .word rti_stub
    .endrepeat
