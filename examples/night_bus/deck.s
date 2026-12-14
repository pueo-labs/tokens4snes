.p816
.smart
.include "hw.inc"
.include "ppu_init.inc"
.segment "CODE"
LAST_PAD=$30
MAP=$0800
EPOCH=$32
BRIEF=$34
STEP=$36
MASK=$38
FRAME=$3a
COUNT=$3c
HINT=$3e
QUEUED=$40
PART=$42
EDGE=$44
DIRTY=$46
TRACE=$1000
ONSETS=$1200
LOOP_FRAME=$1400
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
    ldx #DIRTY
@clear:
    stz a:0,x
    dex
    dex
    bpl @clear
    ; A button held through power-on is not a press until it is released.
    lda #$ffff
    sta a:LAST_PAD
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
    lda #$fe
    sta a:MASK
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
@colors:
    lda a:palette,x
    sta CGDATA
    inx
    cpx #32
    bne @colors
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
    jsr draw
    lda #$0f
    sta INIDISP
    lda #1
    sta NMITIMEN
@frame:
    jsr pad_edge
    .a16
    inc a:FRAME
    sta a:EDGE
    stz a:DIRTY
    ; Stop wins over a simultaneous record change.
    bit #$0040
    beq :+
    lda #0
    bra @send
:
    bit #$0080
    beq @breaks
    lda #1
    bra @send
@breaks:
    bit #$8000
    beq @swing
    lda #2
    bra @send
@swing:
    bit #$4000
    beq @sample
    lda #3
@send:
    sta a:BRIEF
    stz a:QUEUED
    stz a:PART
    stz a:EDGE
    inc a:DIRTY
    stz a:COUNT
    stz a:LOOP_FRAME
    lda #$ff
    sta a:STEP
    sep #$20
    .a8
    sta a:MASK
    lda a:LAST_PAD
    and #$30
    sta a:$2142
    lda a:BRIEF
    sta a:$2141
    inc a:EPOCH
    lda a:EPOCH
    sta a:$2140
    bra @again
@sample:
    sep #$20
    .a8
    lda a:$2140
    cmp a:EPOCH
    bne @again
    lda a:$2143
    bit #$40
    beq @again
    lda a:$2142
    cmp a:STEP
    beq @again
    sta a:STEP
    and #15
    bne @attacks
    ; Retire only the command heard by the SPC. A late tap stays queued.
    lda a:$2143
    and #3
    sta a:PART
    cmp a:QUEUED
    bne @attacks
    stz a:QUEUED
@attacks:
    lda a:$2141
    sta a:MASK
    ; Record the step and trigger mask actually reported by the audio CPU.
    rep #$20
    .a16
    lda a:COUNT
    cmp #256
    bcc @record
    lda a:STEP
    bne @paint
    lda a:FRAME
    sta a:LOOP_FRAME
    bra @paint
@record:
    asl
    tax
    sep #$20
    .a8
    lda a:STEP
    sta a:TRACE,x
    lda a:MASK
    sta a:TRACE+1,x
    rep #$20
    .a16
    lda a:FRAME
    sta a:ONSETS,x
    inc a:COUNT
@paint:
    sep #$20
    .a8
    inc a:DIRTY
@again:
    lda a:BRIEF
    beq @live
    lda a:EDGE+1
    and #$0f
    beq @live
    ; Reject diagonals, including a second direction pressed later.
    lda a:LAST_PAD+1
    and #$0f
    cmp #1
    bne :+
    lda #3
    bra @toggle
:
    cmp #4
    beq :+
    cmp #8
    bne @live
:
    lsr
    lsr
@toggle:
    cmp a:QUEUED
    bne @queue
    lda #0
@queue:
    sta a:QUEUED
    inc a:DIRTY
@live:
    lda a:LAST_PAD
    and #$30
    ora a:QUEUED
    sta a:$2142
    and #$30
    bne @hint
    lda a:PART
    beq @hint
    clc
    adc #7
    bra @compare
@hint:
    lsr
    lsr
    lsr
    lsr
@compare:
    cmp a:HINT
    beq @check
    sta a:HINT
    inc a:DIRTY
@check:
    lda a:DIRTY
    beq @done
    jsr draw
@done:
    jmp @frame
.endproc
.proc draw
    rep #$20
    .a16
    lda #15*32+8
    sta VMADD
    lda a:BRIEF
    jsr line
    lda #21*32+8
    sta VMADD
    lda a:QUEUED
    clc
    adc #8
    jsr line
    lda #20*32+8
    sta VMADD
    lda a:HINT
    clc
    adc #4
    jsr line
    lda #18*32+8
    sta VMADD
    ldy #0
@bar:
    lda a:COUNT
    beq @dim
    tya
    asl
    asl
    asl
    asl
    cmp a:STEP
    beq @lit
    bcs @dim
@lit:
    lda a:lamp+2
    bra @put
@dim:
    lda a:lamp
@put:
    sta VMDATAL
    iny
    cpy #16
    bne @bar
    lda #17*32+8
    sta VMADD
    ldx #0
@voice:
    lda a:COUNT
    beq @off
    lda a:MASK
    and a:bits,x
    beq @off
    lda a:lamp+2
    bra @write
@off:
    lda a:lamp
@write:
    sta VMDATAL
    lda a:lamp
    sta VMDATAL
    inx
    inx
    cpx #16
    bne @voice
    sep #$20
    .a8
    rts
.endproc
.proc line
    .a16
    asl
    asl
    asl
    asl
    asl
    tax
    ldy #16
@copy:
    lda a:labels,x
    sta VMDATAL
    inx
    inx
    dey
    bne @copy
    rts
.endproc
bits: .word 1,2,4,8,16,32,64,128
.include "pad_map.inc"
.include "station_audio.inc"
rti_stub: rti
.byte "NIGHT-BUS-ART",0
palette: .res 32
backdrop: .res 2048
labels: .res 15*32
lamp: .res 4
tiles: .res TILE_BYTES
.assert tiles + TILE_BYTES <= $ffc0, lderror, "night bus assets cross header"
.segment "HEADER"
.byte "NIGHT BUS            "
.byte $20,0,5,0,1,0,0
.word 0,0
.segment "VECTORS"
.word 0,0,rti_stub,rti_stub,rti_stub,rti_stub,0,rti_stub
.word 0,0,rti_stub,0,rti_stub,rti_stub,reset,rti_stub
