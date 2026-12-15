; One walk around a small pond. The west and east shores join.
.p816
.smart
.include "hw.inc"
.include "ppu_init.inc"
.segment "CODE"
LAST_PAD=$30
MAP=$0800
POS=$40
ROUTE=$42
FRAME=$44
DRAFT=$46
DAY=$48
HISTORY=$50
SLOT=$56
STATUS=$58
PAGE=$5a
EPOCH=$5c
COOLDOWN=$5e
STEPS=$60
ADDRESS=$62
TRACE_N=$64
FACE=$66
HELD=$68
HISTORY_VIEW=$6a
CALL_LEFT=$6c
CALL_ROUTE=$6e
ARRIVAL=$70
.ifdef TURTLE_GAME
    jmp reset
    jmp thought_done
    jmp thought_cancel
    jmp live_choose
    jmp thought_service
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
    phk
    plb
    lda #0
    tcd
    ldx #DIVE_LAST
@clear:
    stz a:0,x
    dex
    dex
    bpl @clear
    ; A button held through power-on is not a press until it is released.
    lda #$ffff
    sta a:LAST_PAD
    lda #24
    sta a:POS
    ; Dawn opens with subtle reed ripples visible even with sound muted.
    lda #$0100
    sta a:BIRD_CAUSE
    jsr read_journal
.ifdef TURTLE_GAME
    jsr thought_boot
.endif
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
    jsr bank_video
    jsr season
    rep #$20
    .a16
    jsr ui
    jsr sprite
    sep #$20
    .a8
    lda #15
    sta INIDISP
    lda #1
    sta NMITIMEN
@loop:
    jsr pad_edge
    .a16
    sta a:HELD
    lda a:FLIP_PENDING
    beq :+
    stz a:FLIP_PENDING
    sep #$20
    .a8
    lda #15
    sta INIDISP
    rep #$20
    .a16
:
    inc a:FRAME
.ifdef TURTLE_GAME
    lda f:PENDING_THOUGHT
    beq :+
    lda #0
    sta f:PENDING_THOUGHT
    lda a:HELD
    bit #$8000
    bne :+
    jsr thought_request
    jmp @loop
:
.endif
    lda a:DIVE
    beq @bank
    jsr dive_input
    jmp @loop
@bank:
    lda a:HELD
    bit #$0040
    beq @surface
    lda a:LAST_PAD
    and #$0f00
    bne @surface
    ldx #dive_far
    lda a:POS
    cmp #200
    bcc @refuse
    ldx #dive_wait
    lda a:CALL_LEFT
    bne @refuse
    lda a:EXPANDED
    cmp #DIVE_BYTES
    bne @refuse
    jsr enter_dive
    jmp @loop
@refuse:
    ; Name the reason on the key row until the next caption redraw.
    lda #26*32+2
    sta VMADD
    jsr line
@surface:
.ifdef TURTLE_GAME
    lda a:HELD
    bit #$4000
    beq :+
    jsr thought_request
    jmp @loop
:
.endif
    sep #$20
    .a8
    lda a:FRAME
    lsr
    lsr
    lsr
    sta BG2HOFS
    stz BG2HOFS
    rep #$20
    .a16
    jsr echo
    jsr pond_tick
    lda a:HELD
    bit #$1000
    beq @buttons
    ldx a:LAST_PAD
    cpx #$1000
    bne @buttons
    lda a:DRAFT
    beq @buttons
    jsr enter_next
    bra @draw
@buttons:
    lda a:HELD
    bit #$2000
    bne @select
    ldx a:STATUS
    cpx #3
    bne @discard
    bit #$0030
    beq @discard
    lda a:LAST_PAD
    and #$0030
    cmp #$0030
    beq @walk
    cmp #$0010
    beq @older
    lda a:HISTORY_VIEW
    dec a
    bra @wrap
@select:
    ldx a:STATUS
    cpx #3
    beq @older
    stz a:HISTORY_VIEW
    bra @open
@older:
    lda a:HISTORY_VIEW
    inc a
@wrap:
    and #3
    sta a:HISTORY_VIEW
@open:
    lda #3
    sta a:STATUS
    bra @draw
@discard:
    bit #$8000
    beq @observe
    ; Only an unsaved observation floats away. Otherwise nothing was lost.
    lda #5
    ldx a:DRAFT
    beq :+
    lda #2
:
    stz a:DRAFT
    sta a:STATUS
    bra @draw
@observe:
    bit #$0080
    beq @walk
    jsr observe
@draw:
    jsr ui
@walk:
.ifdef TURTLE_GAME
    jsr thought_walk
.else
.include "step.inc"
.endif
@body:
.ifdef TURTLE_GAME
    jsr thought_departed
.endif
    jsr sprite
    jsr prepare_dive
    jmp @loop
.endproc
; Restore both BG maps, tile bank and sprite sizes whenever returning from the dive.
.proc bank_video
    .a8
    lda #1
    sta BGMODE
    sta a:VIDEO_MODE
    lda #$13
    sta TM
    lda #$11
    sta BG12NBA
    stz BG1SC
    lda #4
    sta BG2SC
    stz BG1HOFS
    stz BG1HOFS
    lda #255
    sta BG1VOFS
    stz BG1VOFS
    stz BG2HOFS
    stz BG2HOFS
    lda #255
    sta BG2VOFS
    stz BG2VOFS
    lda #2
    sta a:$2101
    lda #$80
    sta VMAIN
    ldx #$1000
    stx VMADD
    ldx #tiles
    ldy #13824
    jsr transfer
    ldx #$4000
    stx VMADD
    ldx #shell
    ldy #704
    jsr transfer
    ldx #0
    stx VMADD
    lda a:DIVE
    beq @boot_blank
    ; On a return, a fixed zero source clears the two BG maps in one DMA.
    lda #9
    sta a:$4300
    lda #$18
    sta a:$4301
    ldx #blank_byte
    stx a:$4302
.ifdef TURTLE_GAME
    lda #$8f
    sta a:$4304
.else
    stz a:$4304
.endif
    ldx #4096
    stx a:$4305
    lda #1
    sta a:$420b
    bra @maps_ready
@boot_blank:
    ldx #2048
@blank:
    stz VMDATAL
    stz VMDATAL+1
    dex
    bne @blank
@maps_ready:
    ldx #$0400+7*32
    stx VMADD
    ldy #704
    ldx #water_map
    jsr transfer
    stz a:$2102
    stz a:$2103
    ldx #128
@hide:
    stz a:$2104
    lda #240
    sta a:$2104
    stz a:$2104
    stz a:$2104
    dex
    bne @hide
    lda #10
    sta a:$2104
    ldx #31
@high:
    stz a:$2104
    dex
    bne @high
    rts
.endproc
.proc sprite
    .a16
    lda a:POS
    tax
    lda a:ROUTE
    beq :+
    txa
    clc
    adc #256
    tax
:
    sep #$20
    .a8
    stz a:$2102
    stz a:$2103
    lda a:POS
    sec
    sbc #8
    sta a:$2104
    lda shoreline,x
    sec
    sbc #12
    sta a:$2104
    lda a:STRIDE
    beq @idle
    lda a:STEPS
    and #4
    bra @pose
@idle:
    lda #0
@pose:
    sta a:$2104
    lda a:FACE
    ora #$30
    sta a:$2104
    ; Sprite 1 (16x16): kingfisher moves between reeds (loc 0) and willow (loc 1).
    lda a:BIRD_LOC
    bne @bird_willow
    lda #136
    sta a:$2104
    lda #55
    bra @bird_draw
@bird_willow:
    lda #207
    sta a:$2104
    lda #79
@bird_draw:
    sta a:$2104
    lda #2
    sta a:$2104
    lda #$30
    sta a:$2104
    ; Sprite 2 (8x8): readable visual clue on the water (works with sound muted).
    lda a:BIRD_CAUSE+1
    beq @hide_clue
    cmp #2
    beq @feather_clue
    cmp #3
    beq @willow_clue
    ; Clue 1: pulsing ripple/bubble glint below the reed bank.
    lda #126
    sta a:$2104
    lda a:FRAME
    lsr
    lsr
    lsr
    lsr
    and #1
    clc
    adc #86
    sta a:$2104
    lda #6
    bra @clue_attr
@feather_clue:
    ; Clue 2: floating blue feather trail where the kingfisher took flight.
    lda #140
    sta a:$2104
    lda a:FRAME
    lsr
    lsr
    lsr
    lsr
    and #1
    clc
    adc #88
    sta a:$2104
    lda #7
    bra @clue_attr
@willow_clue:
    ; Clue 3: rising bubble trail beside the willow dive site.
    lda #202
    sta a:$2104
    lda a:FRAME
    lsr
    lsr
    lsr
    lsr
    and #1
    clc
    adc #102
    sta a:$2104
    lda #6
@clue_attr:
    sta a:$2104
    lda #$30
    sta a:$2104
    bra @high_oam
@hide_clue:
    stz a:$2104
    lda #240
    sta a:$2104
    stz a:$2104
    stz a:$2104
@high_oam:
    ; Explicit high-table address: sprites 0 and 1 are 16x16, sprite 2 is 8x8.
    ; Keep both size bits paired with their current positions each VBlank.
    stz a:$2102
    lda #1
    sta a:$2103
    lda #10
    sta a:$2104
    stz a:$2104
    stz a:$2102
    stz a:$2103
    rep #$20
    .a16
    rts
.endproc
.proc observe
    .a16
    lda a:POS
    cmp #54
    bcs @middle
    lda #1
    bra @found
@middle:
    cmp #200
    bcs @east
    lda a:ROUTE
    clc
    adc #2
    bra @found
@east:
    lda a:ARRIVAL
    clc
    adc #4
@found:
    sta a:DRAFT
.ifdef TURTLE_GAME
    lda f:SITE_EPOCH
    sta f:PENCIL_EPOCH
.endif
    lda #1
    sta a:STATUS
    jsr wildlife_observe
    lda a:ROUTE
    ldx a:DRAFT
    cpx #4
    bcc :+
    lda a:ARRIVAL
:
    jsr trigger_call
    rts
.endproc
.proc echo
    .a16
    lda a:CALL_LEFT
    beq @done
    dec a:CALL_LEFT
    lda a:CALL_LEFT
    beq @silent
    cmp #9
    bne @done
    lda a:CALL_ROUTE
    eor #1
    inc a
    bra @send
@silent:
    lda #0
@send:
    sep #$20
    .a8
    sta a:$2141
    jsr advance_epoch
    rep #$20
    .a16
@done:
    rts
.endproc
.proc enter_next
    .a16
    jsr foreign_battery
    bcc :+
    lda #6
    sta a:STATUS
    rts
:
    jsr write_journal
    stz a:DRAFT
    stz a:STATUS
    stz a:ROUTE
    stz a:FACE
    stz a:HISTORY_VIEW
    stz a:ARRIVAL
    stz a:STRIDE
    stz a:COOLDOWN
    stz a:BIRD_TIMER
    ; Preserve a scared flight trail across rest so the return visit can settle it.
    lda a:BIRD_LOC
    xba
    and #255
    cmp #2
    beq :+
    stz a:BIRD_LOC
    lda #$0100
    sta a:BIRD_CAUSE
:
    lda #24
    sta a:POS
    sep #$20
    .a8
    lda #$8f
    sta INIDISP
    jsr season
    rep #$20
    .a16
    rts
.endproc
.proc transfer
    .a8
    lda #1
    sta a:$4300
    lda #$18
    sta a:$4301
    stx a:$4302
.ifdef TURTLE_GAME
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
.proc season
    .a8
    stz CGADD
    ldx #0
    lda a:DAY
    and #1
    beq :+
    ldx #32
:
    ldy #32
@palette:
    lda palettes,x
    sta CGDATA
    inx
    dey
    bne @palette
    lda #128
    sta CGADD
    ldx #0
@turtle:
    lda shell_palette,x
    sta CGDATA
    inx
    cpx #32
    bne @turtle
    ldx #0
    stx VMADD
    ldx #scene
    lda a:DAY
    and #1
    beq :+
    ldx #scene+1216
:
    ldy #1216
    jsr transfer
    rts
.endproc
.proc ui
    .a16
    lda #20*32+2
    sta VMADD
    ldx #spring
    lda a:DAY
    and #1
    beq :+
    ldx #autumn
:
    jsr line
    lda #22*32+2
    sta VMADD
    lda a:STATUS
.ifdef TURTLE_GAME
    cmp #4
    bne :+
    jsr thought_caption
    brl @caption
:
    lda a:STATUS
.endif
    bne :+
    brl @arrive
:
    cmp #3
    bne :+
    brl @journal
:
    cmp #2
    bne :+
    brl @discard
:
    cmp #5
    bne :+
    brl @kept
:
    cmp #7
    bne :+
    brl @scared_line
:
    lda a:DRAFT
    cmp #1
    bne @not_west
    ; Directional Listen from the west bank points toward the active bird/trail.
    lda a:BIRD_LOC
    and #255
    beq @call_east
    ldx #trail_east
    brl @caption
@call_east:
    ldx #call_east
    brl @caption
@not_west:
    cmp #2
    bne @not_reeds
    lda a:BIRD_LOC
    xba
    and #255
    cmp #1
    beq @seen_reeds
    lda a:BIRD_CAUSE
    and #$ff00
    cmp #$0200
    beq @reed_trail
    lda a:DRAFT
    bra @describe
@seen_reeds:
    ldx #bird_reeds
    bra @caption
@reed_trail:
    ldx #feather_trail
    bra @caption
@not_reeds:
    cmp #4
    bcc @describe
    ; At the willow log: honor a settled trail return, then the remembered bank.
    lda a:BIRD_CAUSE
    and #255
    cmp #3
    beq @settled_line
    lda a:HISTORY
    and #255
    cmp #4
    beq @old_sedge
    cmp #5
    beq @old_leaf
    lda a:DRAFT
@describe:
    asl
    tax
    lda phrases,x
    tax
    bra @caption
@scared_line:
    ldx #wings_willow
    bra @caption
@settled_line:
    ldx #willow_settled
    bra @caption
@old_sedge:
    ldx #from_reeds
    bra @caption
@old_leaf:
    ldx #from_leaves
    bra @caption
@journal:
    ldx a:HISTORY_VIEW
    lda a:HISTORY,x
    and #255
    bra @describe
@discard:
    ldx #erased
    bra @caption
@kept:
    ldx #nothing_lost
    bra @caption
@arrive:
    ldx #walk
@caption:
    jsr line
    lda #24*32+2
    sta VMADD
    ldx #explore
    lda a:STATUS
    beq :+
    ldx #controls
:
    lda a:DRAFT
    beq :+
    ldx #save
.ifdef TURTLE_GAME
    lda a:DRAFT
    cmp #4
    bcc :+
    ldx #think_hint
:
    lda a:STATUS
    cmp #4
    bne :+
    lda f:LIVE_FINISHED
    cmp #2
    bne @waiting_hint
    ldx #reed_first
    lda f:LIVE_PAIR
    beq :+
    ldx #clover_first
    bra :+
@waiting_hint:
    cmp #1
    bne :+
    ldx #thinking_hint
.endif
:
    lda a:STATUS
    cmp #6
    bne :+
    ldx #foreign_hint
:
    jsr line
    lda #26*32+2
    sta VMADD
    ldx #directions
.ifdef TURTLE_GAME
    lda a:STATUS
    cmp #4
    bne @usual_keys
    lda f:LIVE_FINISHED
    cmp #2
    bne @usual_keys
    ldx #recall_keys
@usual_keys:
.endif
    lda a:STATUS
    cmp #3
    bne :+
    lda a:HISTORY_VIEW
    asl
    tax
    lda pages,x
    tax
:
    jsr line
    sep #$20
    .a8
    lda a:FLIP_PENDING
    bne :+
    lda #15
    sta INIDISP
:
    rep #$20
    .a16
    rts
.endproc
.proc line
    .a16
    ldy #28
@ch:
    lda a:0,x
    and #255
    beq @pad
    inx
    cmp #32
    bne :+
    lda #64
:
    sec
    sbc #64
    sta VMDATAL
    dey
    bne @ch
    rts
@pad:
    lda #0
@blanks:
    sta VMDATAL
    dey
    bne @blanks
    rts
.endproc
.ifdef TURTLE_GAME
.include "thought.inc"
.endif
.include "dive.inc"
.include "wildlife.inc"
.include "journal.inc"
OWNER_TAG=$54
.include "creative_battery.inc"
.include "pad_map.inc"
.include "station_audio.inc"
spring: .asciiz "SUPER TURTLE   SPRING DAWN"
autumn: .asciiz "SUPER TURTLE   AUTUMN DAWN"
walk: .asciiz "TWO PATHS MEET AT THE LOG"
explore: .asciiz "A LISTEN   X DIVE AT THE LOG"
controls: .asciiz "A LISTEN   SELECT JOURNAL"
directions: .asciiz "LEFT RIGHT  UP REED DOWN LOW"
save: .asciiz "START KEEP AND REST   B UNDO"
foreign_hint: .asciiz "OTHER GAME SAVE   B UNDO"
pages: .addr page_one,page_two,page_three,page_four
page_one:   .asciiz "PAGE ONE    L NEWER R OLDER"
page_two:   .asciiz "PAGE TWO    L NEWER R OLDER"
page_three: .asciiz "PAGE THREE  L NEWER R OLDER"
page_four:  .asciiz "PAGE FOUR   L NEWER R OLDER"
erased: .asciiz "THE UNSAVED LINE FLOATS AWAY"
nothing_lost: .asciiz "NOTHING UNSAVED TO LET GO"
dive_far: .asciiz "WALK EAST TO THE LOG TO DIVE"
dive_wait: .asciiz "WAIT FOR THE CALL TO FADE"
from_reeds: .asciiz "LAST TIME THROUGH THE REEDS"
from_leaves: .asciiz "LAST TIME BY THE CLOVER PATH"
call_east: .asciiz "CALL EAST AMONG THE REEDS"
trail_east: .asciiz "TRAIL EAST TOWARD THE WILLOW"
bird_reeds: .asciiz "KINGFISHER WATCHES THE REEDS"
wings_willow: .asciiz "WINGS FLASHED TO THE WILLOW"
feather_trail: .asciiz "BLUE FEATHER AND BUBBLES"
willow_settled: .asciiz "IT STAYS  BUBBLES BY THE LOG"
empty: .asciiz "THIS PAGE IS STILL EMPTY"
west: .asciiz "A WILLOW BRUSHED THE BANK"
reed: .asciiz "WIND BENT THE REEDS"
clover: .asciiz "CLOVER LINED THE LOW PATH"
reed_log: .asciiz "FROM THE REEDS TO THE LOG"
clover_log: .asciiz "FROM THE CLOVER TO THE LOG"
phrases: .addr empty,west,reed,clover,reed_log,clover_log
blank_byte: .byte 0
rti_stub: rti
.byte "POND-DAWN-ASSETS",0
palettes: .res 64
shell_palette: .res 32
shoreline: .res 512
shell: .res 704
water_map: .res 704
scene: .res 2432
tiles: .res 13824
.byte "TURTLE-WILLOW-DIVE",0
dive_colors: .res 32
dive_map: .res 896
dive_packed: .res DIVE_BYTES/2
.segment "HEADER"
.byte "SUPER TURTLE         "
.byte $20,2,5,1,1,0,0
.word 0,0
.segment "VECTORS"
.word 0,0,rti_stub,rti_stub,rti_stub,rti_stub,0,rti_stub
.word 0,0,rti_stub,0,rti_stub,rti_stub,reset,rti_stub
