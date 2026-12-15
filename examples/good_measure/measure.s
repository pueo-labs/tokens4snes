; A Good Measure. A guitarist writes a song in his notebook, one page at a
; time, then takes it to the backyard and plays it for the neighbors with
; the words on screen. Hand him a word or hum him a lick and he runs with
; it. The songwriter is a set of rules on the 65816 and the band is an
; SPC700 driver; both are original. Songs live only in powered WRAM.
.p816
.smart
.include "hw.inc"
.include "ppu_init.inc"
.include "measure_data.inc"

; Direct page. Every variable owns two bytes so 16-bit index loads of
; byte values see a zero high byte.
FRAME      = $00
PAD        = $02
LAST_PAD   = $04
EPOCH      = $06
VENUE      = $08
MODE       = $0a
CARD       = $0c
TIMER      = $0e
STAGE      = $10
NSTAGES    = $12
SEED       = $14
NEXT_SEED  = $16
RNG        = $18
FEEL       = $1a
LICK_N16   = $1c
BASE       = $1e
T0         = $20
T1         = $22
T2         = $24
T3         = $26
T4         = $28
T5         = $2a
T6         = $2c
T7         = $2e
T8         = $30
T0W        = T0
T1W        = T1
T3W        = T3
PLAN       = $32
OUT        = $34
RAISE      = $36
PHRASE     = $38
PHRASE16   = PHRASE
KIND       = $3a
SLOT       = $3c
LOCAL      = $3e
CHORD_A    = $40
CHORD_B    = $42
COUNT      = $44
RHYTHM     = $46
PREV       = $48
MASK       = $4a           ; four bytes
I16        = $4e
STEP8      = $50
STEP8_16   = STEP8
DEG        = $52
CHECK      = $54
SLOT_A     = $56
SLOT_A16   = SLOT_A
SLOT_B     = $58
SLOT_B16   = SLOT_B
PTR        = $5a           ; three bytes
SKETCH_LICK = $5e
IDEA_KIND  = $60
IDEA_WORD  = $62
IDEA_N     = $64
IDEA_N16   = IDEA_N
BAND_BAR   = $66
BAND_STEP  = $68
BAND_ONSETS = $6a
STARTED    = $6c
ENDED      = $6e
ROOM       = $70           ; 0 studio, 1 yard
SHOWN_ROOM = $72
POSE       = $74
SHOWN_POSE = $76
HAND_TIMER = $78
LAST_STEP  = $7a
ROW        = $7c
PAL        = $7e
HIGHLIGHT  = $80
BUF_N      = $82
QUEUED     = $84
BOOK_N     = $86
BOOK_HEAD  = $88
BOOK_SEL   = $8a
CHEER      = $8c
SONGS      = $8e
SKETCHED   = $90
CROWD_BEAT = $92
SECTION    = $94
CARD_SEL   = $96
SRC        = $98           ; three bytes
COUNT_IPL  = $9c
SPOKEN     = $9e
GUITAR     = $a0           ; 0 acoustic, 1 clean electric, 2 driven electric
SHOWN_GUITAR = $a2
COZY       = $a4           ; 1: he walks out to the yard when the song is ready
NOTE_TIMER = $a6           ; frames left on the cozy note
MOUTH      = $a8           ; 1 while Matt sings a note
SHOWN_MOUTH = $aa
MOUTH_TIMER = $ac
LAST_ONSETS = $ae
TAPE_WAIT  = $b0
TAPE_PHASE = $b2           ; 0 leader, 1 music, 2 tail
TAPE_CARD  = 4
COUNT_ALIAS = COUNT_IPL

; Work areas in low WRAM.
RECIPE     = $0300
STAGES     = $0330         ; up to 16 pages of (code, slot)
USED       = $0350
CDEG       = $0368
WORK       = $0374
IDEA_DEG   = $0380
IDEA_STEP  = $0388
STAGE_LOG  = $0390         ; frame each page opened, 16 words
BOOK       = $0400         ; four recipes
DRAFT      = $04c0         ; notebook recipe while the deck borrows RECIPE
SONG       = $0500
PANEL      = $0800         ; map rows 19 to 27
OAM        = $0a40
LINEBUF    = $0c60

MODE_STUDIO = 0
MODE_STAGE  = 1
MODE_YARD   = 2
MODE_CLAP   = 3
MODE_REST   = 4

PAGE_FRAMES = 168
CLAP_FRAMES = 300
NOTE_FRAMES = 150
MOUTH_FRAMES = 9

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
    phk
    plb
    lda #0
    tcd
    ldx #$1ffe
@clear:
    stz a:0,x
    dex
    dex
    bpl @clear
    ; A button held through power-on is not a press until it is released.
    lda #$ffff
    sta z:LAST_PAD
    sep #$20
    .a8
    lda #$8f
    sta INIDISP
    ppu_quiet
    stz NMITIMEN
    stz HDMAEN
    stz TS
    lda #1
    sta BGMODE
    lda #$11
    sta TM
    lda #$01
    sta BG12NBA
    stz BG1SC
    stz BG1HOFS
    stz BG1HOFS
    lda #$ff
    sta BG1VOFS
    stz BG1VOFS
    lda #$03
    sta OBJSEL
    jsr load_tiles
    jsr text_colors
    jsr apu_boot
    sta z:EPOCH
    rep #$20
    .a16
    lda #$ace1
    sta z:SEED
    sep #$20
    .a8
    lda #1
    sta z:COZY
    lda #$ff
    sta z:SHOWN_ROOM
    sta z:SHOWN_GUITAR
    sta z:SHOWN_POSE
    sta z:SHOWN_MOUTH
    sta z:LAST_STEP
    jsr hide_crowd
    jsr new_song
    jsr room_now
    jsr draw_panel
    jsr vblank_work
.ifdef MEASURE_HV_TRACE
    rep #$20
    .a16
    ldx #0
@zero_trace:
    stz a:$0d00,x
    inx
    inx
    cpx #$0020
    bne @zero_trace
    sep #$20
    .a8
.endif
    lda #1
    sta NMITIMEN
    lda #$0f
    sta INIDISP
@frame:
    jsr wait_vblank
    jsr vblank_work
    jsr read_pad
    rep #$20
    .a16
    inc z:FRAME
    sep #$20
    .a8
    jsr band_poll
    jsr logic
    jsr hand_pose
    jsr crowd
    jsr draw_panel
    jmp @frame
.endproc

; ------------------------------------------------------------------ frame

.proc wait_vblank
    .a8
    lda a:$4210
@wait:
    lda a:$4210
    bpl @wait
    rts
.endproc

; Panel text, sprites, room and hand changes, all inside vertical blank.
.proc vblank_work
    .a8
    .i16
.ifdef MEASURE_HV_TRACE
    stz a:$0d0a
    stz a:$0d0b
    lda a:SLHV
    lda a:OPHCT
    sta a:$0d00
    lda a:OPHCT
    and #1
    sta a:$0d01
    lda a:OPVCT
    sta a:$0d02
    lda a:OPVCT
    and #1
    sta a:$0d03
.endif
    lda z:ROOM
    cmp z:SHOWN_ROOM
    bne @room
    lda z:GUITAR
    cmp z:SHOWN_GUITAR
    beq :+
@room:
.ifdef MEASURE_HV_TRACE
    lda #1
    sta a:$0d0a
.endif
    jsr room_now
:
    lda #$80
    sta VMAIN
    ldx #19*32
    stx VMADD
    lda #1
    sta a:$4300
    lda #$18
    sta a:$4301
    ldx #PANEL
    stx a:$4302
    stz a:$4304
    ldx #9*64
    stx a:$4305
    lda #1
    sta a:$420b
    stz OAMADDL
    stz OAMADDH
    stz a:$4300
    lda #$04
    sta a:$4301
    ldx #OAM
    stx a:$4302
    stz a:$4304
    ldx #544
    stx a:$4305
    lda #1
    sta a:$420b
.ifdef MEASURE_HV_TRACE
    jsr hand_now
    lda a:SLHV
    lda a:OPHCT
    sta a:$0d04
    lda a:OPHCT
    and #1
    sta a:$0d05
    lda a:OPVCT
    sta a:$0d06
    lda a:OPVCT
    and #1
    sta a:$0d07
    rep #$20
    .a16
    inc a:$0d08
    lda a:$0d06
    cmp #225
    bcs @trace_in_vb
    inc a:$0d0c
    bra @trace_done
@trace_in_vb:
    cmp a:$0d14
    bcc @trace_room
    bne @trace_overall
    lda a:$0d04
    cmp a:$0d16
    bcc @trace_room
@trace_overall:
    lda a:$0d02
    sta a:$0d10
    lda a:$0d00
    sta a:$0d12
    lda a:$0d06
    sta a:$0d14
    lda a:$0d04
    sta a:$0d16
@trace_room:
    lda a:$0d0a
    beq @trace_done
    lda a:$0d06
    cmp a:$0d1c
    bcc @trace_done
    bne @trace_room_store
    lda a:$0d04
    cmp a:$0d1e
    bcc @trace_done
@trace_room_store:
    lda a:$0d02
    sta a:$0d18
    lda a:$0d00
    sta a:$0d1a
    lda a:$0d06
    sta a:$0d1c
    lda a:$0d04
    sta a:$0d1e
@trace_done:
    sep #$20
    .a8
    rts
.else
    jmp hand_now
.endif
.endproc

.proc read_pad
    .a8
@busy:
    lda a:$4212
    and #1
    bne @busy
    rep #$20
    .a16
    lda z:LAST_PAD
    eor #$ffff
    and a:$4218
    sta z:PAD
    lda a:$4218
    sta z:LAST_PAD
    sep #$20
    .a8
    rts
.endproc

; ----------------------------------------------------------------- loading

.proc load_tiles
    .a8
    .i16
    lda #$80
    sta VMAIN
    ldx #$1000
    stx VMADD
    lda #1
    sta a:$4300
    lda #$18
    sta a:$4301
    ldx #bg_tiles & $ffff
    stx a:$4302
    lda #^bg_tiles
    sta a:$4304
    ldx #BG_TILE_BYTES
    stx a:$4305
    lda #1
    sta a:$420b
    ldx #$6000
    stx VMADD
    ldx #obj_tiles & $ffff
    stx a:$4302
    lda #^obj_tiles
    sta a:$4304
    ldx #OBJ_TILE_BYTES
    stx a:$4305
    lda #1
    sta a:$420b
    ; Sprite palettes: CGRAM 128 to 255.
    lda #128
    sta CGADD
    stz a:$4300
    lda #$22
    sta a:$4301
    ldx #obj_colors & $ffff
    stx a:$4302
    lda #^obj_colors
    sta a:$4304
    ldx #256
    stx a:$4305
    lda #1
    sta a:$420b
    ; The panel rows start blank.
    ldx #0
    rep #$20
    .a16
@blank:
    stz a:PANEL,x
    inx
    inx
    cpx #9*64
    bne @blank
    sep #$20
    .a8
    rts
.endproc

; Text palettes 1 to 3: cream ink, gold for the sung words, dusk for the
; next line. Index 0 of each is the room's panel color.
.proc text_colors
    .a8
    .i16
    lda #16
    sta CGADD
    ldx #0
@write:
    lda f:text_colors_data,x
    sta CGDATA
    inx
    cpx #96
    bne @write
    rts
.endproc

; Map rows 0 to 18 and the room palette. Called in vertical blank.
.proc room_now
    .a8
    .i16
    lda z:ROOM
    sta z:SHOWN_ROOM
    lda z:GUITAR
    sta z:SHOWN_GUITAR
    lda #$80
    sta VMAIN
    ldx #0
    stx VMADD
    lda #1
    sta a:$4300
    lda #$18
    sta a:$4301
    jsr room_index
    lda f:room_maps,x
    sta a:$4302
    lda f:room_maps+1,x
    sta a:$4303
    lda #^room_map_0
    sta a:$4304
    ldx #19*64
    stx a:$4305
    lda #1
    sta a:$420b
    stz CGADD
    stz a:$4300
    lda #$22
    sta a:$4301
    ldx #studio_colors & $ffff
    lda z:ROOM
    beq :+
    ldx #yard_colors & $ffff
:
    stx a:$4302
    lda #^studio_colors
    sta a:$4304
    ldx #32
    stx a:$4305
    lda #1
    sta a:$420b
    lda #$ff
    sta z:SHOWN_POSE
    sta z:SHOWN_MOUTH
    rts
.endproc

; Out: X = (ROOM * 3 + GUITAR) * 2, the offset into room_maps and room_hands.
.proc room_index
    .a8
    .i16
    lda z:CARD
    cmp #TAPE_CARD
    bne :+
    ldx #12
    rts
:
    lda z:ROOM
    asl a
    clc
    adc z:ROOM
    clc
    adc z:GUITAR
    asl a
    rep #$20
    .a16
    and #$00ff
    tax
    sep #$20
    .a8
    rts
.endproc

; The picking hand. Records are map address, rest tile, pluck tile.
.proc hand_now
    .a8
    .i16
    lda #$80
    sta VMAIN
    lda z:POSE
    cmp z:SHOWN_POSE
    beq @mouth
    sta z:SHOWN_POSE
    sta z:T8
    jsr room_index
    rep #$20
    .a16
    lda f:room_hands,x
    jsr patch_tiles
@mouth:
    lda z:MOUTH
    cmp z:SHOWN_MOUTH
    beq @done
    sta z:SHOWN_MOUTH
    sta z:T8
    jsr room_index
    rep #$20
    .a16
    lda f:room_mouths,x
    jsr patch_tiles
@done:
    rts
.endproc

; A16 = a record list in the art bank. T8 = 0 writes each rest tile and
; anything else the changed tile. Records are map address, rest tile,
; changed tile. Returns with A8.
.proc patch_tiles
    .a16
    .i16
    tax
@record:
    lda f:hand_bank_base,x
    cmp #$ffff
    beq @end
    sta VMADD
    lda z:T8
    and #$00ff
    beq @rest
    lda f:hand_bank_base+4,x
    bra @write
@rest:
    lda f:hand_bank_base+2,x
@write:
    sta VMDATAL
    txa
    clc
    adc #6
    tax
    bra @record
@end:
    sep #$20
    .a8
    rts
.endproc

; ------------------------------------------------------------------ logic

.proc logic
    .a8
    .i16
    lda z:CARD
    cmp #TAPE_CARD
    bne :+
    jmp tape_tick
:
    rep #$20
    .a16
    lda z:PAD
    bit #$1000
    sep #$20
    .a8
    beq @no_start
    jmp rest_toggle
@no_start:
    lda z:MODE
    cmp #MODE_REST
    bne :+
    rts
:
    lda z:NOTE_TIMER
    beq :+
    dec z:NOTE_TIMER
:
    lda z:PAD
    bit #$10
    beq :+
    lda z:COZY
    eor #1
    sta z:COZY
    lda #NOTE_FRAMES
    sta z:NOTE_TIMER
:
    lda z:CARD
    beq :+
    jmp card_input
:
    rep #$20
    .a16
    lda z:PAD
    bit #$0040
    sep #$20
    .a8
    beq @no_idea
    lda #1
    sta z:CARD
    stz z:CARD_SEL
    stz z:IDEA_N
    rts
@no_idea:
    rep #$20
    .a16
    lda z:PAD
    bit #$2000
    sep #$20
    .a8
    beq @run
    lda z:MODE
    cmp #MODE_STAGE
    bne @run
    lda z:BOOK_N
    beq @run
    lda #3
    sta z:CARD
    stz z:BOOK_SEL
    rts
@run:
    lda z:MODE
    cmp #MODE_STAGE
    bne :+
    jmp notebook
:
    cmp #MODE_YARD
    bne :+
    jmp perform
:
    cmp #MODE_CLAP
    bne :+
    jmp applause
:
    rts
.endproc

.proc rest_toggle
    .a8
    lda z:MODE
    cmp #MODE_REST
    beq @wake
    jsr band_stop
    lda #MODE_REST
    sta z:MODE
    stz z:CARD
    stz z:POSE
    lda #4
    sta INIDISP
    rts
@wake:
    lda #$0f
    sta INIDISP
    stz z:IDEA_KIND
    jsr new_song
    rts
.endproc

; Write a song from SEED and the idea, push it into the songbook and open
; the notebook at its first page.
.proc new_song
    .a8
    stz z:IDEA_KIND
    jmp write_and_open
.endproc

.proc open_page
    .a8
    .i16
    stz z:TIMER
    stz z:SKETCHED
    lda z:STAGE
    asl a
    rep #$20
    .a16
    and #$00ff
    tax
    lda z:FRAME
    sta a:STAGE_LOG,x
    sep #$20
    .a8
    jsr page_code
    cmp #2
    bne :+
    ; He takes the song's guitar off the rack.
    lda a:RECIPE+R_FEEL
    sta z:GUITAR
    rts
:
    cmp #3
    beq @chords
    cmp #4
    beq @lick
    rts
@chords:
    stz z:SKETCH_LICK
    bra @play
@lick:
    lda #1
    sta z:SKETCH_LICK
@play:
    jsr sketch
    jsr band_load
    lda #0
    sta z:VENUE
    jsr band_play
    lda #1
    sta z:SKETCHED
    rts
.endproc

; Out: A = the current page's code.
.proc page_code
    .a8
    .i16
    lda z:STAGE
    asl a
    rep #$20
    .a16
    and #$00ff
    tax
    sep #$20
    .a8
    lda a:STAGES,x
    rts
.endproc

.proc notebook
    .a8
    .i16
    ; The last page asks before the concert when cozy mode is off. A takes
    ; him outside from it either way.
    jsr last_page
    bne @timed
    lda z:PAD
    bit #$80
    beq :+
    jmp take_outside
:
    lda z:COZY
    bne @timed
    rts
@timed:
    lda z:TIMER
    cmp #PAGE_FRAMES
    bcs :+
    inc z:TIMER
    rts
:
    ; An audition finishes before the page turns.
    lda z:SKETCHED
    beq @turn
    lda z:ENDED
    bne @turn
    lda z:EPOCH
    beq @turn
    rts
@turn:
    inc z:STAGE
    lda z:STAGE
    cmp z:NSTAGES
    beq @outside
    jmp open_page
@outside:
    jmp take_outside
.endproc

; Out: Z set on the last notebook page.
.proc last_page
    .a8
    lda z:STAGE
    inc a
    cmp z:NSTAGES
    rts
.endproc

.proc take_outside
    .a8
    .i16
    lda a:RECIPE+R_FEEL
    sta z:GUITAR
    jsr compile
    jsr band_load
    lda #1
    sta z:ROOM
    sta z:VENUE
    lda #MODE_YARD
    sta z:MODE
    stz z:TIMER
    stz z:CHEER
    rep #$20
    .a16
    inc z:SONGS
    lda z:FRAME
    sta a:STAGE_LOG+30
    sep #$20
    .a8
    jmp band_play
.endproc

.proc perform
    .a8
    lda z:ENDED
    bne @done
    lda z:EPOCH
    bne :+
    ; Without sound the page still turns after a short wait.
    inc z:TIMER
    lda z:TIMER
    cmp #240
    beq @done
:
    rts
@done:
    lda #MODE_CLAP
    sta z:MODE
    stz z:TIMER
    stz z:TIMER+1
    rts
.endproc

.proc applause
    .a8
    .i16
    rep #$20
    .a16
    inc z:TIMER
    lda z:TIMER
    cmp #CLAP_FRAMES
    sep #$20
    .a8
    bcs :+
    rts
:
    stz z:TIMER+1
    lda z:QUEUED
    sta z:IDEA_KIND
    jsr write_and_open
    rts
.endproc

; Like new_song, but keeps the idea in IDEA_* that the caller set.
.proc write_and_open
    .a8
    jsr write
    jsr book_push
    rep #$20
    .a16
    lda z:NEXT_SEED
    sta z:SEED
    sep #$20
    .a8
    stz z:QUEUED
    stz z:IDEA_KIND
    stz z:STAGE
    stz z:ROOM
    stz z:POSE
    lda #MODE_STAGE
    sta z:MODE
    jmp open_page
.endproc

; Songbook: a ring of the last four recipes, for an encore.
.proc book_push
    .a8
    .i16
    lda z:BOOK_HEAD
    jsr book_slot
    ldy #0
@copy:
    lda a:RECIPE,y
    sta a:BOOK,x
    inx
    iny
    cpy #RECIPE_BYTES
    bne @copy
    lda z:BOOK_HEAD
    inc a
    and #3
    sta z:BOOK_HEAD
    lda z:BOOK_N
    cmp #4
    beq :+
    inc z:BOOK_N
:
    rts
.endproc

; A8: A = ring slot. Out: X = its offset in BOOK.
.proc book_slot
    .a8
    rep #$20
    .a16
    and #$0003
    sta z:T4
    asl a
    clc
    adc z:T4
    asl a
    asl a
    asl a
    asl a
    tax
    sep #$20
    .a8
    rts
.endproc

; Out: A = the ring slot of book entry BOOK_SEL counted back from newest.
.proc book_pick
    .a8
    lda z:BOOK_HEAD
    sec
    sbc #1
    sec
    sbc z:BOOK_SEL
    and #3
    rts
.endproc

; ------------------------------------------------------------------ cards

.proc card_input
    .a8
    .i16
    lda z:CARD
    cmp #3
    bne :+
    jmp encore_input
:
    rep #$20
    .a16
    lda z:PAD
    bit #$8000
    sep #$20
    .a8
    beq @no_back
    stz z:CARD
    rts
@no_back:
    rep #$20
    .a16
    lda z:PAD
    bit #$4000
    sep #$20
    .a8
    beq @no_swap
    lda z:CARD
    eor #3
    sta z:CARD
    stz z:IDEA_N
    rts
@no_swap:
    lda z:CARD
    cmp #2
    beq lick_input
    rep #$20
    .a16
    lda z:PAD
    bit #$0100
    beq :+
    sep #$20
    .a8
    lda z:CARD_SEL
    inc a
    cmp #TOPIC_COUNT
    bne @set
    lda #0
    bra @set
:
    .a16
    bit #$0200
    beq :+
    sep #$20
    .a8
    lda z:CARD_SEL
    bne @down
    lda #TOPIC_COUNT
@down:
    dec a
@set:
    sta z:CARD_SEL
    rts
:
    .a16
    bit #$0080
    sep #$20
    .a8
    beq @wait
    lda #1
    sta z:IDEA_KIND
    lda z:CARD_SEL
    sta z:IDEA_WORD
    jmp hand_over
@wait:
    rts
.endproc

; Pad Down, Left, Up and Right hum degrees 0, 2, 4 and 6 of the
; pentatonic scale, one per eighth note. A hands it over.
.proc lick_input
    .a8
    .i16
    rep #$20
    .a16
    ldy #3
@button:
    tya
    asl a
    tax
    lda z:PAD
    and f:lick_buttons,x
    bne @hum
    dey
    bpl @button
    lda z:PAD
    bit #$0080
    sep #$20
    .a8
    beq @done
    lda z:IDEA_N
    beq @done
    lda #2
    sta z:IDEA_KIND
    jmp hand_over
@done:
    rts
@hum:
    .a16
    sep #$20
    .a8
    lda z:IDEA_N
    cmp #8
    beq @done
    rep #$20
    .a16
    and #$00ff
    tax
    sep #$20
    .a8
    tya
    asl a
    sta a:IDEA_DEG,x
    txa
    asl a
    sta a:IDEA_STEP,x
    inc z:IDEA_N
    ; Play the hummed note on the clean lead.
    lda a:IDEA_DEG,x
    rep #$20
    .a16
    and #$00ff
    tax
    sep #$20
    .a8
    lda f:penta,x
    clc
    adc #28
    sta z:T0
    lda #5
    sta z:T0+1
    ldx z:T0
    lda #4
    jmp band_command
.endproc

; The idea is his now. In the studio he starts over with it; during a
; song it waits for the next one.
.proc hand_over
    .a8
    stz z:CARD
    lda z:MODE
    cmp #MODE_STAGE
    beq @now
    lda z:IDEA_KIND
    sta z:QUEUED
    rts
@now:
    jsr band_stop
    jmp write_and_open
.endproc

.proc encore_input
    .a8
    .i16
    rep #$20
    .a16
    lda z:PAD
    bit #$8000
    beq :+
    sep #$20
    .a8
    stz z:CARD
    rts
:
    .a16
    bit #$2000
    beq :+
    sep #$20
    .a8
    lda z:BOOK_SEL
    inc a
    cmp z:BOOK_N
    bne @set
    lda #0
@set:
    sta z:BOOK_SEL
    rts
:
    .a16
    bit #$0040
    beq :+
    sep #$20
    .a8
    jmp tape_start
:
    .a16
    bit #$0080
    sep #$20
    .a8
    beq @wait
    stz z:CARD
    jsr band_stop
    jsr recall_song
    jmp take_outside
@wait:
    rts
.endproc

.proc recall_song
    .a8
    .i16
    jsr book_pick
    jsr book_slot
    ldy #0
@copy:
    lda a:BOOK,x
    sta a:RECIPE,y
    inx
    iny
    cpy #RECIPE_BYTES
    bne @copy
    rts
.endproc

; -------------------------------------------------------------- animation

; The picking hand moves on each strum beat and on each sung note.
; Matt opens his mouth on each sung note in the yard: a new melody onset
; in a verse or chorus. Licks and the solo are the guitar's, so he keeps it
; closed for those, between notes and in the studio.
.proc mouth_pose
    .a8
    lda z:MOUTH_TIMER
    beq :+
    dec z:MOUTH_TIMER
    bne :+
    stz z:MOUTH
:
    lda z:ROOM
    bne :+
    stz z:MOUTH
    rts
:
    lda z:STARTED
    beq @done
    lda z:BAND_ONSETS
    cmp z:LAST_ONSETS
    beq @done
    sta z:LAST_ONSETS
    lda z:SECTION
    cmp #1
    beq @sing
    cmp #2
    bne @done
@sing:
    lda #1
    sta z:MOUTH
    lda #MOUTH_FRAMES
    sta z:MOUTH_TIMER
@done:
    rts
.endproc

.proc hand_pose
    .a8
    lda z:CARD
    cmp #TAPE_CARD
    bne :+
    rts
:
    jsr mouth_pose
    lda z:HAND_TIMER
    beq :+
    dec z:HAND_TIMER
    bne :+
    stz z:POSE
:
    lda z:STARTED
    beq @done
    lda z:BAND_STEP
    cmp z:LAST_STEP
    beq @done
    sta z:LAST_STEP
    and #3
    bne @done
    lda #1
    sta z:POSE
    lda #5
    sta z:HAND_TIMER
@done:
    rts
.endproc

.proc hide_crowd
    .a8
    .i16
    ldx #0
@low:
    stz a:OAM,x
    lda #$f0
    sta a:OAM+1,x
    stz a:OAM+2,x
    stz a:OAM+3,x
    inx
    inx
    inx
    inx
    cpx #512
    bne @low
@high:
    stz a:OAM,x
    inx
    cpx #544
    bne @high
    rts
.endproc

; The neighbors. Each person is two 16 by 16 sprites. Their pose follows
; the song: they sway in the verses, clap in the choruses, and cheer for
; the solo and after the last chord.
.proc crowd
    .a8
    .i16
    lda z:ROOM
    bne :+
    jmp hide_crowd
:
    jsr section_now
    ldx #0
    stz z:T8
@person:
    lda z:T8
    cmp #PERSON_COUNT
    bne :+
    jmp @tail
:
    jsr person_pose
    ; Record: x, y, palette, flip, then four poses of (top, bottom) words.
    lda z:T8
    rep #$20
    .a16
    and #$00ff
    sta z:T4
    asl a
    asl a
    clc
    adc z:T4
    asl a
    asl a
    sta z:T5
    lda z:T2
    and #$00ff
    asl a
    asl a
    clc
    adc z:T5
    tay
    sep #$20
    .a8
    phx
    tyx
    lda f:people+4,x
    sta z:T6
    lda f:people+5,x
    sta z:T6+1
    lda f:people+6,x
    sta z:T7
    lda f:people+7,x
    sta z:T7+1
    ldx z:T5
    lda f:people+2,x
    asl a
    ora #$30
    sta z:T3
    lda f:people+3,x
    beq :+
    lda z:T3
    ora #$40
    sta z:T3
:
    lda f:people,x
    sta z:T0
    lda f:people+1,x
    sta z:T1
    plx
    ; Top sprite.
    lda z:T0
    sta a:OAM,x
    lda z:T1
    sec
    sbc z:T2+1
    sta a:OAM+1,x
    lda z:T6
    sta a:OAM+2,x
    lda z:T6+1
    and #1
    ora z:T3
    sta a:OAM+3,x
    ; Bottom sprite.
    lda z:T0
    sta a:OAM+4,x
    lda z:T1
    clc
    adc #16
    sta a:OAM+5,x
    lda z:T7
    sta a:OAM+6,x
    lda z:T7+1
    and #1
    ora z:T3
    sta a:OAM+7,x
    inx
    inx
    inx
    inx
    inx
    inx
    inx
    inx
    inc z:T8
    jmp @person
@tail:
    cpx #512
    beq @size
    stz a:OAM,x
    lda #$f0
    sta a:OAM+1,x
    inx
    inx
    inx
    inx
    bra @tail
@size:
    ; Every crowd sprite is the large size.
    ldx #0
@bits:
    lda #$aa
    sta a:OAM+512,x
    inx
    cpx #32
    bne @bits
    rts
.endproc

; SECTION: 0 quiet, 1 verse, 2 chorus, 3 solo or lick, 4 cheer.
.proc section_now
    .a8
    .i16
    lda z:MODE
    cmp #MODE_CLAP
    bne :+
    lda #4
    sta z:SECTION
    rts
:
    stz z:SECTION
    lda z:STARTED
    beq @done
    lda z:BAND_BAR
    jsr bar_phrase
    cmp #$ff
    beq @done
    lsr a
    beq @lick
    cmp #5
    bcc @verse
    cmp #9
    bcc @chorus
    cmp #13
    bcc @verse
    cmp #15
    bcc @verse
@lick:
    lda #3
    bra @set
@verse:
    lda #1
    bra @set
@chorus:
    lda #2
@set:
    sta z:SECTION
@done:
    rts
.endproc

; A8: A = bar. Out: A = the bar's phrase byte.
.proc bar_phrase
    .a8
    .i16
    rep #$20
    .a16
    and #$00ff
    asl a
    asl a
    tax
    sep #$20
    .a8
    lda a:SONG+SONG_HEADER+2,x
    rts
.endproc

; Person T8 -> T2 = pose (0 rest, 1 sway, 2 clap, 3 cheer), T2+1 = lift.
.proc person_pose
    .a8
    stz z:T2+1
    lda z:BAND_STEP
    lsr a
    lsr a
    clc
    adc z:T8
    sta z:T4
    lda z:SECTION
    bne :+
    ; Between songs: an easy sway on a slow clock.
    rep #$20
    .a16
    lda z:FRAME
    lsr a
    lsr a
    lsr a
    lsr a
    lsr a
    sep #$20
    .a8
    clc
    adc z:T8
    and #1
    sta z:T2
    rts
:
    cmp #1
    bne :+
    lda z:T4
    and #1
    sta z:T2
    rts
:
    cmp #2
    bne :+
    lda z:T4
    and #1
    asl a
    sta z:T2
    rts
:
    cmp #3
    bne @cheer
    lda z:T8
    and #1
    beq :+
    lda #3
    sta z:T2
    rts
:
    lda z:T4
    and #1
    sta z:T2
    rts
@cheer:
    rep #$20
    .a16
    lda z:FRAME
    lsr a
    lsr a
    lsr a
    sep #$20
    .a8
    clc
    adc z:T8
    and #1
    beq :+
    lda #3
    sta z:T2
    lda #1
    sta z:T2+1
    rts
:
    lda #2
    sta z:T2
    rts
.endproc

.include "band.inc"
.include "writer.inc"
.include "panel.inc"
.include "tape.inc"

rti_stub: rti
.byte "TOKENS4SNES-MEASURE-SONGS",0

.segment "HEADER"
.byte "A GOOD MEASURE       "
.byte $20,0,8,0,1,0,0
.word 0,0
.segment "VECTORS"
.word 0,0,rti_stub,rti_stub,rti_stub,rti_stub,0,rti_stub
.word 0,0,rti_stub,0,rti_stub,rti_stub,reset,rti_stub
