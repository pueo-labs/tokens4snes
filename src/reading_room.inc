; BG2 paper and BG1 type share no space with the inspector or OBJ tiles.
; Load while blank. Channel zero returns to the existing map uploader.
.proc reading_load
    .a8
    .i16
    lda #8
    sta BG2SC
    sta CGADD
    lda #$21
    sta BG12NBA
    stz BG2HOFS
    stz BG2HOFS
    lda #$ff
    sta BG2VOFS
    sta BG2VOFS
    phk
    pla
    sta a:$4304
    ldx #(.lobyte(CGDATA) << 8)  ; BBAD0 = CGDATA, DMAP0 = single port
    stx a:$4300
    ldx #reading_data
    stx a:$4302
    ldx #24
    stx a:$4305
    lda #1
    sta a:$420b
    lda #32
    sta CGADD
    ldx #32
    stx a:$4305
    lda #1
    sta a:$420b
    ldx #$1801
    stx a:$4300
    ldx #$1200
    stx VMADD
    ldx #1024
    stx a:$4305
    sta a:$420b
    ldx #$0800
    stx VMADD
    ldx #1792
    stx a:$4305
    sta a:$420b
    ldx #$0c00
    stx VMADD
    ldx #1792
    stx a:$4305
    sta a:$420b
.if ::TERMINAL_CAPACITY >= 32
    lda #12
    sta BG2SC
    lda #1
.endif
    ldx #$2000
    stx VMADD
    ldx #2560
    stx a:$4305
    sta a:$420b
    rts
.endproc
; Leading line contains the actual guided input. Leave it blank in raw mode.
.proc reading_prompt
    .a16
    .i16
    lda f:OPENING_MODE
    beq @raw
    ldx #0
@line:
    lda f:$7e3280,x
    and #255
    beq @raw
    cmp #32
    beq @space
    cmp #34
    bne :+
    lda #96
:
    cmp #44
    bne :+
    lda #92
:
    ora #$0c00
    phx
    pha
    txa
    asl a
    tax
    pla
    sta f:$7e2942,x
    plx
@space:
    inx
    bra @line
@raw:
    rts
.endproc

; X is the new row. If the next glyph continues a word, move just the
; trailing fragment. No delimiter in 30 cells means a hard break.
.proc reading_wrap
    .a16
    .i16
    cpx #386
    beq @done
    lda a:$64
    bne @done
    lda display_pieces+1,y
    and #255
    beq @done
    phy
    phx
    ldy #30
@scan:
    dex
    dex
    lda f:$7e27fc,x
    and #255
    beq @found
    dey
    bne @scan
    plx
    ply
    rts
@found:
    plx
    cpy #30
    beq @return
    sty a:$64
    lda #30
    sec
    sbc a:$64
    sta a:$64
    asl a
    sta a:$72
    txa
    sec
    sbc #4
    sbc a:$72
    tay
    inc a:$70
@move:
    phx
    tyx
    lda f:$7e2800,x
    pha
    lda #0
    sta f:$7e2800,x
    pla
    plx
    sta f:$7e2800,x
    iny
    iny
    inx
    inx
    dec a:$72
    dec a:$72
    bne @move
@return:
    ply
@done:
    rts
.endproc

reading_pose: rune_pose 8, 232, 16
.byte "READING-PAGE",0
reading_data: .res 56+1024+1792*2+2560

; Keep the canonical 30 x 16 transcript compact. Before a short page
; goes to VRAM, insert leading between lines from the bottom up. Undo
; the layout after DMA. The ninth line uses the full window instead.
.proc reading_space
    .a16
    .i16
    lda f:$7e3200
    cmp #898
    bcc @spread
    ; The first compact frame must erase every old interline space.
    lda f:$7e323a
    bne @done
    lda #1
    sta f:$7e323a
    bra @all
@spread:
    ldx #510
    ldy #1022
@move:
    lda f:$7e2980,x
    pha
    lda #0
    sta f:$7e2980,x
    pla
    phx
    tyx
    sta f:$7e2980,x
    plx
    tya
    and #63
    bne :+
    tya
    sec
    sbc #64
    tay
:
    dey
    dey
    dex
    dex
    bpl @move
@all:
    lda a:$1f42
    beq @done
    lda #384
    sta a:$6c
    lda #1024
    sta a:$6e
@done:
    rts
.endproc
.proc reading_compact
    .a16
    .i16
    lda f:$7e323a
    bne @done
    ldx #0
    ldy #64
@move:
    phx
    tyx
    lda f:$7e2980,x
    pha
    lda #0
    sta f:$7e2980,x
    pla
    plx
    sta f:$7e2980,x
    iny
    iny
    inx
    inx
    txa
    and #63
    bne :+
    tya
    clc
    adc #64
    tay
:
    cpx #512
    bcc @move
@done:
    rts
.endproc

.proc reading_mode
    .a16
    .i16
    lda f:OPENING_MODE
    .repeat 3
        asl a
    .endrepeat
    tax
    ldy #0
@label:
    lda labels,x
    and #255
    cmp #32
    beq @skip
    ora #$1000
    phx
    pha
    tyx
    pla
    sta f:$7e28e6,x
    plx
@skip:
    inx
    iny
    iny
    cpy #16
    bne @label
    rts
labels: .byte "Free    DialogueNight   ",0
.endproc

.if TERMINAL_CAPACITY >= 32
writing_pose: rune_pose 16, 232, 16

; Replace the keys with the topic, the exact opening and a progress track.
; This runs once, before the editor hands the input bytes to the encoder.
.proc show_opening
    rep #$30
    .a16
    .i16
    lda #0
    ldx #2046
@clear:
    sta f:$7e2800,x
    dex
    dex
    bpl @clear
    ldx #0
@title:
    lda hint,x
    sta f:$7e2842,x
    inx
    inx
    cpx #hint_end-hint
    bne @title
    ldx #0
@note:
    lda note,x
    and #255
    cmp #32
    beq @next
    cmp #46
    bne :+
    lda #91
:
    ora #$0800
    phx
    pha
    txa
    asl a
    tax
    pla
    sta f:$7e2b82,x
    plx
@next:
    inx
    cpx #note_end-note
    bne @note
    ldy #0
    ldx #0
@topic:
    cpy a:$1f70
    beq @labels
    lda a:$1f72,y
    and #255
    cmp #32
    beq :+
    ora #$1000
    sta f:$7e28cc,x
:
    iny
    inx
    inx
    bra @topic
@labels:
    jsr reading_prompt
    jsr reading_mode
    sep #$20
    .a8
@visible:
    lda a:$4212
    bmi @visible
@blank:
    lda a:$4212
    bpl @blank
    ldx #reading_pose
    jsr rune_show
    lda #8
    sta BG2SC
    lda #$13
    sta TM
    ldx #0
    stx VMADD
    ldx #$1801
    stx a:$4300
    ldx #$2800
    stx a:$4302
    lda #$7e
    sta a:$4304
    ldx #2048
    stx a:$4305
    lda #1
    sta a:$420b
    rts
hint: .word 2,0,19,20,15,16,0,1,14,4,0,11,5,5,16,0,4,18,1,6,20
hint_end:
note: .byte "Reading your prompt..."
note_end:
.endproc
.endif
