; Chat only. BG1 holds the mutable text. BG2 uses four maps with shared
; 2bpp tiles. Each map has 28 offsets to runs of (length, tile word).
CHAT_EDIT_MAP = $08
CHAT_READ_MAP = $0c
CHAT_REPLY_MAP = $30
CHAT_LONG_MAP = $34
.proc chat_load
    .a8
    .i16
    jsr rune_load
    lda #$21
    sta BG12NBA
    stz BG2HOFS
    stz BG2HOFS
    lda #$ff
    sta BG2VOFS
    sta BG2VOFS
    lda #32
    sta CGADD
    ldx #0
@palette:
    lda chat_art,x
    sta CGDATA
    inx
    cpx #64
    bne @palette
    ldx #$2000
    stx VMADD
    ldx #$1801
    stx a:$4300
    ; First pointer is the offset of the map directory, including itself.
    ldx chat_art+64
    dex
    dex
    stx a:$4305
    ldx #chat_art+66
    stx a:$4302
    lda #1
    sta a:$420b
    rep #$20
    .a16
    ldy #0
    ldx #0
@page:
    lda bases,x
    sta VMADD
    phx
    ldx #28
@row:
    phx
    tya
    clc
    adc chat_art+64
    tax
    lda chat_art+64,x
    tax
    phy
@run:
    lda chat_art+64,x
    and #255
    beq @next
    tay
    lda chat_art+65,x
@repeat:
    sta VMDATAL
    dey
    bne @repeat
    inx
    inx
    inx
    bra @run
@next:
    ply
    iny
    iny
    plx
    dex
    bne @row
    plx
    cpy #224
    beq @done
    inx
    inx
    bra @page
@done:
    sep #$20
    .a8
    lda #CHAT_EDIT_MAP
    sta BG2SC
    ldx #rune_ready
    jmp rune_show
; Each pair is VMADDL (zero) and VMADDH (the aligned BG2SC page).
bases: .byte 0, CHAT_EDIT_MAP, 0, CHAT_READ_MAP, 0, CHAT_REPLY_MAP, 0, CHAT_LONG_MAP
.endproc

.proc chat_wait
    .a8
    .i16
    lda #CHAT_READ_MAP
    sta BG2SC
    lda f:PROGRESS_COUNT
    and #1
    beq @read
    ldx #rune_ink
    bra @send
@read:
    ldx #rune_read
@send:
    jsr rune_show
    lda #$13
    sta TM
    rts
.endproc

.proc chat_reply
    .a8
    .i16
    lda a:$1f42
    bne @choose
    ldx #portrait
    jsr rune_show
    lda #$13
    sta TM
@choose:
    ; Four spaced lines fit above the mountains. Switch before the fifth.
    rep #$20
    .a16
    lda f:$7e3200
    cmp #642
    sep #$20
    .a8
    lda #CHAT_REPLY_MAP
    bcc :+
    lda #CHAT_LONG_MAP
:
    sta BG2SC
    rts
portrait: rune_pose 8, 232, 184
.endproc

.proc chat_headings
    .a16
    .i16
    ldx #0
@put:
    lda you,x
    sta f:$7e2882,x
    lda reply,x
    sta f:$7e2942,x
    inx
    inx
    cpx #10
    bne @put
    rts
you:   .word $419, $40f, $415, 0, 0
reply: .word $412, $405, $410, $40c, $419
.endproc

.byte "CHAT-DESK",0
chat_art: .res 4096

.ifdef CHAT_DISPLAY_REPLAY
.ifdef PILOT_AUTHORED
; Exact draft lookup for the standalone development control. Each of five
; 32-byte records holds a terminated draft and a display piece ID at byte 31.
.proc chat_replay
    rep #$30
    .a16
    .i16
    ldy #0
@row:
    ldx #0
    sep #$20
    .a8
@byte:
    lda f:CHAT_DRAFT,x
    cmp records,y
    bne @next
    cmp #0
    beq @match
    inx
    iny
    bra @byte
@next:
    rep #$20
    .a16
    tya
    and #$ffe0
    clc
    adc #32
    tay
    cpy #160
    bcc @row
    lda #8
    bra @show
@match:
    rep #$20
    .a16
    tya
    ora #31
    tay
    lda records,y
    and #255
@show:
    sta f:$7e3000
    lda #1
    sta a:$1f4e
    sta a:$1f46
    sta f:DRAFT_IDS
    lda #255
    sta f:CHAT_TILE_LIMIT
    jsl show_result
@hold:
    bra @hold
    .byte "PILOT-ANSWERS",0
records:
    .res 160
.endproc
.else
; Display test only. The cartridge build never includes a recorded answer.
.proc chat_replay
    rep #$30
    .a16
    .i16
    lda #1
    sta a:$1f4e
    ldx #10
    jsr pause
    lda #28
    sta a:$1f46
    lda #255
    sta f:CHAT_TILE_LIMIT
    lda #3
    sta f:$7e3036
    jsl show_result
    inc a:$1f46
    lda #4
    sta f:$7e3038
    jsl show_result
    inc a:$1f46
    lda #5
    sta f:$7e303a
    jsl show_result
    ldx #32
    jsr pause
    lda #6
    sta f:$7e303c
    sta f:$7e303e
    inc a:$1f46
    jsl show_result
    inc a:$1f46
    jsl show_result
@hold:
    bra @hold
pause:
    lda a:$4212
    and #$80
    bne pause
@blank:
    lda a:$4212
    and #$80
    beq @blank
    dex
    bne pause
    rts
.endproc
.endif
.endif

; A space after a full row supplies a delimiter without using a cell.
; Keep it across pieces so the next glyph cannot pull a complete word
; down from the previous line. Return carry set to consume the space.
CHAT_BREAK = $7e3238
.proc chat_wrap
    .a16
    .i16
    lda f:CHAT_BREAK
    beq @test
    lda #0
    sta f:CHAT_BREAK
    clc
    rts
@test:
    cpx #386
    beq @keep
    lda a:$64
    bne @keep
    lda display_pieces+1,y
    and #255
    bne @wrap
    lda #1
    sta f:CHAT_BREAK
    iny
    sec
    rts
@wrap:
    jsr reading_wrap
@keep:
    clc
    rts
.endproc
