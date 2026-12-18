; Low Water Village. A year at the tide gate.
; BG1 carries a continuous 512-pixel shoreline. BG3 holds the ledger.
.p816
.smart
.include "hw.inc"
.include "ppu_init.inc"

path     = $20    ; root bit 1 followed by up to four choices, newest low
epoch    = $21
place    = $22    ; dock, bakery, gate, garden, inn
proposal = $23    ; 0 none, 1 closed, 2 open, 3 new year
scene    = $24    ; 0 undecided, 1 garden, 2 ferry
ready    = $25
scroll   = $26
goal     = $28
last     = $2a
edge     = $2c
crc      = $2e
slot     = $30
dirty    = $32
source   = $34
ink      = $36
history_ptr = $38
record   = $40
map      = $1000
ledger   = $700100
stride   = 16
extent   = 8

.segment "SAVE_LAYOUT"
.byte "T4SR",1,10
.faraddr ledger
.word stride, extent
.byte 2

.segment "CODE"
.proc checksum
    .a8
    .i16
    rep #$20
    lda #$ffff
    ldx #0
@byte:
    sep #$20
    xba
    eor record,x
    xba
    rep #$20
    ldy #8
@bit:
    asl
    bcc :+
    eor #$1021
:
    dey
    bne @bit
    inx
    cpx #5
    bne @byte
    sta crc
    sep #$20
    rts
.endproc

.proc mount
    .a8
    .i16
    ldx slot
    ldy #0
@load:
    lda f:ledger,x
    sta a:record,y
    inx
    iny
    cpy #extent
    bne @load
    lda record+7
    cmp #$a5
    bne @done
    lda record
    cmp #'L'
    bne @done
    lda record+1
    cmp #'W'
    bne @done
    lda record+2
    cmp #1
    bne @done
    lda record+4
    beq @done
    cmp #32
    bcs @done
    lda record+3
    and #1
    beq @even
    lda slot
    bne @done
    bra @check
@even:
    lda slot
    beq @done
@check:
    jsr checksum
    ldx crc
    cpx record+5
    bne @done
    lda ready
    beq @take
    lda record+3
    sec
    sbc epoch
    bmi @done
@take:
    lda record+3
    sta epoch
    lda record+4
    sta path
    inc ready
@done:
    rts
.endproc

.macro put_byte off, n
    sta f:ledger+off,x
.ifdef TRACE_STORES
    lda f:ledger+off,x
    sta a:$301+(n)*2
    txa
    clc
    adc #off
    sta a:$300+(n)*2
.endif
.endmacro

.proc file
    .a8
    .i16
    lda #'L'
    sta record
    lda #'W'
    sta record+1
    lda #1
    sta record+2
    inc epoch
    lda epoch
    sta record+3
    lda path
    sta record+4
    jsr checksum
    ldx crc
    stx record+5
    lda #$a5
    sta record+7
    ldx #0
    lda epoch
    and #1
    bne :+
    ldx #stride
:
    lda #0
    put_byte 7, 0
    .repeat ::extent, j
        lda record+j
        put_byte j, j+1
    .endrepeat
    rts
.endproc

; Lines in ROM use printable ASCII. The generated 2bpp font has matching IDs.
.proc line
    .a8
    .i16
    ldy #0
@more:
    lda (source),y
    beq @done
    sta a:map,x
    lda ink
    sta a:map+1,x
    inx
    inx
    iny
    cpy #28
    bne @more
@done:
    rts
.endproc

.macro print_line label, row
    ldx #label
    stx source
    ldx #row*64+4
    jsr line
.endmacro

.proc draw
    .a8
    .i16
    ldx #0
    rep #$20
@wipe:
    stz a:map,x
    inx
    inx
    cpx #1792
    bne @wipe
    sep #$20
    stz scene
    lda path
    cmp #1
    beq :+
    and #1
    inc
    sta scene
:
    lda #$1c
    sta ink
    rep #$20
    lda path
    and #$ff
    xba
    lsr
    sta source
    lsr
    clc
    adc source
    lsr
    clc
    adc #history
    sta source
    sta history_ptr
    sep #$20
    ldx #68
    jsr line
    lda #$18
    sta ink
    rep #$20
    lda source
    clc
    adc #32
    sta source
    sep #$20
    ldx #196
    jsr line
    lda #$1c
    sta ink
    rep #$20
    lda place
    and #$ff
    asl
    tax
    lda names,x
    sta source
    sep #$20
    ldx #16*64+4
    jsr line
    lda #$18
    sta ink
    lda scene
    asl
    asl
    clc
    adc scene
    adc place
    rep #$20
    and #$ff
    asl
    asl
    tax
    phx
    lda dialogue,x
    sta source
    sep #$20
    ldx #18*64+4
    jsr line
    plx
    rep #$20
    lda dialogue+2,x
    sta source
    sep #$20
    lda place
    cmp #4
    bne @second
    rep #$20
    lda history_ptr
    clc
    adc #64
    sta source
    sep #$20
@second:
    ldx #20*64+4
    jsr line
    lda #$1c
    sta ink
    lda proposal
    beq @walk
    cmp #3
    beq @new
    cmp #1
    beq @shut
    print_line sail, 23
    bra @confirm
@shut:
    print_line plant, 23
    bra @confirm
@new:
    print_line erase, 23
@confirm:
    print_line confirm, 25
    bra @done
@walk:
    print_line walk, 25
    lda place
    cmp #2
    beq @gate
    print_line visit, 23
    bra @done
@gate:
    lda path
    cmp #16
    bcs @end
    print_line choice, 23
    bra @done
@end:
    print_line again, 23
@done:
    inc dirty
    rts
.endproc

.proc controls
    .a8
    .i16
    rep #$20
    lda last
    eor #$ffff
    and $4218
    sta edge
    lda $4218
    sta last
    ldx goal
    cpx scroll
    beq @still
    lda scroll
    bcc @west
    clc
    adc #4
    bra @move
@west:
    sec
    sbc #4
@move:
    sta scroll
    sep #$20
    rts
@still:
    sep #$20
    lda proposal
    beq @free
    lda edge+1
    and #$40
    bne @cancel
    lda edge
    and #$40
    beq @idle
    lda proposal
    cmp #3
    beq @restart
    dec
    asl path
    ora path
    sta path
    bra @save
@restart:
    lda #1
    sta path
@save:
    jsr file
@cancel:
    stz proposal
    jmp draw
@free:
    lda edge+1
    and #2
    bne @left
    lda edge+1
    and #1
    bne @right
    lda place
    cmp #2
    bne @idle
    lda path
    cmp #16
    bcs @finished
    lda edge
    and #$80
    bne @open
    lda edge+1
    and #$80
    beq @idle
    lda #1
    bra @ask
@open:
    lda #2
    bra @ask
@finished:
    lda edge+1
    and #$10
    beq @idle
    lda #3
@ask:
    sta proposal
    jmp draw
@left:
    lda place
    beq @idle
    dec place
    bra @pan
@right:
    lda place
    cmp #4
    beq @idle
    inc place
@pan:
    rep #$20
    lda place
    and #$ff
    xba
    lsr
    lsr
    sta goal
    sep #$20
    jmp draw
@idle:
    rts
.endproc

.macro upload src, length, dest
    ldx #dest
    stx $2116
    ldx #src
    stx $4302
    ldx #length
    stx $4305
    lda #1
    sta $420b
.endmacro

.proc reset
    .a8
    .i8
    sei
    clc
    xce
    cld
    rep #$30
    ldx #$1fff
    txs
    lda #0
    tcd
    phk
    plb
    sep #$20
    lda #$80
    sta INIDISP
    ppu_quiet
    stz NMITIMEN
    stz HDMAEN
    ldx #$4f
@clear:
    stz $00,x
    dex
    bpl @clear
    inc path
    jsr mount
    lda #stride
    sta slot
    jsr mount
    lda #2
    sta place
    lda #128
    sta scroll
    sta goal
    lda #$09
    sta BGMODE
    stz $210b
    lda #4
    sta $210c
    lda #$38
    sta BG3SC
    stz BG3HOFS
    stz BG3HOFS
    lda #$ff
    sta BG3VOFS
    stz BG3VOFS
    sta BG1VOFS
    stz BG1VOFS
    stz $2121
    ldx #0
@palette:
    lda colors,x
    sta $2122
    inx
    cpx #64
    bne @palette
    ldx #$1801
    stx $4300
    stz $4304
    lda #$80
    sta $2115
    ; The six panorama screens cover ten rows each. Blank unused rows
    ; before loading art so random VRAM cannot show through the HUD.
    lda #$09
    sta $4300
    ldx #$4800
    stx $2116
    ldx #blank
    stx $4302
    ldx #$4000
    stx $4305
    lda #1
    sta $420b
    sta $4300
    upload patterns, TILE_BYTES, $0000
    upload glyphs, 1536, $4000
    .repeat 3, i
        .repeat 2, j
            upload coast+(2*i+j)*640, 640, $48a0+i*$800+j*$400
        .endrepeat
    .endrepeat
    lda #5
    sta TM
    stz TS
    jsr draw
    lda #1
    sta NMITIMEN
frame_loop:
    vblank_edge
    lda scroll
    sta BG1HOFS
    lda scroll+1
    sta BG1HOFS
    lda dirty
    beq @pad
    stz dirty
    lda scene
    asl
    asl
    asl
    ; Horizontal screen pairs start at $4800, $5000 and $5800 words.
    clc
    adc #$49
    sta BG1SC
    upload map, 1792, $3800
    lda #15
    sta INIDISP
@pad:
    lda $4212
    and #1
    bne @pad
    jsr controls
    jmp frame_loop
.endproc

rti_stub: rti
blank: .byte 0
names: .addr dock, bakery, gate, garden, inn
dock:   .asciiz "WEST DOCK     THE FERRYMAN"
bakery: .asciiz "OVEN QUAY     THE BAKER"
gate:   .asciiz "TIDE GATE     THE KEEPER"
garden: .asciiz "SEED BEDS     THE GARDENER"
inn:    .asciiz "THE INN       THE LANDLADY"
walk:   .asciiz "LEFT AND RIGHT   WALK"
visit:  .asciiz "CHOOSE AT THE TIDE GATE"
choice: .asciiz "A  OPEN GATE    B  CLOSE IT"
again:  .asciiz "START   PLAN A NEW YEAR"
sail:   .asciiz "OPEN    SALT IN THE BEDS"
plant:  .asciiz "CLOSE   THE BOAT WILL GROUND"
erase:  .asciiz "REPLACE THIS YEAR OF NOTES"
confirm:.asciiz "X  FILE CHOICE    Y  CANCEL"

dialogue:
    .addr d0,d1,b0,b1,g0,g1,s0,s1,i0,i0
    .addr d2,d3,b2,b3,g2,g3,s2,s3,i1,i1
    .addr d4,d5,b4,b5,g4,g5,s4,s5,i2,i2
d0: .asciiz "MY SON IS ON THE FAR SHORE"
d1: .asciiz "I NEED A LITTLE MORE WATER"
d2: .asciiz "WE SAT ON THE MUD ALL NIGHT"
d3: .asciiz "I COULD SEE HIS LAMP"
d4: .asciiz "WE GOT ACROSS BEFORE DARK"
d5: .asciiz "HE BROUGHT HIS FIDDLE HOME"
b0: .asciiz "THE FLOUR IS ON THE BOAT"
b1: .asciiz "I HAVE ONE SACK LEFT"
b2: .asciiz "I MADE THIN CAKES TODAY"
b3: .asciiz "TRY ONE WITH THE NEW BEANS"
b4: .asciiz "THE FLOUR CAME IN AT DAWN"
b5: .asciiz "A LOAF FOR EVERY WINDOW"
g0: .asciiz "OPEN AND THE FERRY FLOATS"
g1: .asciiz "CLOSE TO KEEP THE SOIL SWEET"
g2: .asciiz "THE LOCK HELD BACK THE SEA"
g3: .asciiz "THE BOAT LIES IN THE SILT"
g4: .asciiz "THE BOAT CLEARED THE BAR"
g5: .asciiz "SALT GLITTERS ON THE BEDS"
s0: .asciiz "I SAVED THESE BEANS FOR YOU"
s1: .asciiz "ONE SALT TIDE WILL RUIN THEM"
s2: .asciiz "THE FIRST SHOOT IS THROUGH"
s3: .asciiz "WE CAN SHARE THE SEED NOW"
s4: .asciiz "WHITE CRUST ON EVERY LEAF"
s5: .asciiz "I CAN STILL SAVE THE POTS"
i0: .asciiz "BOTH TABLES ARE WAITING"
i1: .asciiz "THE GARDENER SENT BEANS"
i2: .asciiz "THE FERRYMAN PLAYS TONIGHT"

.byte "LOW-WATER-ART",0
colors: .res 64
patterns: .res TILE_BYTES
glyphs: .res 1536
coast: .res 3840
history: .res 32*96

.segment "HEADER"
.byte "LOW WATER VILLAGE    "
.byte $20,2,5,1,1,0,0
.word 0,0
.segment "VECTORS"
.word 0,0,rti_stub,rti_stub,rti_stub,rti_stub,0,rti_stub
.word 0,0,rti_stub,0,rti_stub,rti_stub,reset,rti_stub
