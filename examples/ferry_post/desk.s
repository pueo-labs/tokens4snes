.p816
.smart
.include "hw.inc"
.include "ppu_init.inc"
.segment "CODE"
.ifdef NIGHT_ONLY
reset:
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
    lda #$80
    sta INIDISP
    stz NMITIMEN
    stz HDMAEN
    rep #$20
    .a16
    jmp waltz
.endif
; Fixed bank-15 entry points. Preserve the inference caller's data bank and D.
    jmp new_card
    jmp return_card
    jmp amend
    jmp filed
    jmp dock
.ifdef FERRY_LONG
    jmp reply
.endif

PAGE = $7e3740
REJECTED = $7e3742
TARGET = $7e3744
SHEET = $7e3746
COLUMNS = $7e3748
; VRAM word address of the current radio copy row.
LETTER = $7e374a
WORD_INDEX = $7e374c
; The bank-zero VBlank handler advances this byte while the ferry is at sea.
TICK = $7e3756
LONG_IDS = $7e3000
LIVE_IDS = $7e1f50
SAVE = $700000

.macro enter
    phb
    phk
    plb
    rep #$30
    .a16
    .i16
.endmacro
.macro leave
    rep #$30
    .a16
    .i16
    plb
    rtl
.endmacro

; Poll fresh presses. Page transitions require complete release first.
.proc press
    .a16
    .i16
@release:
    jsr sample_pad
    bne @release
@down:
    jsr sample_pad
    beq @down
    rts
.endproc

.proc sample_pad
    sep #$20
    .a8
@visible:
    lda a:$4212
    bmi @visible
@blank:
    lda a:$4212
    bpl @blank
@reading:
    lda a:$4212
    bpl @visible
    and #1
    beq @reading
@ready:
    lda a:$4212
    and #1
    bne @ready
    rep #$20
    .a16
    lda a:$4218
    rts
.endproc

.proc new_card
    enter
    lda #0
    sta f:REJECTED
    lda #1
    sta f:TARGET
    lda #0
    jsr show
@take:
    jsr press
    bit #$0080
    beq @take
    lda #1
    jsr show
    leave
.endproc

.proc return_card
    enter
    lda #0
    sta f:REJECTED
    lda f:SAVE+48
    and #$ff
    sta f:TARGET
    lda f:SAVE+52
    cmp #$d17e
    bne @choose
    lda f:SAVE+54
    cmp f:SAVE+46
    bne @choose
    jmp delivered
@choose:
    lda #4
    jsr show
@key:
    jsr press
    bit #$8000
    bne @back
    bit #$1000
    beq @key
    lda #5
    jsr show
    leave
@back:
    lda #9
    jsr show
@again:
    jsr press
    bit #$1000
    beq @again
    bra @choose
.endproc

.proc amend
    enter
    lda #2
    jsr show
@ack:
    jsr press
    bit #$0080
    beq @ack
    lda #2
    sta f:TARGET
    leave
.endproc

.proc filed
    enter
    lda #3
    jsr show
@wait:
    jsr press
    bit #$1000
    beq @wait
    lda #5
    jsr show
    leave
.endproc

.proc dock
    enter
@choose:
    lda #6
    jsr show
@key:
    jsr press
    bit #$0040
    bne @west
    bit #$0080
    beq @key
    lda f:TARGET
    cmp #2
    bne @west
    lda f:SAVE+46
    sta f:SAVE+54
    lda #$d17e
    sta f:SAVE+52
    jmp delivered
@west:
    lda f:REJECTED
    inc a
    sta f:REJECTED
    lda #7
    jsr show
@back:
    jsr press
    bit #$8000
    beq @back
    bra @choose
.endproc

.ifdef FERRY_LONG
; Preserve the native sampled winner and the other row in its top-two pair.
; Both controls consume the same single native LFSR draw.
.proc reply
    enter
    lda f:$7e1c00
    sta f:$7e3750
    asl a
    cmp f:$7e1c04
    bne @other_is_best
    lda f:$7e1c08
    bra @other
@other_is_best:
    lda f:$7e1c04
@other:
    lsr a
    sta f:$7e3752
    lda #10
    jsr show
@key:
    jsr press
    bit #$0040
    bne @switch
    bit #$0080
    beq @key
    lda f:$7e3750
    bra @send
@switch:
    lda f:$7e3752
@send:
    sta f:$7e1c00
    sta f:$7e3754
    lda #5
    jsr show
    leave
.endproc
.endif

delivered:
    lda #8
    jsr show
@end:
    jsr press
    cmp #$1000
    bne @end
    jmp waltz

.include "waltz.inc"
.include "moon.inc"

; All rows are rendered from native text, independent of model choices.
; The cropped 256 by 224 display has 32 columns, with a two-column margin.
.proc show
    .a16
    .i16
    sta f:SHEET
    sep #$20
    .a8
    lda #$80
    sta INIDISP
    ppu_quiet
    stz HDMAEN
    stz TS
    lda #1
    sta NMITIMEN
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
@color:
    lda a:palette,x
    sta CGDATA
    inx
    cpx #32
    bne @color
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
.ifdef NIGHT_ONLY
    lda #$80
.else
    lda #$8f
.endif
    sta a:$4304
    ldx #TILE_BYTES
    stx a:$4305
    lda #1
    sta a:$420b
    ldx #0
    stx VMADD
    lda f:SHEET
    cmp #11
    bcc :+
    cmp #22
    bcs @night
    cmp #19
    bcc @night
    rep #$20
    .a16
    lda f:SHEET
    sec
    sbc #19
    asl
    tax
    lda a:finales,x
    tax
    sep #$20
    .a8
    stx a:$4302
    ldx #896
    stx a:$4305
    lda #1
    sta a:$420b
    ldx #night_map+896
    stx a:$4302
    ldx #1152
    bra @upload
@night:
    ldx #night_map
    bra @map
:
    ldx #backdrop
@map:
    stx a:$4302
    ldx #2048
@upload:
    lda #1
    stx a:$4305
    sta a:$420b

    rep #$20
    .a16
    lda f:SHEET
    asl a
    tax
    lda a:sheets,x
    tax
    ldy #14*32+2
@line:
    sty VMADD
@character:
    lda a:0,x
    and #$ff
    beq @newline
    jsr glyph
    inx
    bra @character
@newline:
    inx
    tya
    clc
    adc #64
    tay
    lda a:0,x
    and #$ff
    bne @line
    lda f:SHEET
.ifdef FERRY_LONG
    cmp #10
    bne :+
    ; Each piece sits on its own row under its action, set in quotes.
    ldy #18*32+6
    sty VMADD
    lda f:$7e3750
    jsr display_piece
    ldy #22*32+6
    sty VMADD
    lda f:$7e3752
    jsr display_piece
    jmp @visible
:
.endif
    cmp #6
    bne @visible
    ; Radio copy wraps at whole words over rows 20, 22, 24 and 26.
    ldy #20*32+2
    sty VMADD
    tya
    sta f:LETTER
    lda #0
    sta f:COLUMNS
    lda #4
    sta f:WORD_INDEX
@word:
    lda f:WORD_INDEX
    jsr piece_text_at
    lda a:0,x
    and #$ff
    beq @next
    cmp #' '
    bne @piece
    lda f:COLUMNS
    beq @skip_space
    jsr word_width
    clc
    adc f:COLUMNS
    cmp #29
    bcc @piece
    jsr newline
    bcs @visible
@skip_space:
    inx
@piece:
    lda a:0,x
    and #$ff
    beq @next
    pha
    lda f:COLUMNS
    cmp #28
    bcc @room
    jsr newline
    bcc @room
    pla
    bra @visible
@room:
    pla
    jsr glyph
    lda f:COLUMNS
    inc a
    sta f:COLUMNS
    inx
    bra @piece
@next:
    lda f:WORD_INDEX
    inc a
    inc a
    sta f:WORD_INDEX
    cmp #RADIO_END
    bcc @word
@visible:
    lda f:SHEET
    cmp #23
    bcc :+
    jsr moon_art
    bra @reveal
:
    cmp #11
    bne :+
    jsr souvenir
    bra @reveal
:
    cmp #17
    bne :+
    jsr progress
:
@reveal:
    sep #$20
    .a8
    lda #$0f
    sta INIDISP
    rep #$20
    .a16
    lda f:SHEET
    inc a
    sta f:PAGE
    ; At sea the bank-zero VBlank handler walks the radio dots. Every
    ; other sheet leaves NMI off. The handler never touches a multiplier.
    cmp #2
    beq @sea
    cmp #6
    bne @still
@sea:
    sep #$20
    .a8
    lda #0
    sta f:TICK
.ifndef NIGHT_ONLY
    sta f:$7e3759
    lda #$80
    sta f:$7e3758
.endif
    lda a:$4210
    lda #$81
    sta NMITIMEN
    rep #$20
    .a16
@still:
    rts
.endproc

; The long reply shows 18 radio IDs at word offsets 4 to 38, the short one 4.
RADIO_END = 12 + 28 * .defined(FERRY_LONG)

; X points at the lettered text of the radio ID at WORD_INDEX in A.
.proc piece_text_at
    .a16
    .i16
    tax
.ifdef FERRY_LONG
    lda f:LONG_IDS,x
.else
    lda f:LIVE_IDS,x
.endif
    asl a
    tax
    lda a:pieces,x
    tax
    rts
.endproc

; Width of the word that starts at X, counting its leading space and any
; later pieces until the next piece that starts with a space.
.proc word_width
    .a16
    .i16
    phx
    ldy #0
@own:
    lda a:0,x
    and #$ff
    beq @later
    iny
    inx
    bra @own
@later:
    lda f:WORD_INDEX
@following:
    inc a
    inc a
    cmp #RADIO_END
    bcs @done
    pha
    jsr piece_text_at
    lda a:0,x
    and #$ff
    beq @empty
    cmp #' '
    beq @stop
@count:
    iny
    inx
    lda a:0,x
    and #$ff
    bne @count
@empty:
    pla
    bra @following
@stop:
    pla
@done:
    tya
    plx
    rts
.endproc

; Move to the next copy row. Carry set means the copy area is full.
.proc newline
    .a16
    .i16
    lda f:LETTER
    clc
    adc #64
    cmp #26*32+3
    bcs @full
    sta f:LETTER
    sta VMADD
    lda #0
    sta f:COLUMNS
    clc
@full:
    rts
.endproc

.ifdef FERRY_LONG
.proc display_piece
    .a16
    .i16
    asl a
    tax
    lda a:pieces,x
    tax
    lda a:0,x
    cmp #32
    bne @quoted
    ; A lone space is named rather than quoted.
    ldx #space_name
    ldy #5
    bra letters
@quoted:
    lda #'"'
    jsr glyph
    ldy #22
    jsr letters
    lda #'"'
    jmp glyph
letters:
    lda a:0,x
    and #$ff
    beq @done
    jsr glyph
    inx
    dey
    bne letters
@done:
    rts
space_name: .asciiz "SPACE"
.endproc
.endif

.proc glyph
    .a16
    cmp #'A'
    bcc @mark
    sec
    sbc #'A'-1
    sta VMDATAL
    rts
@mark:
    ; Tiles 27 and 28 follow the capitals: a quote mark and a radio dot.
    cmp #'"'
    bne @dot
    lda #QUOTE_TILE
    bra @put
@dot:
    cmp #'.'
    bne @space
    lda #DOT_TILE
    bra @put
@space:
    lda #0
@put:
    sta VMDATAL
    rts
.endproc
QUOTE_TILE = 27
DOT_TILE = 28

sheets: .word take, outbound, correction, filing, resume, sailing, choose, closed, posted, back
.ifdef FERRY_LONG
    .word choices
.else
    .word 0
.endif
    .word last_boat, nell, bo, offer, bell, drum, echo, miss, bells, suitcase, dance, bo_leads
    .word post_bag, whistle, hat, tin, cat_no, seal_no, gull_no
    .word knock, wrong_call, seal_yes, gull_yes, cat_yes, moon_show
    .word post_high, post_low, post_gap
.include "waltz_text.inc"
.ifdef FERRY_LONG
choices: .asciiz "SEND YOUR RADIO REPLY"
    .asciiz "A   SEND SAMPLED PIECE"
    .asciiz " "
    .asciiz "X   SEND OTHER PIECE"
    .byte 0
.endif
take: .asciiz "FERRY POST"
    .asciiz "WEST PIER MAIL BAG"
    .asciiz "RADIO CALL SIGN A"
    .asciiz "A   TAKE THE BAG"
    .byte 0
outbound: .asciiz "ON THE WATER"
    .asciiz "FIRST ORDER   WEST PIER"
    .asciiz "RECEIVING HARBOR RADIO"
    .asciiz "B   RETURN TO DESK"
    .byte 0
correction: .asciiz "HARBOR CORRECTION"
    .asciiz "WEST PIER IS CLOSED"
    .asciiz "DELIVER TO EAST PIER"
    .asciiz "A   FILE THE NEW ORDER"
    .byte 0
filing: .asciiz "ROUTE CARD FILED"
    .asciiz "CURRENT PIER   EAST"
    .asciiz "SAFE TO POWER OFF"
    .asciiz "START   SAIL ON"
    .byte 0
resume: .asciiz "FERRY POST"
    .asciiz "SEALED ROUTE CARD   EAST"
    .asciiz "START   RESUME MAIL RUN"
    .asciiz "B   LEAVE CARD ON FILE"
    .byte 0
sailing: .asciiz "EASTBOUND"
    .asciiz "MAIL BAG ON BOARD"
    .asciiz "RECEIVING HARBOR RADIO"
    .asciiz "B   RETURN TO DESK"
    .byte 0
choose: .asciiz "CHOOSE YOUR PIER"
    .asciiz "A   EAST      X   WEST"
    .asciiz "RADIO COPY"
    .byte 0
closed: .asciiz "WEST PIER IS CLOSED"
    .asciiz "THE MAIL BAG STAYS ABOARD"
    .asciiz "B   RETURN TO THE FERRY"
    .byte 0
posted: .asciiz "EAST PIER POST OFFICE"
    .asciiz "MAIL DELIVERED"
    .asciiz "RECEIPT ON FILE"
    .asciiz "VOYAGE COMPLETE"
    .asciiz "SAFE TO POWER OFF"
    .asciiz "START   THE LAST WALTZ"
    .byte 0
back: .asciiz "CARD LEFT ON FILE"
    .asciiz "THE MAIL BAG STAYS ABOARD"
    .asciiz "START   RETURN TO THE DESK"
    .byte 0

finales: .word final_maps, final_maps+896, final_maps+1792
.byte "FERRY-POST-ASSETS",0
palette: .res 32
backdrop: .res 2048
night_map: .res 2048
final_maps: .res 3*896
tiles: .res TILE_BYTES
pieces: .res 1024
piece_text: .res PIECE_BYTES
.assert piece_text+PIECE_BYTES <= $ffc0, lderror, "ferry artwork overlaps header"
rti_stub: rti
.segment "HEADER"
.byte "FERRY POST           "
.ifdef NIGHT_ONLY
.byte $20,2,5,1,1,$33,0
.else
.byte $20,0,5,0,1,$33,0
.endif
.word $ffff,0
.segment "VECTORS"
.ifdef NIGHT_ONLY
.word 0,0,rti_stub,rti_stub,rti_stub,rti_stub,0,rti_stub
.word 0,0,rti_stub,0,rti_stub,rti_stub,reset,rti_stub
.else
.res 32,0
.endif
