; Optional finished-picture study. The solver, painter and readback have
; already stopped. Only a fresh A edge writes PPU registers, in VBlank.
.proc compare_frame
    .a16
    .i16
    jsr next_frame
    lda PADE
    bit #$0080
    bne @cycle
    rts
@cycle:
    phb
    phk
    plb
    sep #$20
    .a8
    inc a:FINISH_INDEX
    lda a:FINISH_INDEX
    cmp #1
    beq @ink
    cmp #2
    bne @stock
    lda a:KIT
    cmp #KIT_COAST
    beq @water
@stock:
    stz a:FINISH_INDEX
    lda #$80                   ; restore sky HDMA only
    sta HDMAEN
    stz CGADSUB
    stz CGWSEL
    stz WOBJSEL
    bra @done
@ink:
    ; Darken both painted layers, preserving the signature and panel.
    ; A seascape without land has no opaque BG1 pixels.
    lda #$83
    sta CGADSUB
    lda #$20
    sta CGWSEL
    lda #$20 | CM_INK_R
    sta COLDATA
    lda #$40 | CM_INK_G
    sta COLDATA
    lda #$80 | CM_INK_B
    sta COLDATA
    ldx #cm_band
    bra @window
@water:
    ; Add on BG2 inside six thin colour windows over the sea. Neither
    ; the land (BG1), the signature (BG3), nor the subjects (OBJ) blend.
    lda #$02
    sta CGADSUB
    lda #$10                   ; prevent math outside the window
    sta CGWSEL
    lda #$20 | CM_SHEEN_R
    sta COLDATA
    lda #$40 | CM_SHEEN_G
    sta COLDATA
    lda #$80 | CM_SHEEN_B
    sta COLDATA
    ldx #reflections
@window:
    lda #$20
    sta WOBJSEL
    lda #1                     ; mode 1, WH0 and WH1
    sta a:$4360
    lda #<WH0
    sta a:$4361
    stx a:$4362
    lda #^reflections          ; both tables are in this code bank
    sta a:$4364
    lda #$c0
    sta HDMAEN
@done:
    plb
    rep #$20
    .a16
    rts
.endproc

; Count, inclusive left and right. An inverted window disables the glint.
; The reflection widens toward the bottom of the composition.
reflections:
    .byte 114, 1, 0
    .byte 1, 179, 186
    .byte 2, 1, 0
    .byte 1, 173, 185
    .byte 4, 1, 0
    .byte 1, 174, 194
    .byte 5, 1, 0
    .byte 2, 167, 187
    .byte 6, 1, 0
    .byte 1, 172, 203
    .byte 8, 1, 0
    .byte 2, 156, 196
    .byte 1, 1, 0
    .byte 0
