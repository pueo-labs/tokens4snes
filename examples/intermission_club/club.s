; A three-press set. The first press fixes the premise, the next delivers
; its tag, and the last chooses a callback after a readable audience beat.
.p816
.smart
.include "hw.inc"
.include "ppu_init.inc"
LAST_PAD=$30
MAP=$0800
ROOM=$40
PREMISE=$42
PHASE=$44
WAITING=$46
CHOICE=$48
HIT=$4a
AUD_TICKS=$4c
EPOCH=$4e
PAD=$50
POSE=$52
FRAME=$54
EARLY=$56
ACT_AT=$58
CUTS=$5a
DIRTY=$5c
HISTORY=$60
GEN=$64
SLOT=$66
PAGE=$68
FILED=$6a
TRACE_N=$6c
OBJ_X=$70
OBJ_Y=$72
OBJ_TILE=$74
OBJ_COLOR=$76
OBJ_ATTR=$78
.segment "CODE"
.ifdef CLUB_GAME
    jmp reset
    jmp club_done
    jmp club_cancel
    jmp live_choose
.endif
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
    ldx #OBJ_ATTR
@clear:
    stz a:0,x
    dex
    dex
    bpl @clear
    ; A button held through power-on is not a press until it is released.
    lda #$ffff
    sta a:LAST_PAD
    sep #$20
    .a8
    lda #$8f
    sta INIDISP
    ppu_quiet
    stz NMITIMEN
    stz HDMAEN
    stz TS
    jsr install_station_audio
    sta a:EPOCH
    lda #1
    sta BGMODE
    lda #$13
    sta TM
    lda #$11
    sta BG12NBA
    stz BG1SC
    lda #4
    sta BG2SC
    stz BG1HOFS
    stz BG1HOFS
    stz BG2HOFS
    stz BG2HOFS
    lda #255
    sta BG1VOFS
    stz BG1VOFS
    sta BG2VOFS
    stz BG2VOFS
    lda #2
    sta OBJSEL
    lda #$80
    sta VMAIN
    ldx #$1000
    stx VMADD
    ldx #tiles
    ldy #16896
    jsr upload
    ldx #$4000
    stx VMADD
    ldx #objects
    ldy #896
    jsr upload
    rep #$20
    .a16
.ifdef CLUB_GAME
    jsr club_wipe
.endif
    jsr read_list
    jsr change_view
    sep #$20
    .a8
    lda #1
    sta NMITIMEN
@frame:
    jsr pad_edge
    .a16
    sta a:PAD
    inc a:FRAME
    jsr flush
    jsr audience
.ifdef CLUB_GAME
    lda f:$7e3520
    cmp #2
    bne :+
    lda f:$7e3660
    cmp #2
    bcs :+
    inc a
    sta f:$7e3660
:
.endif
    lda a:PAD
    bit #$2000
    beq @act
    lda a:ROOM
    eor #1
    sta a:ROOM
    inc a:CUTS
    jsr silence
.ifndef CLUB_LEAK
    stz a:WAITING
.endif
    stz a:PHASE
    stz a:PREMISE
    stz a:CHOICE
    stz a:HIT
    stz a:EARLY
    stz a:FILED
    stz a:ACT_AT
.ifdef CLUB_GAME
    jsr club_wipe
.endif
    jsr read_list
    jsr change_view
    jmp @frame
@act:
    lda a:AUD_TICKS
    beq @pause
    dec a:AUD_TICKS
    bne @pause
    lda #0
    jsr cue
@pause:
    lda a:WAITING
    beq @keys
    dec a:WAITING
    bne @keys
    jsr captions
@keys:
.ifdef CLUB_GAME
    lda a:PAD
    bit #$4000
    beq @regular
    lda a:PHASE
    cmp #1
    bne @regular
    lda a:WAITING
    bne @regular
    jsr club_request
    jmp @frame
@regular:
.endif
    lda a:PAD
    bit #$8000
    beq @book
    jsr silence
    stz a:WAITING
    stz a:PHASE
.ifdef CLUB_GAME
    lda #0
    sta f:$7e3520
.endif
    stz a:EARLY
    stz a:FILED
    jmp @text
@book:
    bit #$0040
    beq @check_page
    jsr silence
    stz a:WAITING
    lda #4
    sta a:PHASE
    stz a:PAGE
    jmp @text
@check_page:
    lda a:PHASE
    cmp #4
    bne @playing
.ifdef CLUB_GAME
    lda a:PAD
    bit #$0010
    beq :+
    jsr club_reprise
    jmp @frame
:
.endif
    lda a:PAD
    bit #$0300
    beq @idle
    bit #$0200
    bne @back
    inc a:PAGE
    lda a:PAGE
    cmp #3
    bcs @wrap
    tax
    lda a:HISTORY,x
    and #255
    bne @paged
@wrap:
    stz a:PAGE
    bra @paged
@back:
    ; Left turns back. From the first page it wraps to the last filed set.
    ldx a:PAGE
    bne @earlier
    ldx #2
@last:
    lda a:HISTORY,x
    and #255
    bne @turned
    dex
    bne @last
    bra @turned
@earlier:
    dex
@turned:
    stx a:PAGE
@paged:
    jmp @text
@idle:
    jmp @frame
@playing:
    cmp #3
    bne @choice
    lda a:PAD
    bit #$1000
    beq @again
    lda a:FILED
    bne @idle
    jsr write_list
    inc a:FILED
    bra @text
@again:
    bit #$0080
    beq @idle
    stz a:PHASE
    stz a:FILED
    stz a:EARLY
    bra @text
@choice:
    lda a:PAD
    bit #$0300
    beq @perform
    ldx a:PHASE
    cpx #1
    beq @perform
    cpx #2
    beq @alternate
    lda a:PREMISE
    eor #1
    sta a:PREMISE
    bra @text
@alternate:
    ; The first Right picks the first callback and the first Left the second.
    lda a:CHOICE
    cmp #2
    bne :+
    lda a:PAD
    and #$0200
    beq @picked
    lda #0
:
    eor #1
@picked:
    sta a:CHOICE
@text:
    jsr captions
    jmp @frame
@perform:
    lda a:PAD
    bit #$0080
    beq @idle
    lda a:WAITING
    beq @ready
    inc a:EARLY
    bra @text
@ready:
    ; A cannot land a callback until one has been chosen. The unchanged
    ; menu is simply redrawn.
    lda a:PHASE
    cmp #2
    bne @deliver
    lda a:CHOICE
    cmp #2
    bcs @quiet
@deliver:
.ifdef CLUB_GAME
    lda a:PHASE
    bne :+
    sta f:$7e3520
    sta f:$7e352a
    sta f:$7e352c
:
.endif
    inc a:PHASE
    lda a:FRAME
    sta a:ACT_AT
    stz a:EARLY
    lda a:PHASE
    cmp #3
    beq @payoff
    lda a:ROOM
    beq :+
    lda #8
:
    clc
    adc #22
    sta a:WAITING
    lda a:PHASE
    cmp #2
    beq @offer
    stz a:AUD_TICKS
    lda a:ROOM
    inc a
    jsr cue
    jmp @text
@offer:
    ; Offer no callback initially. The player picks one from the menu.
    sta a:CHOICE
    jsr clap
    bra @text
@payoff:
    stz a:HIT
    lda a:CHOICE
    cmp a:PREMISE
    beq :+
    jsr silence
    jmp @text
:
    inc a:HIT
    lda #8
    sta a:AUD_TICKS
    lda #5
    clc
    adc a:ROOM
    jsr cue
@quiet:
    jmp @text
.endproc
.proc clap
    .a16
    ; The sound CPU finishes the tag by itself, even during a live wait.
    lda #3
    clc
    adc a:ROOM
    jmp cue
.endproc
.proc silence
    .a16
    stz a:AUD_TICKS
    lda #0
.endproc
.proc cue
    .a16
    sep #$20
    .a8
    sta a:$2141
    inc a:EPOCH
    lda a:EPOCH
    sta a:$2140
    rep #$20
    .a16
    rts
.endproc
.proc upload
    .a8
    lda #1
    sta a:$4300
    lda #$18
    sta a:$4301
    stx a:$4302
.ifdef CLUB_GAME
    ; Assets come from bank 15, except the HUD staged in the low WRAM mirror.
    lda #$8f
    sta a:$4304
.else
    stz a:$4304
.endif
    sty a:$4305
    lda #1
    sta a:$420b
    rts
.endproc
.proc change_view
    .a16
    sep #$20
    .a8
    lda #$8f
    sta INIDISP
    ldx #0
    lda a:ROOM
    beq :+
    ldx #32
:
    stz CGADD
    ldy #32
@colors:
    lda palette,x
    sta CGDATA
    inx
    dey
    bne @colors
    lda #128
    sta CGADD
    ldx #0
    lda a:ROOM
    beq @sprite
    ldx #32
@sprite:
    lda palette,x
    sta CGDATA
    inx
    txa
    and #31
    bne @sprite
    ; Alternate audience clothes share the same shapes and skin tones.
    ldx #64
    lda a:ROOM
    beq :+
    ldx #96
:
    ldy #32
@jackets:
    lda palette,x
    sta CGDATA
    inx
    dey
    bne @jackets
    lda #$80
    sta VMAIN
    ldx #0
    stx VMADD
.ifdef CLUB_GAME
    ; Four 19-row stage maps share implicit zero tails. Blank both 32-row
    ; VRAM maps before the two packed copies, including unused HUD cells.
    lda #9
    sta a:$4300
    lda #$18
    sta a:$4301
    ldx #stage_zero
    stx a:$4302
    lda #$8f
    sta a:$4304
    ldy #4096
    sty a:$4305
    lda #1
    sta a:$420b
    ldx #0
    stx VMADD
    ldx #backdrop
    lda a:ROOM
    beq :+
    ldx #backdrop+2432
:
    phx
    ldy #1216
    jsr upload
    ldx #$0400
    stx VMADD
    rep #$20
    .a16
    pla
    clc
    adc #1216
    tax
    sep #$20
    .a8
    ldy #1216
    jsr upload
.else
    ldx #backdrop
    lda a:ROOM
    beq :+
    ldx #backdrop+4096
:
    ldy #4096
    jsr upload
.endif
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
    stz OAMADDL
    lda #1
    sta OAMADDH
    ldx #4
@sizes:
    lda #$aa
    sta a:$2104
    dex
    bne @sizes
    ldx #28
@clear:
    stz a:$2104
    dex
    bne @clear
    rep #$20
    .a16
    jsr captions
    jsr flush
    jsr audience
    sep #$20
    .a8
    lda #15
    sta INIDISP
    rep #$20
    .a16
    rts
.endproc
.proc flush
    .a16
    lda a:DIRTY
    beq @done
    stz a:DIRTY
    sep #$20
    .a8
    lda #$80
    sta VMAIN
    ldx #19*32
    stx VMADD
    ldx #MAP
    ldy #9*64
    jsr upload
    rep #$20
    .a16
@done:
    rts
.endproc
.ifdef CLUB_GAME
.include "club_live.inc"
.endif
.include "club_show.inc"
.include "club_list.inc"
.ifdef CLUB_GAME
.include "club_archive.inc"
.endif
.include "pad_map.inc"
.include "station_audio.inc"
rti_stub: rti
.byte "INTERMISSION-CLUB-ART",0
palette: .res 128
; Both live editions pack their stage maps to make room in the game bank.
.ifdef CLUB_GAME
backdrop: .res 4864
.else
backdrop: .res 8192
.endif
tiles: .res 16896
objects: .res 896
.ifdef CLUB_GAME
stage_zero: .byte 0
.endif
.segment "HEADER"
.byte "INTERMISSION CLUB    "
.byte $20,2,5,1,1,0,0
.word 0,0
.segment "VECTORS"
.word 0,0,rti_stub,rti_stub,rti_stub,rti_stub,0,rti_stub
.word 0,0,rti_stub,0,rti_stub,rti_stub,reset,rti_stub
