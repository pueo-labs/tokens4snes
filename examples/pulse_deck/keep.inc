; One reply, two pages. Follow the Picture Letters invalidate-first
; journal order and generation rule. No write occurs on boot or recall.
BATTERY=$700000
PAGE=$52
GENERATION=$54
STORED=$56
ARMED=$58
COMMIT=$5a
TRANSFER=$5c
CRC=$5e
NONEMPTY=$60
CONFIRM=$62
PROMPT=$64
WORK=$1600
PLAYED=$1620
KEPT=$1640
.assert NOTES+144*4 <= WORK, error, "jam trace overlaps battery work area"

.proc checksum
    .a8
    rep #$20
    .a16
    lda #$ffff
    sta a:CRC
    ldx #0
@byte:
    lda a:WORK,x
    and #255
    xba
    eor a:CRC
    ldy #8
@bit:
    asl
    bcc :+
    eor #$1021
:
    dey
    bne @bit
    sta a:CRC
    inx
    cpx #23
    bne @byte
    sep #$20
    .a8
    rts
.endproc

.proc load_page
    .a8
    ldx a:PAGE
    lda f:BATTERY,x
    cmp #$d5
    bne @bad
    ldy #0
@copy:
    lda f:BATTERY+1,x
    sta a:WORK,y
    inx
    iny
    cpy #25
    bne @copy
    lda a:WORK
    cmp #1
    bne @bad
    rep #$20
    .a16
    lda a:WORK+3
    cmp #$0102                ; item 2, generator 1
    bne @invalid
    lda a:WORK+5
    cmp #$1000                ; authored, 16 steps
    beq :+
@invalid:
    sep #$20
    .a8
    bra @bad
:
    sep #$20
    .a8
    jsr checksum
    rep #$20
    .a16
    lda a:WORK+23
    cmp a:CRC
    sep #$20
    .a8
    bne @bad
    stz a:NONEMPTY
    ldx #15
@key:
    lda a:WORK+7,x
    cmp #4
    bcs @bad
    ora a:NONEMPTY
    sta a:NONEMPTY
    dex
    bpl @key
    lda a:NONEMPTY
    beq @bad
    sec
    rts
@bad:
    clc
    rts
.endproc

.proc accept_page
    .a8
    ldx a:WORK+1
    stx a:GENERATION
    ldx #15
@copy:
    lda a:WORK+7,x
    sta a:KEPT,x
    dex
    bpl @copy
    lda #1
    sta a:STORED
    rts
.endproc

.proc restore
    .a16
    ldx #NONEMPTY
@clear:
    stz a:0,x
    dex
    dex
    cpx #JAM
    bcs @clear
    sep #$20
    .a8
    jsr load_page
    bcc :+
    jsr accept_page
:
    ldx #1024
    stx a:PAGE
    jsr load_page
    bcc @first
    lda a:STORED
    beq @second
    ldx a:GENERATION
    inx
    cpx a:WORK+1
    bne @first
@second:
    jsr accept_page
    bra @done
@first:
    ldx #0
    stx a:PAGE
@done:
    rep #$20
    .a16
    rts
.endproc

; Capture the actual sounding reply in call coordinates. A valid bar
; includes all rests. A blank bar never replaces the previous take.
.proc listen
    .a8
    lda a:STEP
    rep #$20
    .a16
    and #15
    tax
    sep #$20
    .a8
    lda a:JAM
    lsr
    lsr
    eor #$ff
    inc
    and #3
    sta a:PLAYED,x
    cpx #15
    bne @done
    lda a:ARMED
    beq @done
    lda #1
    sta a:COMMIT
@done:
    rts
.endproc

; Run after rendering. The sound CPU keeps time throughout the store.
.proc keep
    .a8
    stz a:COMMIT
    ldx #15
    lda #0
@test:
    ora a:PLAYED,x
    dex
    bpl @test
    cmp #0
    bne :+
    rts
:
    stz a:ARMED
    lda #1
    sta a:WORK
    ldx a:GENERATION
    inx
    stx a:WORK+1
    ldx #$0102
    stx a:WORK+3
    ldx #$1000
    stx a:WORK+5
    ldx #15
@copy:
    lda a:PLAYED,x
    sta a:WORK+7,x
    dex
    bpl @copy
    jsr checksum
    ldx a:CRC
    stx a:WORK+23
    lda a:STORED
    beq @write
    lda a:PAGE+1
    eor #4
    sta a:PAGE+1
@write:
    ldx a:PAGE
    lda #0
    sta f:BATTERY,x
    ldy #0
@store:
    lda a:WORK,y
    sta f:BATTERY+1,x
    inx
    iny
    cpy #25
    bne @store
    ldx a:PAGE
    lda #$d5
    sta f:BATTERY,x
    jmp accept_page
.endproc

.proc keep_pad
    .a16
    ; A pending question never arms the journal. Consume the cancel edge
    ; here so it cannot also clear a loop or undo the accompaniment.
    lda a:CONFIRM
    beq @normal
    dec a:CONFIRM
    lda a:PAD
    bit #$8000
    beq @normal
    stz a:CONFIRM
    and #$5fff
    sta a:PAD
    rts
@normal:
    lda a:PAD
    bit #$8000
    beq @recall
    stz a:ARMED
    stz a:COMMIT
    stz a:TRANSFER
    rts
@recall:
    bit #$0020
    beq @select
    ldx a:STORED
    beq @done
    ldx #16
    stx a:TRANSFER
    stz a:CONFIRM
    stz a:ARMED
    stz a:COMMIT
    rts
@select:
    bit #$2000
    beq @done
    ldx a:TRANSFER
    bne @done
    lda a:LAST_PAD
    bit #$8000
    bne @done
    lda a:ARMED
    bne @toggle
    lda a:STORED
    beq @toggle
    lda a:CONFIRM
    bne @toggle
    lda #180
    sta a:CONFIRM
    rts
@toggle:
    stz a:CONFIRM
    lda a:ARMED
    eor #1
    sta a:ARMED
    bne @done
    stz a:COMMIT
@done:
    rts
.endproc

; Use idle frames to stage a reply in a third SPC buffer, one step
; per epoch. A live gesture takes priority. Finish with slot zero.
.proc send_saved
    .a8
    dec a:TRANSFER
    ldx a:TRANSFER
    txa
    asl
    asl
    ora a:KEPT,x
    ora #$80
    sta a:$2143
    rts
.endproc
