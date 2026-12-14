; Two 1 KiB pages in 2 KiB SRAM. The caller supplies the format constants,
; WRAM buffers and payload validator. Invalidate first and publish last.
.assert SONG_BYTES > 0 .and SONG_BYTES < 256, error, "bad song length"
.assert WORK+9+SONG_BYTES <= PLAYED, error, "journal overlaps live performance"
.assert PLAYED+SONG_BYTES <= KEPT, error, "live performance overlaps kept take"
OWNER_TAG=SONG_TAG
OWNER_LOADED=STORED
READ_ONLY=$66
.include "creative_battery.inc"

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
    cpx #7+SONG_BYTES
    bne @byte
    sep #$20
    .a8
    rts
.endproc

.proc load_page
    .a8
    ldx a:PAGE
    lda f:BATTERY,x
    cmp #SONG_TAG
    bne @bad
    ldy #0
@copy:
    lda f:BATTERY+1,x
    sta a:WORK,y
    inx
    iny
    cpy #9+SONG_BYTES
    bne @copy
    lda a:WORK
    cmp #1
    bne @bad
    rep #$20
    .a16
    lda a:WORK+3
    cmp #SONG_VERSION
    bne @invalid
    lda a:WORK+5
    cmp #SONG_BYTES*256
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
    lda a:WORK+7+SONG_BYTES
    cmp a:CRC
    sep #$20
    .a8
    bne @bad
    validate_song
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
    ldx #SONG_BYTES-1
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
    cpx #SONG_FIRST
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
    jsr foreign_battery
    lda #0
    rol
    sta a:READ_ONLY
    rts
.endproc

.macro publish_song
    lda #1
    sta a:WORK
    ldx a:GENERATION
    inx
    stx a:WORK+1
    ldx #SONG_VERSION
    stx a:WORK+3
    ldx #SONG_BYTES*256
    stx a:WORK+5
    ldx #SONG_BYTES-1
@copy:
    lda a:PLAYED,x
    sta a:WORK+7,x
    dex
    bpl @copy
    jsr checksum
    ldx a:CRC
    stx a:WORK+7+SONG_BYTES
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
    cpy #9+SONG_BYTES
    bne @store
    ldx a:PAGE
    lda #SONG_TAG
    sta f:BATTERY,x
    jmp accept_page
.endmacro
