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
MIX=$40
OFFSET=$42
QUIZ=$46
STREAK=$48
EDGE=$4a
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
    ldx #EDGE
@clear:
    stz a:0,x
    dex
    dex
    bpl @clear
    jsr restore
    dec a:STATUS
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
    jsr draw_mix
    rep #$20
    .a16
    jsr draw_status
    sep #$20
    .a8
    lda #$0f
    sta INIDISP
    lda #1
    sta NMITIMEN
@frame:
    jsr pad_edge
    .a16
    inc a:FRAME
    pha
    jsr draw_status
    jsr mix_input
    .a8
    ldx a:REPLAY
    beq @indicator
    ldx a:COUNT
    beq @indicator
    lda a:$2143
    and #$30
@indicator:
    cmp a:MIX
    beq @unchanged
    sta a:MIX
    jsr draw_mix
@unchanged:
    rep #$20
    .a16
    pla
    sta a:EDGE
    bit #$0040
    beq @mode
    stz a:QUIZ
    stz a:STREAK
    lda #0
    jmp @send
@mode:
    lda a:QUIZ
    cmp #1
    beq @hidden
    lda a:EDGE
    bit #$2000
    beq @listen
    lda a:STREAK
    cmp #3
    bcc @round
    stz a:STREAK
@round:
    lda #1
    sta a:QUIZ
    ; Vary the take with press timing. No battery or random hardware.
    lda a:FRAME
    lsr
    lsr
    lsr
    eor a:FRAME
    and #1
    inc
    jmp @send
@hidden:
    lda a:EDGE
    bit #$1000
    beq @guess
    lda a:BRIEF
    jmp @send
@guess:
    lda a:COUNT
    cmp #18
    bcs @open
    jmp @sample
@open:
    lda a:EDGE
    and #$8080
    cmp #$0080
    beq @early
    cmp #$8000
    beq @late
    jmp @sample
@early:
    lda #1
    bra @judge
@late:
    lda #2
@judge:
    cmp a:BRIEF
    bne @miss
    inc a:STREAK
    lda #2
    bra @result
@miss:
    stz a:STREAK
    lda #3
@result:
    sta a:QUIZ
    sep #$20
    .a8
    jsr draw
    jmp @frame
@listen:
    .a16
    ldx a:QUIZ
    bne @transport
    bit #$0400
    beq @up
    ldx a:STORED
    beq @transport
    lda a:KEPT
    and #$ff
    sta a:BRIEF
    lda #1
    sta a:REPLAY
    lda a:BRIEF
    bra @command
@up:
    bit #$0800
    beq @transport
    jsr keep_mix
    jmp @frame
@transport:
    bit #$1000
    beq @choose
    lda a:BRIEF
    bne @send
    ; Explain the three take buttons at the selector.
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
    beq @glass
    lda #2
    bra @send
@glass:
    bit #$4000
    beq @sample
    lda #3
@send:
    stz a:REPLAY
    sta a:BRIEF
    lda a:QUIZ
    cmp #1
    beq @seek
    stz a:QUIZ
    stz a:STREAK
    lda a:BRIEF
    bra @command
@seek:
    lda a:BRIEF
    clc
    adc #3
@command:
    ldx a:BRIEF
    stx a:PLAYED
    stz a:CONFIRM
    stz a:COUNT
    stz a:HINT
    pha
    jsr mix_input
    rep #$20
    .a16
    pla
    sep #$20
    .a8
    sta a:$2141
    inc a:EPOCH
    lda a:EPOCH
    sta a:$2140
    lda #$fe
    sta a:MASK
    jsr draw
    jmp @frame
@sample:
    sep #$20
    .a8
    lda a:$2140
    cmp a:EPOCH
    bne @quiet
    lda a:$2141
    cmp #$fe
    bcs @state
    tax
    lda a:$2142
    cmp a:$2142
    bne @quiet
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
    jsr listen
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
    lda a:QUIZ
    beq @normal
    cmp #1
    bne @reveal
    lda a:COUNT
    cmp #18
    lda #17
    adc #0
    bra @label
@reveal:
    lda a:STREAK
    cmp #3
    bcc @score
    lda #21
    bra @label
@score:
    lda a:QUIZ
    clc
    adc #17
    bra @label
@normal:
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
    lda #16*32+9
    sta VMADD
    ldx #0
@stem:
    lda a:QUIZ
    beq @voice
    cpx #0
    beq @blank
    cpx #8
    beq @blank
    txa
    lsr
    dec
    cmp a:STREAK
    bcs @off
    bra @bright
@voice:
    lda a:MASK
    and #$ff
    cmp #$fe
    bcs @off
    and a:bits,x
    beq @off
@bright:
    lda a:lamp+2
    bra @put
@blank:
    lda a:lamp+4
    bra @put
@off:
    lda a:lamp
@put:
    sta VMDATAL
    lda a:lamp+4
    sta VMDATAL
    sta VMDATAL
    inx
    inx
    cpx #10
    bne @stem
    ; Conceal the answer until a single fresh guess.
    lda a:QUIZ
    cmp #1
    bne @show
    lda #16
    bra @title
@show:
    lda a:BRIEF
    clc
    adc #8
@title:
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
    ; The audio step moves the ferry. Leave it docked after the last note.
    lda #12*32+9
    sta VMADD
    lda a:BRIEF
    cmp #3
    bne @river
    lda a:MASK
    cmp #$fe
    beq @river
    lda a:STEP
    lsr
    lsr
    lsr
    ; Half-bar number times 42 bytes per strip.
    asl
    sta a:OFFSET
    asl
    asl
    sta a:OFFSET+2
    asl
    asl
    clc
    adc a:OFFSET+2
    adc a:OFFSET
    tax
    ldy #21
@boat:
    lda a:river,x
    sta VMDATAL
    inx
    inx
    dey
    bne @boat
    bra @return
@river:
    ldx #0
@water:
    lda a:backdrop+2*(12*32+9),x
    sta VMDATAL
    inx
    inx
    cpx #42
    bne @water
@return:
    sep #$20
    .a8
    rts
.endproc
.proc draw_mix
    .a8
    rep #$20
    .a16
    lda #22*32+8
    sta VMADD
    lda a:MIX
    asl
    tax
    ldy #16
@text:
    lda a:labels+12*32,x
    sta VMDATAL
    inx
    inx
    dey
    bne @text
    sep #$20
    .a8
    rts
.endproc
bits: .word 1,2,4,8,16
chapters: .byte 1,1,2,2,2,2,3,3,4,4,4,4,5,5,5,5
.include "mix.inc"
.include "pad_map.inc"
.include "station_audio.inc"
rti_stub: rti
.byte "AFTERIMAGE-ART",0
palette: .res 32
backdrop: .res 2048
labels: .res 29*32
lamp: .res 6
river: .res 32*42
tiles: .res TILE_BYTES
.assert tiles + TILE_BYTES <= $ffc0, lderror, "afterimage assets cross header"
.segment "HEADER"
.byte "AFTERIMAGE SESSIONS  "
.byte $20,2,5,1,1,0,0
.word 0,0
.segment "VECTORS"
.word 0,0,rti_stub,rti_stub,rti_stub,rti_stub,0,rti_stub
.word 0,0,rti_stub,0,rti_stub,rti_stub,reset,rti_stub
