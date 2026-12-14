; Optional Mode 7 mounting table. The tilemap is a separate low-byte
; plane. The 192 print tiles come from the current learned or recalled CELLS.
.proc turn_compute_allowed
    .a8
    lda a:T_MODE
    beq @ok
    inc a:T_DENIED
    clc
    rts
@ok:
    ; $80 distinguishes a witnessed Mode 0 from an uninitialized trace byte.
    ora #$80
    sta a:T_FIRST_MODE
    sec
    rts
.endproc
.ifdef TURN_PROBE
; Diagnostic only: replace the encoder's actual previous-byte times three.
; Preserve the warm editor's quicker shift/add in the production cartridge.
.proc turn_triple
    .a8
    pha
    jsr turn_compute_allowed
    bcc @denied
    pla
    sta M7A
    stz M7A
    lda #3
    sta M7B
    lda MPYL
    inc a:T_PROBES
    rts
@denied:
    pla
    lda #0
    rts
.endproc
.endif

.proc enter_turn
    .a16
    .i16
    stz a:T_ANGLE
    sep #$20
    .a8
    lda #$8f
    sta INIDISP
    lda #7
    sta BGMODE
    sta a:T_MODE
    stz M7SEL
    stz BG1HOFS
    stz BG1HOFS
    stz BG1VOFS
    stz BG1VOFS
    lda #128
    sta M7X
    stz M7X
    lda #112
    sta M7Y
    stz M7Y
    lda #$11
    sta TM
    stz CGADD
    ldx #0
@colors:
    lda table_colors,x
    sta CGDATA
    inx
    cpx #16
    bne @colors
    ; Put the four real inks at indices 8..11.
    ldx #0
    lda a:COOL
    beq @ink
    ldx #8
@ink:
    lda palette,x
    sta CGDATA
    inx
    txa
    and #7
    bne @ink
    ; Fixed source transfer clears the low bytes of all 128x128 map entries.
    stz VMAIN
    ldx #0
    stx VMADD
    lda #8
    sta a:$4300
    lda #$18
    sta a:$4301
    ldx #zero
    stx a:$4302
    stz a:$4304
    ldx #16384
    stx a:$4305
    lda #1
    sta a:$420b
    lda #$80
    sta VMAIN
    ldx #0
    stx VMADD
@patterns:
    lda turn_tiles,x
    sta a:$2119
    inx
    cpx #turn_tiles_end-turn_tiles
    bne @patterns
    stz VMAIN
    ldx #0
    ldy #0
@row:
    sty VMADD
@tile:
    lda mount,x
    sta VMDATAL
    inx
    txa
    and #31
    bne @tile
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
    ldx #0
    ldy #8*128+8
@print_row:
    sty VMADD
@print_cell:
    lda a:CELLS,x
    and #3
    clc
    adc #1
    sta VMDATAL
    inx
    txa
    and #15
    bne @print_cell
    rep #$20
    .a16
    tya
    clc
    adc #128
    tay
    sep #$20
    .a8
    cpx #192
    bne @print_row
    jsr turn_objects
    jsr turn_matrix
.ifdef TURN_PROBE
    ; Deliberately attempt a real encoder product under Mode 7. The guard
    ; must return without reaching even its first multiplier operand.
    lda #85
    jsr turn_triple
.endif
    lda #15
    sta INIDISP
@wait:
    jsr pad_edge
    .a16
    bit #$1000
    bne @edit
    bit #$8000
    bne @exit
    bit #$0100
    beq @left
    lda a:T_ANGLE
    cmp #2
    beq @wait
    inc a:T_ANGLE
    bra @matrix
@left:
    bit #$0200
    beq @wait
    lda a:T_ANGLE
    cmp #$fffe
    beq @wait
    dec a:T_ANGLE
@matrix:
    sep #$20
    .a8
    jsr turn_matrix
    bra @wait
@edit:
    .a16
    lda #1
    sta a:T_EDITOR
    lda a:G_MODE
    beq @exit
    ; An explicit edit of a filed postcard starts with its own caption.
    ldx a:G_OFFSET
    lda a:G_DATA+4,x
    and #255
    sta a:LENGTH
    sep #$20
    .a8
    ldy #0
@copy:
    lda a:G_DATA+6,x
    sta a:DRAFT,y
    inx
    iny
    cpy a:LENGTH
    bne @copy
    lda #0
    sta a:DRAFT,y
    rep #$20
    .a16
    stz a:G_MODE
    stz a:G_TAG
@exit:
    sep #$20
    .a8
    lda #$8f
    sta INIDISP
    rep #$20
    .a16
    rts
zero: .byte 0
.endproc

.proc turn_matrix
    .a8
    rep #$20
    .a16
    lda a:T_ANGLE
    clc
    adc #2
    asl
    asl
    asl
    tax
    sep #$20
    .a8
.repeat 4, I
    lda matrices+2*I,x
    sta M7A+I
    lda matrices+2*I+1,x
    sta M7A+I
.endrepeat
    rts
; Q8 inverse view matrices around the center of the mounted print.
matrices:
    .word 224,136,$ff78,224, 240,72,$ffb8,240, 232,0,0,232
    .word 240,$ffb8,72,240, 224,$ff78,136,224
.endproc

.proc turn_objects
    .a8
    ; A bank at VRAM word $4000 contains original 8x8 lettering for OBJ.
    lda #2
    sta OBJSEL
    lda #$80
    sta VMAIN
    ldx #16384
    stx VMADD
    ldx #0
@glyph:
    lda font,x
    sta VMDATAL
    sta a:$2119
    inx
    inx
    txa
    and #15
    bne @glyph
    ldy #8
@upper:
    stz VMDATAL
    stz a:$2119
    dey
    bne @upper
    cpx #432
    bne @glyph
    lda #131
    sta CGADD
    lda #<hud_color
    sta CGDATA
    lda #>hud_color
    sta CGDATA
    stz OAMADDL
    stz OAMADDH
    stz a:T_OAM
    stz a:T_OAM+1
    lda #8
    sta a:T_TOP
    ldx #title
    jsr lettering
    lda #200
    sta a:T_TOP
    ldx #rotate
    jsr lettering
    lda #208
    sta a:T_TOP
    ldx #leave
    jsr lettering
    ldx a:T_OAM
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
@small:
    stz a:$2104
    dex
    bne @small
    stz OAMADDL
    stz OAMADDH
    rts
lettering:
    lda #16
    sta a:T_LEFT
@letter:
    lda a:0,x
    beq @done
    cmp #32
    beq @space
    lda a:T_LEFT
    sta a:$2104
    lda a:T_TOP
    sta a:$2104
    lda a:0,x
    sec
    sbc #'A'-1
    sta a:$2104
    lda #$30
    sta a:$2104
    inc a:T_OAM
@space:
    lda a:T_LEFT
    clc
    adc #8
    sta a:T_LEFT
    inx
    bra @letter
@done:
    rts
title: .asciiz "POSTCARD HARBOR"
rotate: .asciiz "LEFT RIGHT TURN"
leave: .asciiz "B BACK   START EDIT"
hud_color = $5f7b
.endproc
; Studio table, paper, edge and shadow. Tiles 1..4 are the learned inks.
table_colors: .word $18a6,$1cc7,$20e8,$35b0,$5f18,$6f9d,$356d,$1064
turn_tiles:
.repeat 8,T
    .repeat 8,Row
        .repeat 8,Col
            .if T = 0
                .byte 1 + ((Row = 0) && (Col < 5)) - ((Row = 5) && (Col > 3))
            .elseif T <= 4
                .byte 7 + T
            .else
                .byte T
            .endif
        .endrepeat
    .endrepeat
.endrepeat
turn_tiles_end:
mount:
.repeat 28,Row
    .repeat 32,Col
        .if Col >= 7 && Col <= 24 && Row >= 7 && Row <= 20
            .byte 5
        .elseif Col >= 8 && Col <= 25 && Row >= 8 && Row <= 21
            .byte 7
        .else
            .byte 0
        .endif
    .endrepeat
.endrepeat
