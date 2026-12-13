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
TRACE=$1000
ONSETS=$1200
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
    ldx #HINT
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
    bit #$1000
    beq @choose
    lda a:BRIEF
    bne @send
    ; Start at the selector has no take to replay yet. Say so.
    lda #1
    sta a:HINT
    sep #$20
    .a8
    jsr draw
    jmp @frame
@choose:
    .a16
    bit #$0080
    beq @other
    lda #1
    bra @send
@other:
    bit #$8000
    beq @stop
    lda #2
    bra @send
@stop:
    bit #$0040
    beq @sample
    lda #0
@send:
    sta a:BRIEF
    stz a:COUNT
    stz a:HINT
    sep #$20
    .a8
    sta a:$2141
    inc a:EPOCH
    lda a:EPOCH
    sta a:$2140
    lda #$fe
    sta a:MASK
    jsr draw
    bra @frame
@sample:
    sep #$20
    .a8
    lda a:$2140
    cmp a:EPOCH
    bne @frame
    lda a:$2141
    cmp #$fe
    bcs @state
    tax
    lda a:$2142
    cmp a:$2142
    bne @frame
    cmp a:STEP
    bne @changed
    lda a:MASK
    cmp #$fe
    beq @first
    jmp @frame
@first:
    lda a:$2142
@changed:
    sta a:STEP
    txa
    sta a:MASK
    ; Record the step and trigger mask actually reported by the audio CPU.
    rep #$20
    .a16
    lda a:COUNT
    cmp #256
    bcs @paint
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
    jsr draw
    jmp @frame
@state:
    cmp a:MASK
    beq @quiet
    sta a:MASK
    jsr draw
@quiet:
    jmp @frame
.endproc

; Only tilemap words for the bar, current chapter and sounding voices change.
.proc draw
    rep #$20
    .a16
    lda a:MASK
    and #$ff
    cmp #$fe
    bcc @playing
    beq @ready
    lda #6
    bra @label
@ready:
    lda a:HINT
    beq @label
    lda #7
    bra @label
@playing:
    lda a:STEP
    and #$ff
    lsr
    lsr
    lsr
    lsr
    tax
    sep #$20
    .a8
    lda a:chapters,x
    rep #$20
    .a16
    and #$ff
@label:
    asl
    asl
    asl
    asl
    asl
    tax
    ldy #0
    lda #20*32+8
    sta VMADD
@text:
    lda a:labels,x
    sta VMDATAL
    inx
    inx
    iny
    cpy #16
    bne @text
    lda #18*32+8
    sta VMADD
    ldy #0
@bar:
    lda a:MASK
    and #$ff
    cmp #$fe
    bcs @unlit
    tya
    asl
    asl
    asl
    asl
    cmp a:STEP
    beq @lit
    bcs @unlit
@lit:
    lda a:lamp+2
    bra @write
@unlit:
    lda a:lamp
@write:
    sta VMDATAL
    iny
    cpy #16
    bne @bar
    lda #16*32+11
    sta VMADD
    ldx #0
@stem:
    lda a:MASK
    and #$ff
    cmp #$fe
    bcs @off
    and a:bits,x
    beq @off
    lda a:lamp+2
    bra @put
@off:
    lda a:lamp
@put:
    sta VMDATAL
    lda a:lamp
    sta VMDATAL
    sta VMDATAL
    inx
    inx
    cpx #8
    bne @stem
    ; Name the chosen take beside the room title.
    lda a:BRIEF
    clc
    adc #8
    asl
    asl
    asl
    asl
    asl
    tax
    ldy #0
    lda #15*32+14
    sta VMADD
@take:
    lda a:labels,x
    sta VMDATAL
    inx
    inx
    iny
    cpy #16
    bne @take
    sep #$20
    .a8
    rts
.endproc
bits: .word 1,2,4,8
chapters: .byte 1,1,2,2,2,2,3,3,4,4,4,4,5,5,5,5
.include "pad_map.inc"
.include "station_audio.inc"
rti_stub: rti
.byte "AFTERIMAGE-ART",0
palette: .res 32
backdrop: .res 2048
labels: .res 11*32
lamp: .res 4
tiles: .res TILE_BYTES
.assert tiles + TILE_BYTES <= $ffc0, lderror, "afterimage assets cross header"
.segment "HEADER"
.byte "AFTERIMAGE SESSIONS  "
.byte $20,0,5,0,1,0,0
.word 0,0
.segment "VECTORS"
.word 0,0,rti_stub,rti_stub,rti_stub,rti_stub,0,rti_stub
.word 0,0,rti_stub,0,rti_stub,rti_stub,reset,rti_stub
