; Rune, the harbor scribe. Call load in forced blank with DB in the
; program bank. Show consumes X = a pose address in VBlank. Both use
; channel zero, A8, X16. Leave the sprite layer off outside the editor.
.proc rune_load
    .a8
    .i16
    lda #2
    sta OBJSEL
    lda #$80
    sta VMAIN
    sta CGADD
    ldx #$4000
    stx VMADD
    phk
    pla
    sta a:$4304
    ldx #(.lobyte(CGDATA) << 8)  ; BBAD0 = CGDATA, DMAP0 = single port
    stx a:$4300
    ldx #rune_palette
    stx a:$4302
    ldx #32
    stx a:$4305
    lda #1
    sta a:$420b
    ldx #$1801
    stx a:$4300
    ldx #rune_tiles
    stx a:$4302
    ldx #768
    stx a:$4305
    sta a:$420b
.ifdef CHAT_V1
    ; Hide unused objects in forced blank without reserving 544 ROM bytes.
    stz OAMADDL
    stz OAMADDH
    ldx #128
@hide:
    stz a:$2104
    lda #240
    sta a:$2104
    stz a:$2104
    stz a:$2104
    dex
    bne @hide
    ldx #32
@small:
    stz a:$2104
    dex
    bne @small
    rts
.else
    ldx #rune_hidden
    ldy #544
    bra rune_oam
.endif
.endproc
.proc rune_show
    .a8
    .i16
    lda #$11
    sta TM
    ldy #32
.endproc
rune_oam:
    stz OAMADDL
    stz OAMADDH
    stx a:$4302
    sty a:$4305
    phk
    pla
    sta a:$4304
    ldx #$0400
    stx a:$4300
    lda #1
    sta a:$420b
    stz OAMADDL
    stz OAMADDH
    rts
.macro rune_pose first, left, top
    .repeat 8, n
        .byte left+(n .mod 2)*8, top+(n/2)*8, first+n, $30
    .endrepeat
.endmacro
rune_ready: rune_pose 0, 208, 40
rune_read:  rune_pose 8, 208, 40
rune_ink:   rune_pose 16, 208, 40
rune_hidden:
.ifndef CHAT_V1
    .repeat 128
        .byte 0,240,0,0
    .endrepeat
    .res 32,0
.endif
.byte "RUNE-ART",0
rune_palette: .res 32
rune_tiles: .res 768
