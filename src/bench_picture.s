; The supplied first print and the live pad editor share the byte encoder.
; Shared signed rows decide the two palette bits of each picture cell.
.p816
.smart
.include "hw.inc"
.include "ppu_init.inc"
.include "picture_size.inc"
.ifdef POSTCARD_TURN
T_MODE = $52
T_ANGLE = $54
T_EDITOR = $56
T_RENDERS = $58
T_FIRST_MODE = $5a
T_DENIED = $5c
T_PROBES = $5e
T_OAM = $64
T_LEFT = $66
T_TOP = $68
.endif
P = $20
N = $22
PREV = $24
SUM = $26
ZERO_POINT = $28
CUSTOM_TILE = $2a
DEST = $2c
LAST_PAD = $30
CURSOR = $32
LENGTH = $34
COOL = $36
FULL_N = $38
SUFFIX_POS = $3a
SUBJECT_N = $3c
RIGHT_AT = $3e
NOTE = $6a
DRAFT = $0700
FEATURES = $0400
CELLS = $0500
MAP = $0800
.segment "CODE"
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
    lda #0
    tcd
    phk
    plb
    sep #$20
    .a8
    lda #$8f
    sta INIDISP
    ppu_quiet
    stz NMITIMEN
    stz HDMAEN
    stz a:$0010
    stz a:NOTE
.ifdef POSTCARD_TURN
    stz BGMODE
    stz a:T_MODE
    stz a:T_EDITOR
    stz a:T_RENDERS
    stz a:T_FIRST_MODE
    stz a:T_DENIED
    stz a:T_PROBES
.endif
    jsr gallery_init
    ; A button held through power-on is not a press until it is released.
    ldx #$ffff
    stx a:LAST_PAD
    ldx #0
    stx a:CURSOR
@copy_prompt:
    lda prompt,x
    sta a:DRAFT,x
    beq @copied
    inx
    bra @copy_prompt
@copied:
    stx a:LENGTH
@render:
    lda #$8f
    sta INIDISP
.ifdef POSTCARD_TURN
    jsr turn_compute_allowed
    bcs :+
    rep #$20
    jmp @display
:
    .a8
    inc a:T_RENDERS
.endif
    stz a:PREV
    ldx #0
    stz a:FEATURES
@encode:
    lda a:DRAFT,x
    beq @ready
    cmp #'A'
    bcc @byte
    cmp #'Z'+1
    bcs @byte
    ora #$20
@byte:
    sta a:SUM
    lda a:PREV
.ifdef TURN_PROBE
    jsr turn_triple
.else
    asl a
    clc
    adc a:PREV
.endif
    eor a:SUM
    and #63
    sta a:FEATURES+1,x
    lda a:SUM
    sta a:PREV
    inx
    bra @encode
@ready:
    inx
    stx a:FULL_N
    rep #$20
    .a16
    jsr shape_length
    sta a:SUBJECT_N
    lda a:FULL_N
    jsr set_terms
    lda #lighting
    sta a:P
    jsr dot
    sta a:COOL
    jsr draw_subjects
@display:
    ldx #0
@clear:
    stz a:MAP,x
    inx
    inx
    cpx #2048
    bne @clear
    ldx #0
    ldy #128
@place:
    lda a:CELLS,x
    and #3
    sta a:MAP,y
    sta a:MAP+2,y
    sta a:MAP+64,y
    sta a:MAP+66,y
    iny
    iny
    iny
    iny
    inx
    txa
    and #15
    bne @next
    tya
    clc
    adc #64
    tay
@next:
    cpx #192
    bne @place
    jsr picture_controls
    sep #$20
    .a8
    ; A picture already on screen keeps its mode, tiles and font. Only the
    ; palette and map change, and both go in during one VBlank, so the next
    ; picture replaces the last without a blank frame between them.
    lda a:$0010
    beq @cold
.ifdef POSTCARD_TURN
    lda a:T_MODE
    bne @cold
.endif
@live_visible:
    lda a:$4212
    bmi @live_visible
@live_blank:
    lda a:$4212
    bpl @live_blank
    lda #1
    sta TM
    stz CGADD
    ldx #0
    lda a:COOL
    beq @live_colors
    ldx #8
@live_colors:
    lda palette,x
    sta CGDATA
    inx
    txa
    and #7
    bne @live_colors
    stz a:$0010
    jsr upload_map
    jmp @shown
@cold:
    lda #$8f
    sta INIDISP
    jsr rune_load
    stz BGMODE
.ifdef POSTCARD_TURN
    stz a:T_MODE
.endif
    stz BG1SC
    lda #1
    sta BG12NBA
    sta TM
    stz TS
    stz SETINI
    stz MOSAIC
    stz CGWSEL
    stz CGADSUB
    stz BG1HOFS
    stz BG1HOFS
    lda #$ff
    sta BG1VOFS
    stz BG1VOFS
    stz CGADD
    ldx #0
    lda a:COOL
    beq @colors
    ldx #8
@colors:
    lda palette,x
    sta CGDATA
    inx
    txa
    and #7
    bne @colors
    lda #$80
    sta VMAIN
    ldx #$1000
    stx VMADD
    ldx #0
@tiles:
    lda patterns,x
    sta VMDATAL
    inx
    lda patterns,x
    sta a:$2119
    inx
    cpx #64
    bne @tiles
    ; Original capitals follow the four color tiles.
    ldx #0
@font:
    lda font,x
    sta VMDATAL
    sta a:$2119
    inx
    inx
    cpx #432
    bne @font
    jsr upload_map
@shown:
    lda #1
    sta a:$0010
    sta NMITIMEN
.ifdef POSTCARD_TURN
    lda a:T_EDITOR
    beq @view
    stz a:T_EDITOR
    rep #$20
    .a16
    jsr paint_editor
    jmp @edit
.endif
@view:
    jsr pad_edge
    .a16
    ; A full gallery needs a second, isolated X edge. B wins any chord.
    ldy a:G_TAG
    cpy #4
    bne @normal
    bit #$8000
    beq @confirm
    stz a:G_TAG
    jmp @display
@confirm:
    cmp #$0040
    bne @view
    cpx #$0040
    bne @view
    jsr gallery_save
    jmp @display
@normal:
.ifdef POSTCARD_TURN
    bit #$0080
    beq :+
    jsr enter_turn
    jmp @display
:
.endif
    ldx a:G_MODE
    bne @browse
    bit #$0040
    beq @open
    ldx a:LAST_PAD
    cpx #$0040
    bne @view
    jsr gallery_file
    jmp @display
@open:
    bit #$4000
    beq @start_editor
    lda a:G_DATA+3
    and #255
    beq @empty_gallery
    ldx #1
    stx a:G_MODE
    stz a:G_INDEX
@load_card:
    jsr gallery_show
    jmp @display
@empty_gallery:
    lda #2
    sta a:G_TAG
    jmp @display
@browse:
    bit #$8000
    beq @older
    stz a:G_MODE
    stz a:G_TAG
    sep #$20
    .a8
    jmp @render
@older:
    .a16
    bit #$0010
    beq @newer
    lda a:G_INDEX
    inc a
    ; Read the resident count after masking the adjacent byte.
    sta a:G_KEEP
    lda a:G_DATA+3
    and #255
    cmp a:G_KEEP
    bcc @stay
    beq @stay
    inc a:G_INDEX
    bra @load_card
@newer:
    bit #$0020
    beq @stay
    ldx a:G_INDEX
    beq @stay
    dec a:G_INDEX
    bra @load_card
@start_editor:
    bit #$1000
    bne :+
@stay:
    jmp @view
:
    stz a:G_TAG
    jsr paint_editor
@edit:
    jsr pad_edge
    .a16
    bit #$1000
    beq @move
    ldx a:LENGTH
    beq @empty_note
    sep #$20
    .a8
    jmp @render
@move:
    .a16
    bit #$2000
    beq @erase
    ldx #0
    stx a:LENGTH
    stz a:DRAFT
    bra @refresh
@erase:
    bit #$8000
    beq @append
    ldx a:LENGTH
    beq @empty_note
    dex
    stx a:LENGTH
    sep #$20
    .a8
    stz a:DRAFT,x
    rep #$20
    .a16
    bra @refresh
@append:
    bit #$0080
    beq @side
    ldx a:LENGTH
    cpx #64
    bcs @edit
    ldy a:CURSOR
    sep #$20
    .a8
    lda alphabet,y
    sta a:DRAFT,x
    inx
    stz a:DRAFT,x
    rep #$20
    .a16
    stx a:LENGTH
    bra @refresh
@side:
    ldx a:CURSOR
    bit #$0100
    beq @left
    inx
    cpx #27
    bcc @cursor
    ldx #0
    bra @cursor
@left:
    bit #$0200
    beq @edit
    dex
    bpl @cursor
    ldx #26
@cursor:
    stx a:CURSOR
@refresh:
    jsr paint_editor
    jmp @edit
@empty_note:
    .a16
    ; Start or B on an empty caption explains why nothing happened.
    lda #1
    sta a:NOTE
    jsr paint_editor
    stz a:NOTE
    jmp @edit
.endproc

.proc paint_editor
    .a16
    .i16
    ldx #0
@clear:
    stz a:MAP,x
    inx
    inx
    cpx #2048
    bne @clear
    ldx #0
@labels:
    lda labels,x
    tay
    beq @draft
    inx
    inx
@letter:
    lda labels,x
    inx
    and #255
    beq @labels
    jsr put_letter
    bra @letter
@draft:
    ; The caption wraps at 28 letters inside the safe columns 2 to 29.
    ldx #0
    ldy #10*64+4
@text:
    cpx a:LENGTH
    bcs @cursor
    cpx #28
    bne :+
    ldy #11*64+4
:
    cpx #56
    bne :+
    ldy #12*64+4
:
    lda a:DRAFT,x
    and #255
    jsr put_letter
    inx
    bra @text
@cursor:
    ldx a:CURSOR
    ldy #15*64+20
    lda alphabet,x
    and #255
    cmp #32
    bne @selected
    ldx #0
@space:
    lda space_name,x
    and #255
    beq @present
    jsr put_letter
    inx
    bra @space
@selected:
    jsr put_letter
@present:
    lda a:NOTE
    and #255
    beq @upload
    ldx #empty_note
    ldy #24*64+4
    jsr gallery_text
@upload:
    sep #$20
    .a8
    jsr upload_map
    ldx #rune_ready
    lda a:LENGTH
    beq :+
    ldx #rune_read
    and #1
    beq :+
    ldx #rune_ink
:
    jsr rune_show
    rep #$20
    .a16
    rts
.endproc

.proc put_letter
    .a16
    ora #$20
    cmp #'a'
    bcc @blank
    cmp #'z'+1
    bcs @blank
    sec
    sbc #'a'-5
    bra @write
@blank:
    lda #4
@write:
    sta a:MAP,y
    iny
    iny
    rts
.endproc

.proc predict_cells
    .a16
    .i16
    jsr set_terms
.ifdef ORDERED_SHAPE
    jsr toggle_second_half
.endif
    lda #weights
    sta a:P
    stz a:DEST
@predict:
    jsr dot
    ldx a:DEST
    sep #$20
    .a8
    sta a:$0600,x
    rep #$20
    .a16
    inc a:DEST
    lda a:DEST
    cmp #PICTURE_ROWS
    bne @predict
    ldx #0
    stz a:DEST
@cell:
    lda slots,x
    and #255
    tay
    lda a:$0600,y
    and #1
    sta a:CUSTOM_TILE
    inx
    lda slots,x
    and #255
    tay
    lda a:$0600,y
    and #1
    asl a
    ora a:CUSTOM_TILE
    ldy a:DEST
    sep #$20
    .a8
    sta a:CELLS,y
    rep #$20
    .a16
    inc a:DEST
    inx
    cpx #384
    bne @cell
.ifdef ORDERED_SHAPE
    ; Restore the original encoded bytes for the second panel and lighting.
    jmp toggle_second_half
.else
    rts
.endif
.endproc

.ifdef ORDERED_SHAPE
.proc toggle_second_half
    .a16
    .i16
    lda a:N
    lsr a
    inc a
    tax
    sep #$20
    .a8
@term:
    cpx a:N
    bcs @done
    lda a:FEATURES,x
    eor #32
    sta a:FEATURES,x
    inx
    bra @term
@done:
    rep #$20
    .a16
    rts
.endproc
.endif
.include "rune.inc"
.include "picture_pair.inc"
.include "pad_map.inc"
.include "picture_gallery.inc"
.ifdef POSTCARD_TURN
.include "picture_turn.inc"
.endif
alphabet: .byte "ABCDEFGHIJKLMNOPQRSTUVWXYZ "
space_name: .asciiz "SPACE"
empty_note: .asciiz "THE CAPTION IS EMPTY"
labels:
    .word 4*64+4
    .asciiz "POSTCARD HARBOR"
    .word 8*64+4
    .asciiz "YOUR PROMPT"
    .word 15*64+4
    .asciiz "LETTER"
    .word 18*64+4
    .asciiz "LEFT RIGHT   CHOOSE LETTER"
    .word 20*64+4
    .asciiz "A WRITE   B ERASE"
    .word 22*64+4
    .asciiz "SELECT CLEAR   START PRINT"
    .word 0
; Return the number of subject features, including the intercept. A terminal
; lighting phrase can change the inks while the shape keeps its subject.
.proc shape_length
    .a16
    .i16
    ldx #0
@record:
    lda light_suffixes,x
    and #255
    beq @full
    sta a:SUM
    inx
    stx a:SUFFIX_POS
    lda a:LENGTH
    sec
    sbc a:SUM
    beq @skip
    bcc @skip
    tay
@byte:
    lda a:DRAFT,y
    and #255
    cmp #'A'
    bcc @compare
    cmp #'Z'+1
    bcs @compare
    ora #$20
@compare:
    sep #$20
    .a8
    cmp light_suffixes,x
    rep #$20
    .a16
    bne @skip
    iny
    inx
    cpy a:LENGTH
    bne @byte
    lda a:FULL_N
    sec
    sbc a:SUM
    rts
@skip:
    lda a:SUFFIX_POS
    clc
    adc a:SUM
    tax
    bra @record
@full:
    lda a:FULL_N
    rts
.endproc

.proc set_terms
    .a16
    sta a:N
    xba
    lsr a
    sta a:ZERO_POINT
    rts
.endproc

light_suffixes: emit_light_suffixes
.proc dot
    .a16
    .i16
    stz a:SUM
    ldx #0
@term:
    lda a:FEATURES,x
    and #63
    tay
    lda (P),y
    and #255
    clc
    adc a:SUM
    sta a:SUM
    inx
    cpx a:N
    bne @term
    lda a:P
    clc
    adc #64
    sta a:P
    lda a:SUM
    cmp a:ZERO_POINT
    lda #0
    rol a
    rts
.endproc
rti_stub: rti
palette: .word $571c,$3e5b,$35ac,$18c7
.word $732c,$6627,$48e5,$2463
patterns:
.repeat 4,C
    .repeat 8
        .byte (C & 1)*255, (C >> 1)*255
    .endrepeat
.endrepeat
.byte "TOKENS4SNES-PICTURE",0
prompt: .res 65
slots: .res 384
weights: .res PICTURE_ROWS*64
lighting: .res 64
font: .res 432
.byte 0
.segment "SAVE_LAYOUT"
.byte "T4SR",1,1
.faraddr G_BASE
.word G_PAGE_BYTES,1+G_BYTES+2
.byte 2
.segment "HEADER"
.byte "POSTCARD HARBOR      "
.byte $20,2,5,1,1,0,0
.word 0,0
.segment "VECTORS"
.word 0,0,rti_stub,rti_stub,rti_stub,rti_stub,0,rti_stub
.word 0,0,rti_stub,0,rti_stub,rti_stub,reset,rti_stub
