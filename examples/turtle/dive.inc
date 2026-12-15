; This view owns the shared Mode 7 latch only while the narrator is asleep.
; Only the foreground loop writes the latch. HDMA is disabled.
DIVE=$72
VIDEO_MODE=$74
EXPANDED=$76
NEAR=$78
DRIFT=$7a
ENTERED=$7c
SURFACED=$7e
HUD_X=$80
HUD_Y=$82
OBJECTS=$84
NOTE_MODE=$86
MATH_COUNT=$88
MATH_BLOCKED=$8a
MATH_PRODUCT=$8c
FLIP_PENDING=$8e
SIM_LO=$90
SIM_HI=$92
STRIDE=$94
BIRD_LOC=$96
BIRD_CAUSE=$98
BIRD_TIMER=$9a
CALM_VISITS=$9c
FISH_STATE=$9e
DIVE_LAST=FISH_STATE
.proc prepare_dive
    .a16
    lda a:EXPANDED
    cmp #DIVE_BYTES
    bcs @done
    tay
    lsr
    tax
    sep #$20
    .a8
    phb
    lda #$7e
    pha
    plb
    ; Sixty-four packed ROM bytes per walking frame. The east end is at
    ; least 176 walking frames from spawn, longer than the 128 batches.
@unpack:
    lda f:dive_packed+(DIVE_ROM_BANK << 16),x
    pha
    and #15
    sta a:DIVE_RAM,y
    iny
    pla
    lsr
    lsr
    lsr
    lsr
    sta a:DIVE_RAM,y
    iny
    inx
    txa
    and #63
    bne @unpack
    plb
    rep #$20
    .a16
    sty a:EXPANDED
@done:
    rts
.endproc
.proc enter_dive
    .a16
    inc a:ENTERED
    lda #1
    sta a:DIVE
    sta a:FLIP_PENDING
    stz a:NEAR
    stz a:DRIFT
    sep #$20
    .a8
    lda #$8f
    sta INIDISP
    lda #7
    sta BGMODE
    sta a:VIDEO_MODE
    lda #$11
    sta TM
    stz M7SEL
    stz CGADD
    ldx #0
@palette:
    lda dive_colors,x
    sta CGDATA
    inx
    cpx #32
    bne @palette
    lda #159
    sta CGADD
    lda dive_colors+30
    sta CGDATA
    lda dive_colors+31
    sta CGDATA
    lda #$80
    sta VMAIN
    ldx #0
    stx VMADD
    stz a:$4300
    lda #$19
    sta a:$4301
    ldx #DIVE_RAM
    stx a:$4302
    lda #$7e
    sta a:$4304
    ldx #DIVE_BYTES
    stx a:$4305
    lda #1
    sta a:$420b
    ; Font sprites occupy the second 32-tile group in OBJ memory.
    ldx #$4200
    stx VMADD
    ldx #tiles
    ldy #864
    jsr transfer
    stz VMAIN
    ldx #0
    ldy #0
@row:
    sty VMADD
@cell:
    lda dive_map,x
    sta VMDATAL
    inx
    txa
    and #31
    bne @cell
    rep #$20
    .a16
    tya
    clc
    adc #128
    tay
    sep #$20
    .a8
    cpx #896
    bne @row
    stz M7B
    stz M7B
    stz M7C
    stz M7C
    lda #128
    sta M7X
    stz M7X
    lda #104
    sta M7Y
    stz M7Y
    jsr lens
    jsr dive_hud
    rep #$20
    .a16
.ifdef DIVE_PROBE
    jsr guarded_math
.endif
    rts
.endproc
.proc lens
    .a8
    lda a:DRIFT
    sta BG1HOFS
    lda a:DRIFT+1
    sta BG1HOFS
    lda #255
    sta BG1VOFS
    sta BG1VOFS
    lda a:NEAR
    bne @near
    stz M7A
    lda #1
    sta M7A
    stz M7D
    sta M7D
    rts
@near:
    lda #$c0
    sta M7A
    stz M7A
    sta M7D
    stz M7D
    rts
.endproc
.proc dive_hud
    .a8
    stz OAMADDL
    stz OAMADDH
    stz a:OBJECTS
    lda #160
    sta a:HUD_Y
    ldx #title
    jsr label
    lda #176
    sta a:HUD_Y
    ldx #fish_feeding
    lda a:FISH_STATE
    and #3
    beq @fish_line
    cmp #1
    bne :+
    ldx #fish_school
    bra @fish_line
:
    cmp #2
    bne :+
    ldx #fish_cover
    bra @fish_line
:
    ldx #fish_return
@fish_line:
    jsr label
    lda #192
    sta a:HUD_Y
    ldx #look
    jsr label
    lda #208
    sta a:HUD_Y
    ldx #surface
    jsr label
    ldx a:OBJECTS
@hide:
    stz a:$2104
    lda #240
    sta a:$2104
    stz a:$2104
    stz a:$2104
    inx
    cpx #128
    bne @hide
    stz OAMADDL
    lda #1
    sta OAMADDH
    ldx #32
@high:
    stz a:$2104
    dex
    bne @high
    stz OAMADDL
    stz OAMADDH
    rts
title: .asciiz "BENEATH THE WILLOW"
fish_feeding: .asciiz "MINNOWS VENTURE INTO LIGHT"
fish_school:  .asciiz "MINNOWS SCHOOL BY THE ROOTS"
fish_cover:   .asciiz "MINNOWS HIDE UNDER THE ROOTS"
fish_return:  .asciiz "SHELTER FOUND  MINNOWS CALM"
look: .asciiz "Y CLOSER   LEFT RIGHT DRIFT"
surface: .asciiz "A LISTEN ABOVE   B SURFACE"
.endproc
.proc label
    .a8
    lda #16
    sta a:HUD_X
@letter:
    lda a:0,x
    beq @done
    cmp #32
    beq @space
    lda a:HUD_X
    sta a:$2104
    lda a:HUD_Y
    sta a:$2104
    lda a:0,x
    sec
    sbc #32
    sta a:$2104
    lda #$32
    sta a:$2104
    inc a:OBJECTS
@space:
    lda a:HUD_X
    clc
    adc #8
    sta a:HUD_X
    inx
    bra @letter
@done:
    rts
.endproc
.proc dive_input
    .a16
    lda a:HELD
    bit #$8000
    bne @surface
    bit #$0080
    bne @listen
    bit #$4000
    beq @drift
    lda a:NEAR
    eor #1
    sta a:NEAR
    stz a:DRIFT
@drift:
    lda a:NEAR
    beq @update
    lda a:LAST_PAD
    and #$0300
    cmp #$0100
    beq @right
    cmp #$0200
    bne @update
    lda a:DRIFT
    cmp #$ffec
    beq @update
    dec a:DRIFT
    bra @update
@right:
    lda a:DRIFT
    cmp #20
    beq @update
    inc a:DRIFT
@update:
    sep #$20
    .a8
    jsr lens
    rep #$20
    .a16
    rts
@surface:
    jsr leave
    rts
@listen:
    jsr leave
    lda a:VIDEO_MODE
    sta a:NOTE_MODE
.ifdef DIVE_PROBE
    jsr guarded_math
.endif
    jsr observe
.ifdef TURTLE_GAME
    ; Restore video and expose a full Mode 1 field before a first real MAC.
    lda #1
    sta f:PENDING_THOUGHT
.endif
    jsr ui
    rts
.endproc
.proc leave
    .a16
    lda #1
    sta a:FLIP_PENDING
    sep #$20
    .a8
    lda #$8f
    sta INIDISP
    jsr bank_video
    jsr season
    rep #$20
    .a16
    stz a:DIVE
    inc a:SURFACED
    jsr sprite
    jsr ui
    rts
.endproc
.ifdef DIVE_PROBE
; Separate arithmetic diagnostic, never linked into the playable image.
.proc guarded_math
    .a16
    lda a:DIVE
    bne @blocked
    lda a:VIDEO_MODE
    cmp #1
    bne @blocked
    sep #$20
    .a8
    lda #7
    sta M7A
    stz M7A
    lda #3
    sta M7B
    rep #$20
    .a16
    lda MPYL
    sta a:MATH_PRODUCT
    inc a:MATH_COUNT
    rts
@blocked:
    inc a:MATH_BLOCKED
    rts
.endproc
.endif
