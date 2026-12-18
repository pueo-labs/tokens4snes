; Bank 14 owns the diagnostic keyboard font. The model leaves its six-byte
; decision records and generated IDs in WRAM. Render those IDs after decoding
; the cartridge vocabulary. A screen holds 30 cells per row, up to 16 rows.
; Y is a byte offset into the generated ID receipt. Preserve the cursor in X.
.macro load_generated_id
.ifdef LONG_TERMINAL
    phx
    tyx
    lda f:$7e3000,x
    plx
.else
    lda a:$1f50,y
.endif
.endmacro

.proc show_result
    phb
    phd
    phk
    plb
    rep #$30
    .a16
    .i16
    lda #0
    tcd
    stz a:$70
    lda a:$1f42
    beq @first
    lda f:$7e3200
    tax
    sta a:$6c
    lda f:$7e3202
    sta a:$64
    lda a:$1f46
    dec a
    dec a
    asl a
    tay
    load_generated_id
    sta a:$68
.ifdef CHAT_V1
    jmp @token
.else
    bra @token
.endif
@first:
.if .defined(TERMINAL_SETTINGS) .or .defined(CHAT_V1)
    lda #0
    sta f:$7e323a
.ifdef CHAT_V1
    sta f:CHAT_BREAK
.endif
.endif
    lda #0
    ldx #0
@clear:
    sta f:$7e2800,x
    inx
    inx
    cpx #2048
    bne @clear
    ldx #0
@edit_hint:
    lda result_hint,x
.ifdef CHAT_V1
    sta f:$7e2e82,x
.else
    sta f:$7e2842,x
.endif
    inx
    inx
    cpx #12
    bne @edit_hint
.ifdef CHAT_V1
    ldx #0
    ldy #0
@chat_title:
    lda chat_title,y
    and #255
    sta f:$7e2856,x
    iny
    inx
    inx
    cpy #chat_title_end-chat_title
    bne @chat_title
    jsr chat_headings
.endif
    ; Prompt tile numbers are contiguous A..Z. Keep the prompt on row 3.
    ldx #0
    ldy #0
@prompt:
    cpy a:$1f70
    beq @answer
.ifdef CHAT_V1
    phx
    tyx
    lda f:CHAT_DRAFT,x
    plx
.else
    lda a:$1f72,y
.endif
    and #255
.ifdef WIDE_DRAFT
    cmp #32
    bne :+
    lda #64
:
.endif
    sec
    sbc #64
.ifdef CHAT_V1
    ; Show the request in the case the model reads: the first letter as
    ; typed and the rest lowercase. A space stays tile zero.
    beq @cased
    cpy #0
    beq @cased
    clc
    adc #CHAT_LOWER_TILE - 1
@cased:
    cmp #0
.endif
.ifdef TERMINAL_SETTINGS
    beq :+
    ora #$1040
:
    sta f:$7e28cc,x
.else
    sta f:$7e28c2,x
.endif
    iny
    inx
    inx
    bra @prompt
@answer:
.ifdef TERMINAL_SETTINGS
    jsr reading_prompt
    jsr reading_mode
.endif
    stz a:$64
    lda a:$1f4e
    dec a
    asl a
    tay
.ifdef WIDE_DRAFT
    tyx
    lda f:DRAFT_IDS,x
.else
    lda a:$1f76,y
.endif
    sta a:$68
    ldx #386
@token:
    lda a:$1f46
    dec a
    asl a
    tay
    load_generated_id
    asl a
    tay
    lda display_offsets,y
    tay
    lda display_pieces,y
    and #255
.ifdef CHAT_V1
    cmp f:CHAT_TILE_LIMIT
    bcc :+
    lda f:CHAT_TILE_LIMIT
:
.endif
    sta a:$66
.ifdef CHAT_V1
    bne :+
    jmp @upload
:
.else
    beq @upload
.endif
    lda a:$68
    cmp #1
    bne @letter
    lda display_pieces+1,y
    and #255
    bne @letter
    iny
    dec a:$66
@letter:
    lda a:$66
    beq @upload
    ; Scroll only when a new character actually needs the seventeenth row.
    cpx #1410
    bcc @room
    ldx #0
@scroll:
    lda f:$7e29c0,x
    sta f:$7e2980,x
    inx
    inx
    cpx #960
    bne @scroll
    lda #0
@erase:
    sta f:$7e2980,x
    inx
    inx
    cpx #1024
    bne @erase
    inc a:$70
    ldx #1346
@room:
.ifdef CHAT_V1
    jsr chat_wrap
    bcs @more
.elseif .defined(TERMINAL_SETTINGS)
    jsr reading_wrap
.endif
    iny
    lda display_pieces,y
    and #255
.ifdef TERMINAL_SETTINGS
    ora #$0800
.endif
    sta f:$7e2800,x
    inx
    inx
    inc a:$64
    lda a:$64
    cmp #30
    bne @more
    stz a:$64
    .repeat 4
        inx
    .endrepeat
@more:
    dec a:$66
    bra @letter
@upload:
.ifdef CHAT_CAST
    ; The free writer alone generates this prefix. Relabel the four leading
    ; cells when complete. The token, CRC and KV receipts remain untouched.
    cpx #394
    bcc @raw
    lda f:$7e2982
    cmp #2
    bne @raw
    lda f:$7e2984
    cmp #CHAT_LOWER_TILE + 'o' - 'a'
    bne @raw
    lda f:$7e2986
    cmp #CHAT_LOWER_TILE + 't' - 'a'
    bne @raw
    lda f:$7e2988
    cmp #58
    bne @raw
    lda #20
    sta f:$7e2982
    lda #49
    sta f:$7e2984
    lda #19
    sta f:$7e2986
    lda #386
    sta a:$6c
@raw:
.endif
    txa
    sta f:$7e3200
    lda a:$64
    sta f:$7e3202
    lda a:$1f42
    bne @delta
    stz a:$6c
    lda #2048
    bra @size
@delta:
    lda a:$70
    beq @changed
    lda #384
    sta a:$6c
    lda #1024
    bra @size
@changed:
    txa
    sec
    sbc a:$6c
@size:
    sta a:$6e
    jsr draw_budget
.if .defined(TERMINAL_SETTINGS) .or .defined(CHAT_V1)
    jsr reading_space
.endif
    sep #$20
    .a8
@wait_visible:
    lda a:$4212
    bmi @wait_visible
@wait_blank:
    lda a:$4212
    bpl @wait_blank
.ifdef CHAT_V1
    jsr chat_reply
.endif
.ifdef TERMINAL_SETTINGS
    lda a:$1f42
    bne :+
    lda #8
    sta BG2SC
    ldx #reading_pose
    jsr rune_show
    lda #$13
    sta TM
:
.endif
    lda #$80
    sta VMAIN
    lda a:$1f42
    bne @map
    ; Tile 27 is a question mark for pieces outside the compact alphabet.
.ifdef CHAT_V1
    ; The chat editor has already installed its five-column question mark.
    lda #$e0
.else
    lda #$d8
.endif
    sta VMADD
    lda #$10
    sta VMADD+1
.ifdef CHAT_V1
    ldy #8
.else
    ldy #0
.endif
@glyph:
    lda unknown_glyph,y
    sta VMDATAL
    stz VMDATAL+1
    iny
    cpy #budget_glyph_end-unknown_glyph
    bne @glyph
@map:
    rep #$20
    .a16
    lda a:$6c
    lsr a
    sta VMADD
    sep #$20
    .a8
    lda #1
    sta a:$4300
    lda #$18
    sta a:$4301
    rep #$20
    .a16
    lda a:$6c
    clc
    adc #$2800
    sta a:$4302
    lda a:$6e
    sta a:$4305
    sep #$20
    .a8
    lda #$7e
    sta a:$4304
    rep #$20
    .a16
    lda a:$6e
    beq @meter_dma
    sep #$20
    .a8
    lda #1
    sta a:$420b
    lda a:$1f42
    beq @field
    rep #$20
    .a16
@meter_dma:
    lda #24*32+1
    sta VMADD
    lda #$2e02
    sta a:$4302
    lda #60
    sta a:$4305
    sep #$20
    .a8
    lda #1
    sta a:$420b
@field:
    ; Let a full visible field present the result before publishing done.
    ldy #1
@visible:
    lda a:$4212
    bmi @visible
@vblank:
    lda a:$4212
    bpl @vblank
    dey
    bne @visible
    rep #$20
    .a16
.if .defined(TERMINAL_SETTINGS) .or .defined(CHAT_V1)
    jsr reading_compact
.endif
    inc a:$1f42
    pld
    plb
    rtl
.endproc
; The 16 cells each show 16 positions. Each pixel column has two
; independently fillable rows, so even one new position changes the gauge.
; FULL appears once every compiled position holds a cached token.
.ifndef TERMINAL_CAPACITY
.error "TERMINAL_CAPACITY names the compiled position count"
.endif
.assert TERMINAL_CAPACITY >= 6 && TERMINAL_CAPACITY <= 256, error, "terminal capacity is 6 to 256 positions"
.proc draw_budget
    .a16
    .i16
    ldx #0
@label:
    lda budget_label,x
    sta f:$7e2e02,x
    inx
    inx
    cpx #14
    bne @label
    ldx #0
    lda a:$1f46
@cell:
    cmp #16
    bcc @tail
    sec
    sbc #16
    tay
    lda #44
    bra @put
@tail:
    clc
    adc #28
    ldy #0
@put:
    sta f:$7e2e12,x
    tya
    inx
    inx
    cpx #32
    bne @cell
    lda a:$1f46
    cmp #TERMINAL_CAPACITY
    bne @done
    ldx #0
@full:
    lda full_label,x
.ifdef CHAT_V1
    sta f:$7e2e32,x
.else
    sta f:$7e2e34,x
.endif
    inx
    inx
    cpx #8
    bne @full
@done:
    rts
.endproc
result_hint: .word 2,0,5,4,9,20
budget_label: .word 3,15,14,20,5,24,20
full_label: .word 6,21,12,12
unknown_glyph: .byte $e0,$20,$40,0,$40,0,0,0
.repeat 17,I
    .byte 0, $81, <($ff00 >> ((I+1)/2)), <($ff00 >> (I/2)), $81, 0, 0, 0
.endrepeat
budget_glyph_end:
.byte "TOKENS4SNES-DISPLAY",0
display_offsets: .res 1024,0
.ifdef CHAT_V1
; The pinned 512-piece vocabulary uses 2,615 bytes. The lowercase chat
; glyphs took 256 bytes from the earlier 5,120-byte reservation.
display_pieces: .res CHAT_PIECE_BYTES,0
.byte "CHAT-PIECES-END",0
.else
display_pieces: .res 8192,0
.endif

.ifdef CHAT_V1
; Classifier winner in A16. Record a stop and the maximum tile count for
; the final piece. $ff marks pieces with no LF; BOS/EOS emit no tiles.
.proc chat_piece_check
    .a16
    .i16
    phb
    phk
    plb
    cmp #1
    beq @special
    cmp #2
    beq @special
    tax
    lda chat_lf,x
    and #255
    sta f:CHAT_TILE_LIMIT
    cmp #255
    beq @done
    lda #3
    sta f:CHAT_STOP
    bra @done
@special:
    sta f:CHAT_STOP
    lda #0
    sta f:CHAT_TILE_LIMIT
@done:
    plb
    rtl
.endproc
.byte "TOKENS4SNES-CHAT-LF",0
chat_lf: .res 512,$ff
.byte $ff ; Guard the high byte of the final 16-bit table load.
.endif
