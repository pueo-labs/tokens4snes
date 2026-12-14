; Post-turn page, reached after the final transcript field. The five layer
; counts live outside the cache. Keep the transcript in its original shadow.
INSPECT_PAGE = $0542
INSPECT_PREV = $0540
INSPECT_READY = $0544
INSPECT_LAYER = $0546

.proc inspect_controls
    phk
    plb
    rep #$30
    .a16
    .i16
    lda #0
    tcd
    stz a:INSPECT_PAGE
    stz a:INSPECT_READY
    sep #$20
    .a8
    lda #1
    sta NMITIMEN
    lda f:$7e3205
    beq :+
    jml f:$008003
:
    rep #$20
    .a16
    lda a:$4218
    sta a:INSPECT_PREV
@result:
    jsr wait_inspect_blank
.ifdef CHAT_V1
    lda #26*32+9
.else
    lda #32+9
.endif
    sta VMADD
    ldx #0
@hint:
    lda next_hint,x
    sta VMDATAL
    inx
    inx
    cpx #18
    bne @hint
@poll:
    jsr wait_inspect_blank
    sep #$20
    .a8
@start:
    lda a:$4212
    bpl @poll
    and #1
    beq @start
@busy:
    lda a:$4212
    and #1
    bne @busy
    rep #$20
    .a16
    lda a:INSPECT_PREV
    eor #$ffff
    and a:$4218
    ldx a:$4218
    stx a:INSPECT_PREV
    bit #$8000
    beq @flash
    ldx a:INSPECT_PAGE
    bne @close
    jml f:$008003
@flash:
    bit #$4000
    beq @poll
    lda a:INSPECT_PAGE
    bne @close
    inc a:INSPECT_PAGE
    lda a:INSPECT_READY
    bne @show
    jsr draw_inspector
    jsr load_inspect_digits
    jsr inspect_upload
    inc a:INSPECT_READY
@show:
    sep #$20
    .a8
.if .defined(TERMINAL_SETTINGS) .or .defined(CHAT_V1)
    lda #1
    sta TM
.endif
    lda #4
    sta BG1SC
    bra @poll
@close:
    stz a:INSPECT_PAGE
    sep #$20
    .a8
    stz BG1SC
.if .defined(TERMINAL_SETTINGS) .or .defined(CHAT_V1)
    lda #$13
    sta TM
.endif
    bra @poll
next_hint: .word 25,0,9,14,19,16,5,3,20
.endproc

.proc wait_inspect_blank
    sep #$20
    .a8
@active:
    lda a:$4212
    bmi @active
@blank:
    lda a:$4212
    bpl @blank
    rep #$20
    .a16
    rts
.endproc

.proc inspect_upload
    .i16
    jsr wait_inspect_blank
    lda #$0400
    sta VMADD
    lda #MAP
    sta a:$4302
    lda #2048
    sta a:$4305
    sep #$20
    .a8
    lda #$80
    sta VMAIN
    lda #1
    sta a:$4300
    lda #$18
    sta a:$4301
    lda #$7e
    sta a:$4304
    lda #1
    sta a:$420b
    rep #$20
    .a16
    rts
.endproc

.proc draw_inspector
    .a16
    .i16
    lda #0
    ldx #0
@clear:
    sta a:MAP,x
    inx
    inx
    cpx #2048
    bne @clear
    ldy #lines
@line:
    lda $0000,y
    beq @bars
    tax
    iny
    iny
@char:
    lda $0000,y
    and #255
    iny
    cmp #0
    beq @line
    and #31
    sta a:MAP,x
    inx
    inx
    bra @char
@bars:
    stz a:INSPECT_LAYER
    ldx #8*64+18
@layer:
    phx
    ldx a:INSPECT_LAYER
    lda f:$7e3210,x
    plx
    pha
    ; Right-align the count after the sixteen meter cells.
    ldy #0
@hundreds:
    cmp #100
    bcc @tens_start
    sec
    sbc #100
    iny
    bra @hundreds
@tens_start:
    pha
    tya
    beq :+
    clc
    adc #45
    sta a:MAP+36,x
:
    pla
    ldy #0
@tens:
    cmp #10
    bcc @ones
    sec
    sbc #10
    iny
    bra @tens
@ones:
    clc
    adc #45
    sta a:MAP+40,x
    tya
    bne @put_tens
    lda a:MAP+36,x
    beq @meter
    lda #0
@put_tens:
    clc
    adc #45
    sta a:MAP+38,x
@meter:
    pla
    ldy #16
@cell:
    cmp #16
    bcc @tail
    sec
    sbc #16
    pha
    lda #44
    bra @put
@tail:
    clc
    adc #28
    sta a:MAP,x
    lda #0
    bra @advance
@put:
    sta a:MAP,x
    pla
@advance:
    inx
    inx
    dey
    bne @cell
    txa
    clc
    adc #3*64-32
    tax
    inc a:INSPECT_LAYER
    inc a:INSPECT_LAYER
    lda a:INSPECT_LAYER
    cmp #10
    beq :+
    jmp @layer
:
    rts
lines:
    .word 2*64+2
    .asciiz "CACHE INSPECTOR"
    .word 5*64+2
    .asciiz "CACHED POSITIONS PER LAYER"
    .word 8*64+2
    .asciiz "ONE"
    .word 11*64+2
    .asciiz "TWO"
    .word 14*64+2
    .asciiz "THREE"
    .word 17*64+2
    .asciiz "FOUR"
    .word 20*64+2
    .asciiz "FIVE"
    .word 23*64+2
    .asciiz "SIXTEEN SLOTS PER CELL"
    .word 26*64+2
    .asciiz "B  RETURN"
    .word 0
.endproc

; Ten original three-by-five digits follow the gauge tiles at tile 45.
.proc load_inspect_digits
    .i16
    jsr wait_inspect_blank
    lda #$1168
    sta VMADD
    sep #$20
    .a8
    ldy #0
@row:
.ifdef CHAT_V1
    lda chat_font_symbols,y
.else
    lda digits,y
.endif
    sta VMDATAL
    stz VMDATAL+1
    iny
    cpy #80
    bne @row
    rep #$20
    .a16
    rts
digits:
    .byte $e0,$a0,$a0,$a0,$e0,0,0,0
    .byte $40,$c0,$40,$40,$e0,0,0,0
    .byte $e0,$20,$e0,$80,$e0,0,0,0
    .byte $e0,$20,$e0,$20,$e0,0,0,0
    .byte $a0,$a0,$e0,$20,$20,0,0,0
    .byte $e0,$80,$e0,$20,$e0,0,0,0
    .byte $e0,$80,$e0,$a0,$e0,0,0,0
    .byte $e0,$20,$40,$40,$40,0,0,0
    .byte $e0,$a0,$e0,$a0,$e0,0,0,0
    .byte $e0,$a0,$e0,$20,$e0,0,0,0
.endproc
