.p816
.smart
.include "hw.inc"
.include "ppu_init.inc"
.segment "CODE"
LAST_PAD=$30
MAP=$0800
EPOCH=$32
WANT=$34
ACTIVE=$36
PIN=$38
STEP=$3a
PAD=$3c
FRAME=$3e
COUNT=$40
RESTART=$42
COL=$44
ROW=$46
BASE=$48
READ_STEP=$4a
READ_MODE=$4c
REWIND=$4e
TRACE=$1000
JAM=$50
NOTES=$1300

.proc reset
    sei
    clc
    xce
    cld
    rep #$30
    .a16
    .i16
    ldx #$01ff
    txs
    phk
    plb
    lda #0
    tcd
    ldx #REWIND
@clear:
    stz a:$00,x
    dex
    dex
    bpl @clear
.ifdef JAM_GAME
    jsr restore
.endif
    ; A button held through power-on is not a press until it is released.
    lda #$ffff
    sta a:LAST_PAD
    lda #$ff
    sta a:STEP
    sep #$20
    .a8
    lda #$80
    sta INIDISP
    ppu_quiet
    stz NMITIMEN
    stz HDMAEN
    stz TS
    jsr install_station_audio
    sta a:EPOCH
.ifdef JAM_GAME
    ldx #0
    stx a:CONFIRM
    stx a:PROMPT
.endif
    lda #1
    sta BGMODE
    sta TM
    sta BG12NBA
    stz BG1SC
    stz BG1HOFS
    stz BG1HOFS
    lda #$ff
    sta BG1VOFS
    stz BG1VOFS
    stz CGADD
    ldx #0
@color:
    lda a:palette,x
    sta CGDATA
    inx
    cpx #32
    bne @color
    lda #$80
    sta VMAIN
    ldx #$1000
    stx VMADD
    lda #1
    sta a:$4300
    lda #$18
    sta a:$4301
    ldx #tiles
    stx a:$4302
    stz a:$4304
    ldx #TILE_BYTES
    stx a:$4305
    lda #1
    sta a:$420b
    ldx #0
    stx VMADD
    ldx #backdrop
    stx a:$4302
    ldx #2048
    stx a:$4305
    sta a:$420b
    lda #$0f
    sta INIDISP
    lda #1
    sta NMITIMEN
@frame:
    jsr pad_edge
    .a16
    sta a:PAD
    inc a:FRAME
    sep #$20
    .a8
    lda a:$2142
    cmp #$80
    bcs @buttons
    cmp a:STEP
    beq @buttons
    sta a:READ_STEP
    lda a:$2141
    cmp #8
    bcs @buttons
    cmp a:$2141
    bne @buttons
    sta a:READ_MODE
.ifdef JAM_GAME
    lda a:$2143
    sta a:JAM
.endif
    lda a:$2142
    cmp a:READ_STEP
    bne @buttons
    sta a:STEP
    cmp #0
    bne :+
    stz a:REWIND              ; a queued restart has reached bar one
:
    lda a:READ_MODE
    sta a:ACTIVE
    jsr log_step
.ifdef JAM_GAME
    jsr listen
.endif
@buttons:
    rep #$20
    .a16
.ifdef JAM_GAME
    jsr keep_pad
.endif
    lda a:PAD
    bit #$0040                ; X pins the currently sounding bass
    beq @edit
    lda a:PIN
    eor #1
    sta a:PIN
    beq @edit
    lda a:WANT
    and #5
    sta a:WANT
    lda a:ACTIVE
    and #2
    ora a:WANT
    sta a:WANT
@edit:
    lda a:PAD
    bit #$0080                ; A asks for the answer
    beq @undo
    lda a:WANT
    ora #1
    sta a:WANT
    lda a:PIN
    bne @undo
    lda a:WANT
    ora #3
    sta a:WANT
@undo:
    lda a:PAD
    bit #$8000                ; B returns to the original parts
    beq @restart
    lda a:WANT
    and #6
    sta a:WANT
    lda a:PIN
    bne @restart
    lda a:WANT
    and #4
    sta a:WANT
@restart:
    lda a:PAD
    bit #$0200
    beq @break
    lda a:WANT
    and #3
    sta a:WANT
@break:
    lda a:PAD
    bit #$0100
    beq @transport
    lda a:WANT
    ora #4
    sta a:WANT
@transport:
    lda a:PAD
    bit #$1000
    beq @send
    lda #1
    sta a:RESTART
    sta a:REWIND              ; QUEUED stays lit until bar one sounds
@send:
    sep #$20
    .a8
    lda a:PAD
    ora a:PAD+1
.ifdef JAM_GAME
    bne @control
    lda a:TRANSFER
    beq @draw
    jsr send_saved
    bra @publish
@control:
    jsr send_tap
@publish:
.else
    beq @draw
.endif
    lda a:WANT
    sta a:$2141
    lda a:RESTART
    sta a:$2142
    inc a:EPOCH
    lda a:EPOCH
    sta a:$2140
    stz a:RESTART
@draw:
    lda a:STEP
    cmp #$80
    bcs @again
    jsr draw
.ifdef JAM_GAME
    lda a:COMMIT
    beq @again
    jsr keep
.endif
@again:
    jmp @frame
.endproc
.proc log_step
    .a8
    .i16
    rep #$20
    .a16
    lda a:COUNT
    cmp #144
    bcs @done
    asl
    asl
    tax
    lda a:FRAME
    sta a:TRACE,x
    sep #$20
    .a8
    lda a:STEP
    sta a:TRACE+2,x
    lda a:ACTIVE
    sta a:TRACE+3,x
.ifdef JAM_GAME
    lda a:JAM
    sta a:NOTES,x
.endif
    rep #$20
    .a16
    inc a:COUNT
@done:
    sep #$20
    .a8
    rts
.endproc
.proc draw
    .a8
    .i16
    rep #$20
    .a16
    lda a:STEP
    and #15
    sta a:COL
    lda a:STEP
    and #$70
    asl
    asl
    sta a:BASE
    lda a:ACTIVE
    and #7
    xba
    asl
    ora a:BASE
    tax
    stz a:ROW
@row:
    lda a:ROW
    asl
    asl
    asl
    asl
    asl
    clc
    adc #13*32+10
    sta VMADD
    ldy #0
@cell:
    lda a:patterns,x
    and #$ff
    cpy a:COL
    bne :+
    clc
    adc #4
:
    sta VMDATAL
    inx
    iny
    cpy #16
    bne @cell
    inc a:ROW
    lda a:ROW
    cmp #4
    bne @row
.ifdef JAM_GAME
    jsr jam_lamps
.endif
    ; Active groove and queued voicing come from the SPC's committed ports.
    ldx #6*32+23
    stx VMADD
    lda a:ACTIVE
    and #4
    beq @house
    lda #1
    bra @house_lamp
@house:
    lda #3
@house_lamp:
    sta VMDATAL
    ldx #6*32+27
    stx VMADD
    lda a:ACTIVE
    and #4
    beq @no_break
    lda #3
    bra @break_lamp
@no_break:
    lda #1
@break_lamp:
    sta VMDATAL
    ; Three labeled indicator lamps, plus an eight-bar position rail.
    ldx #20*32+2
    stx VMADD
    lda a:ACTIVE
    and #1
    inc a
    sta VMDATAL
    ldx #20*32+12
    stx VMADD
    lda a:WANT
    cmp a:ACTIVE
    bne @queued
    lda a:REWIND
    and #$ff
    beq @matched
@queued:
    lda #2
    bra @lamp
@matched:
    lda #1
@lamp:
    sta VMDATAL
    ldx #20*32+23
    stx VMADD
    lda a:PIN
    inc a
    sta VMDATAL
    lda a:STEP
    lsr
    lsr
    lsr
    lsr
    sta a:COL
    ldx #9*32+12
    stx VMADD
    ldy #0
@bar:
    lda #1
    cpy a:COL
    bne :+
    lda #3
:
    sta VMDATAL
    iny
    cpy #8
    bne @bar
    sep #$20
    .a8
    rts
.endproc
.ifdef JAM_GAME
.include "jam.inc"
.include "keep.inc"
.endif
.include "pad_map.inc"
.include "station_audio.inc"
rti_stub: rti
.byte "PULSE-DECK-ART",0
palette: .res 32
backdrop: .res 2048
patterns: .res 4096
tiles: .res TILE_BYTES
.assert tiles + TILE_BYTES <= $ffc0, lderror, "pulse assets cross header"
.segment "HEADER"
.byte "SUPER PULSE DECK     "
.ifdef JAM_GAME
.byte $20,2,5,1,1,0,0
.else
.byte $20,0,5,0,1,0,0
.endif
.word 0,0
.segment "VECTORS"
.word 0,0,rti_stub,rti_stub,rti_stub,rti_stub,0,rti_stub
.word 0,0,rti_stub,0,rti_stub,rti_stub,reset,rti_stub
