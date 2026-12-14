; One reply, two pages. Follow the Postcard Harbor invalidate-first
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

SONG_TAG=$d5
SONG_VERSION=$0102
SONG_BYTES=16
SONG_FIRST=JAM
.macro validate_song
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
.endmacro
.include "song_journal.inc"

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
    publish_song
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
    ldx a:READ_ONLY
    bne @done
    lda a:LAST_PAD
    cmp #$2000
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
