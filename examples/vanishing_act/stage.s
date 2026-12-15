; A three-trick stage rehearsal. The learned policy chooses only the gaze.
.p816
.smart
.include "hw.inc"
.include "ppu_init.inc"
.segment "CODE"
LAST_PAD = $30
PAINT_EDGE = $32
ACT = $40
WING = $42
GAZE = $44
HISTORY = $46
MESSAGE = $4a
MISSES = $4c
TRICK = $4e
BELL_EPOCH = $50
BEST = $52
SAVE_SLOT = $54
PAINTED_ACT = $56
PAINTED_GAZE = $58
PAINTED_MESSAGE = $5a
PAINTED_WING = $5c
MAP_BEGIN = $5e
MAP_BYTES = $60
ACTIVE_PEAK = $62
HV_START = $64
HV_END = $68
REPLAY = $6c
HIGHLIGHT = $6e
FALLS = $70                   ; three words, indexed by twice the act
SCENES = $76
CUES = $7c
CAUGHT_CUES = $82
SHOW_CATCH = $88
CAN_UNDO = $8a
CUE_VISUAL = $8c
APPLAUSE = $8e
AUDIO_SENT = $90
.ifdef STAGE_OVERLOAD_QUEUE
COSMETIC_DEFERRED = $92
COSMETIC_RUNS = $94
COSMETIC_EPOCH = $96
.endif
SAVE = $700000
SAVE_STRIDE = 8
SAVE_COMPLEMENT = 4
SAVE_MAGIC = $5631 ; version one, stage volunteer
.ifndef SAVE_START
SAVE_START = 0
.endif
MAP = $0800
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
    ; A button held through power-on is not a press until it is released.
    lda #$ffff
    sta a:LAST_PAD
    stz a:PAINT_EDGE
    stz a:$0010
    stz a:ACTIVE_PEAK
.ifdef STAGE_OVERLOAD_QUEUE
    stz a:COSMETIC_DEFERRED
    stz a:COSMETIC_RUNS
    stz a:COSMETIC_EPOCH
.endif
    jsr fresh
    jsr load_best
    sep #$20
    .a8
    lda #$8f
    sta INIDISP
    ppu_quiet
    stz NMITIMEN
    jsr install_station_audio
    sta a:BELL_EPOCH
    stz HDMAEN
    stz TS
    lda #1
    sta BGMODE
    lda #$11
    sta TM
    lda #1
    sta BG12NBA
    lda #2
    sta a:$2101
    stz BG1SC
    stz BG1HOFS
    stz BG1HOFS
    lda #$ff
    sta BG1VOFS
    stz BG1VOFS
    stz CGADD
    ldx #0
@palette:
    lda palette,x
    sta CGDATA
    inx
    cpx #32
    bne @palette
    lda #128
    sta CGADD
    ldx #0
@obj_palette:
    lda palette,x
    sta CGDATA
    inx
    cpx #32
    bne @obj_palette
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
    stz a:$4304
    ldx #8192
    stx a:$4305
    lda #1
    sta a:$420b
    ldx #$4000
    stx VMADD
    ldx #sprite_tiles
    stx a:$4302
    stz a:$4304
    ldx #768
    stx a:$4305
    lda #1
    sta a:$420b
    jsr init_oam
    rep #$20
    .a16
    jsr paint
.ifdef STAGE_SHADOW_GUARD
    ; Test-only markers outside both HUD transfer ranges.
    lda #$dead
    sta a:MAP
    lda #$beef
    sta a:MAP+2046
.endif
    sep #$20
    .a8
    lda #1
    sta a:$0010
    sta NMITIMEN
@frame:
    rep #$20
    .a16
    lda a:PAINT_EDGE
    beq @poll
    stz a:PAINT_EDGE
    bra @dispatch
@poll:
    jsr pad_edge
    .a16
    ldx a:APPLAUSE
    beq @dispatch
    dec a:APPLAUSE
    cmp #0
    beq @dispatch
    ; Any button press skips the applause reaction beat immediately.
    stz a:APPLAUSE
@dispatch:
    bit #$2000
    beq @playing
    jsr fresh
    sep #$20
    .a8
    lda #0
    jsr send_audio
    rep #$20
    .a16
    jmp @update
@playing:
    ldx a:ACT
    cpx #3
    bcc @hand
    bit #$8000
    beq @review
    lda a:REPLAY
    beq @idle
    lda #0
    bra @change
@review:
    bit #$0080
    beq @compare
    lda a:REPLAY
    bne @next
    lda a:HIGHLIGHT
    bra @change
@next:
    inc
    inc
    cmp #8
    bcc @change
    lda #2
@change:
    sta a:REPLAY
    stz a:SHOW_CATCH
    bra @redraw
@compare:
    bit #$0040
    beq @idle
    ldx a:REPLAY
    beq @idle
    lda a:FALLS-2,x
    beq @idle
    lda a:SHOW_CATCH
    eor #1
    sta a:SHOW_CATCH
@redraw:
    ; A replay replaces scenery and captions, but leaves ACT at curtain.
    lda #$ffff
    sta a:PAINTED_ACT
    jmp @update
@idle:
    jmp @frame
@hand:
    bit #$0020              ; L undoes only the immediately preceding caught swap
    beq @chk_left
    ldx a:CAN_UNDO
    beq @chk_left
    stz a:CAN_UNDO
    stz a:CUE_VISUAL
    dec a:MISSES
    lda a:ACT
    asl
    tax
    dec a:FALLS,x
    lda #6
    sta a:MESSAGE
    sep #$20
    .a8
    lda #0
    jsr send_audio
    rep #$20
    .a16
    jmp @update
@chk_left:
    bit #$0200
    beq @right
    stz a:WING
    bra @moved
@right:
    bit #$0100
    beq @silk
    ldx #1
    stx a:WING
@moved:
    ; Keep the same edge in A so a simultaneous cue or swap uses the
    ; new hand position. Paint once, after both changes have landed.
    bit #$c080
    bne @silk
    jmp @update
@silk:
    bit #$0080
    beq @bell
    stz a:CAN_UNDO
    lda #1
    sta a:CUE_VISUAL
    lda #0
    bra @cue
@bell:
    bit #$4000
    beq @swap
    stz a:CAN_UNDO
    lda #2
    sta a:CUE_VISUAL
    sep #$20
    .a8
    lda #1
    jsr send_audio
    rep #$20
    .a16
    lda #1
@cue:
    ; Features: prop side, previous gaze, bell, repeating side, last act.
    asl a
    asl a
    ora a:WING
    sta a:TRICK
    lda a:GAZE
    asl a
    ora a:TRICK
    sta a:TRICK
    lda a:WING
    cmp a:HISTORY
    bne :+
    lda #8
    tsb a:TRICK
:
    lda a:ACT
    cmp #2
    bne :+
    lda #16
    tsb a:TRICK
:
    ldx a:TRICK
    lda policy,x
    and #1
    sta a:GAZE
    lda a:WING
    sta a:HISTORY
    lda #1
    sta a:MESSAGE
    jmp @update
@swap:
    bit #$8000
    bne :+
    jmp @frame
:
    lda a:HISTORY
    cmp #2
    bne :+
    lda #4
    sta a:MESSAGE
    jmp @update
:
    lda a:ACT
    and #1
    cmp a:WING
    beq :+
    lda #5
    sta a:MESSAGE
    jmp @update
:
    lda a:WING
    cmp a:GAZE
    bne @reveal
    lda a:ACT
    asl
    tax
    lda a:TRICK
    and #5
    asl
    sta a:CAUGHT_CUES,x
    lda a:MISSES
    cmp #$fffe
    beq :+
    inc a:MISSES
    inc a:FALLS,x
:
    lda #1
    sta a:CAN_UNDO
    lda #2
    sta a:MESSAGE
    jmp @update
@reveal:
    stz a:CAN_UNDO
    stz a:CUE_VISUAL
    lda #24
    sta a:APPLAUSE
    jsr remember
    inc a:ACT
    lda a:ACT
    cmp #3
    bne :+
    jsr file_score
:
    sep #$20
    .a8
    lda #2
    jsr send_audio
    rep #$20
    .a16
    lda #3
    sta a:MESSAGE
    lda #2
    sta a:HISTORY
@update:
    jsr paint
    jmp @frame
.endproc

.proc send_audio
    .a8
    pha
    lda a:BELL_EPOCH
    beq @done
    inc a
    bne :+
    inc a
:
    sta a:BELL_EPOCH
    pla
    sta a:$2141
    lda a:BELL_EPOCH
    sta a:$2140
    inc a:AUDIO_SENT
    rts
@done:
    pla
    rts
.endproc

.proc init_oam
    .a8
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
    lda #$aa                ; sprites 0..3 are 16x16 onscreen
    sta a:$2104
    ldx #31
@hi:
    stz a:$2104
    dex
    bne @hi
    rts
.endproc

.proc draw_sprites
    .a8
    stz a:$2102
    stz a:$2103
    ; Sprite 0: stagehand silk/bell marker over active wing (hidden at curtain/replay).
    lda a:REPLAY
    bne @hide0
    lda a:ACT
    cmp #3
    bcs @hide0
    lda #51
    ldx a:WING
    beq :+
    lda #189
:
    sta a:$2104
    lda #26
    ldx a:CUE_VISUAL
    cpx #1
    bne :+
    lda #31
:
    sta a:$2104
    lda #0
    cpx #2
    bne :+
    lda #2
:
    sta a:$2104
    lda #$30
    sta a:$2104
    bra @spr1
@hide0:
    stz a:$2104
    lda #240
    sta a:$2104
    stz a:$2104
    stz a:$2104
@spr1:
    ; Sprite 1: held sightline arrow from volunteer eyes to caught table.
    lda a:REPLAY
    bne @hide1
    lda a:ACT
    cmp #3
    bcs @hide1
    lda a:MESSAGE
    cmp #2
    bne @hide1
    lda #88
    ldx a:GAZE
    beq :+
    lda #152
:
    sta a:$2104
    lda #54
    sta a:$2104
    lda #4
    sta a:$2104
    lda #$30
    cpx #0
    beq :+
    lda #$70                ; H-flip arrow to point right
:
    sta a:$2104
    bra @spr2
@hide1:
    stz a:$2104
    lda #240
    sta a:$2104
    stz a:$2104
    stz a:$2104
@spr2:
    ; Sprite 2: visible reveal transformation burst over the transformed prop.
    lda a:REPLAY
    bne @hide2
    lda a:MESSAGE
    cmp #3
    bne @hide2
    lda a:ACT
    cmp #1
    beq @rev_left
    cmp #2
    beq @rev_right
    ; Act 3 curtain call applause flourish above center stage.
    lda #120
    sta a:$2104
    lda #22
    sta a:$2104
    bra @rev_tile
@rev_left:
    lda #51
    sta a:$2104
    lda #54
    sta a:$2104
    bra @rev_tile
@rev_right:
    lda #189
    sta a:$2104
    lda #54
    sta a:$2104
@rev_tile:
    lda #6
    sta a:$2104
    lda #$30
    sta a:$2104
    bra @high_oam
@hide2:
    stz a:$2104
    lda #240
    sta a:$2104
    stz a:$2104
    stz a:$2104
@high_oam:
    stz a:$2102
    lda #1
    sta a:$2103
    lda #$aa
    sta a:$2104
    stz a:$2104
    stz a:$2102
    stz a:$2103
    rts
.endproc
.proc remember
    .a16
    ; Freeze the successful cue and the actual pose before the next act.
    ; Open on the trick with the most catches. Later acts break ties.
    lda a:ACT
    asl
    tax
    ora a:GAZE
    sta a:SCENES,x
    lda a:TRICK
    and #5
    asl
    sta a:CUES,x
    ldy a:HIGHLIGHT
    lda a:FALLS,x
    cmp a:FALLS-2,y
    bcc :+
    inx
    inx
    stx a:HIGHLIGHT
:
    rts
.endproc
.proc fresh
    .a16
    stz a:REPLAY
    stz a:SHOW_CATCH
    stz a:CAN_UNDO
    stz a:CUE_VISUAL
    stz a:APPLAUSE
    stz a:FALLS
    stz a:FALLS+2
    stz a:FALLS+4
    lda #2
    sta a:HIGHLIGHT
    stz a:ACT
    stz a:WING
    stz a:GAZE
    stz a:MESSAGE
    stz a:MISSES
    lda #2
    sta a:HISTORY
    rts
.endproc
; Two independent records per volunteer. Lower scores win, so no sequence
; number is needed. Preserve the best slot until the new marker is complete.
.proc load_best
    .a16
    lda #$ffff
    sta a:BEST
    ldx #SAVE_START
    stx a:SAVE_SLOT
@slot:
    lda f:SAVE,x
    cmp #SAVE_MAGIC
    bne @next
    lda f:SAVE+2,x
    eor f:SAVE+SAVE_COMPLEMENT,x
    cmp #$ffff
    bne @next
    lda f:SAVE+2,x
    cmp a:BEST
    bcs @next
    sta a:BEST
    txa
    eor #SAVE_STRIDE
    sta a:SAVE_SLOT
@next:
    cpx #SAVE_START+SAVE_STRIDE
    beq @done
    ldx #SAVE_START+SAVE_STRIDE
    bra @slot
@done:
    rts
.endproc
.proc file_score
    .a16
    lda a:MISSES
    cmp a:BEST
    bcs @done
    ldx a:SAVE_SLOT
    lda #0
    sta f:SAVE,x
    lda a:MISSES
    sta f:SAVE+2,x
    eor #$ffff
    sta f:SAVE+SAVE_COMPLEMENT,x
    lda #SAVE_MAGIC
    sta f:SAVE,x
    jsr load_best
@done:
    rts
.endproc
; Read the nine-bit counters in pairs. The second read exposes one
; counter bit and seven open-bus bits.
.proc sample_hv
    .a8
    lda a:SLHV
    lda a:OPHCT
    sta a:HV_START,x
    lda a:OPHCT
    and #1
    sta a:HV_START+1,x
    lda a:OPVCT
    sta a:HV_START+2,x
    lda a:OPVCT
    and #1
    sta a:HV_START+3,x
    rts
.endproc
.proc paint
    .a16
    .i16
    ; Boot initializes even the offscreen rows. Live paints transmit just
    ; the interval containing changed scenery and captions.
    jsr plan_upload
    lda a:MAP_BYTES
    bne :+
    sep #$20
    .a8
    jsr draw_sprites
    rep #$20
    .a16
    rts
:
    ; MAP persists in WRAM. A HUD-only change needs neither the room copy
    ; nor a rewrite of every caption. Draw exactly the changed suffix/row.
    lda a:MAP_BEGIN
    beq @whole_scene
    cmp #20*64
    bne @hand_only
    jsr write_message
    lda #0
@clear_tail:
    cpy #21*64
    bcs @message_ready
    sta a:MAP,y
    iny
    iny
    bra @clear_tail
@message_ready:
    lda a:MAP_BYTES
    cmp #64
    bne @hand_only
    jmp @upload
@hand_only:
    ldy #22*64+4+2*(left_side-left)
    ldx #right_side
    lda a:WING
    bne :+
    ldx #left_side
:
    jsr line
    ; LEFT is one character shorter than RIGHT.
    cpy #22*64+4+2*(right_end-right)
    beq :+
    lda #0
    sta a:MAP,y
:
    jmp @upload
@whole_scene:
    ldx a:REPLAY
    beq @current
    lda a:SCENES-2,x
    ; A legal catch looks at the prop. A reveal looks away from it.
    ; The frozen act is identical and only the low gaze bit changes.
    eor a:SHOW_CATCH
    bra @pose
@current:
    lda a:ACT
    asl a
    ora a:GAZE
@pose:
    xba
    asl a
    asl a
    tay
    ldx #0
@room:
    lda scenery,y
    sta a:MAP,x
    iny
    iny
    inx
    inx
    cpx #1024
    bne @room
@clear:
    stz a:MAP,x
    inx
    inx
    cpx #2048
    bne @clear
    ldx #title
    lda a:REPLAY
    beq @title
    tax
    lda a:FALLS-2,x
    ldx #title
    cmp #0
    beq @title
    ldx #compare_hint
    lda a:SHOW_CATCH
    beq @title
    ldx #return_hint
@title:
    ldy #16*64+4
    jsr line
    lda a:REPLAY
    beq @live
    jsr review
    jmp @upload
@live:
    lda a:ACT
    asl a
    tax
    lda acts,x
    tax
    ldy #18*64+4
    jsr line
    jsr write_message
    lda a:ACT
    cmp #3
    beq @record
    ldx #left
    lda a:WING
    beq :+
    ldx #right
:
    ldy #22*64+4
    jsr line
    ldx #hints
    ldy #24*64+4
    jsr line
    ldx #controls
    ldy #26*64+4
    jsr line
    bra @upload
@record:
    ; This show's result first, then the best show kept in SRAM.
    ldx #this_recovered
    lda a:MISSES
    bne :+
    ldx #this_spotless
:
    ldy #22*64+4
    jsr line
    ldx #recovered
    lda a:BEST
    bne :+
    ldx #spotless
:
    ldy #24*64+4
    jsr line
    ldx #replay_hint
    ldy #26*64+4
    jsr line
@upload:
    sep #$20
    .a8
    lda a:$0010
    beq @setup
    ; The fresh VBlank used by this DMA is also an input field.
    jsr pad_edge
    .a16
    sta a:PAINT_EDGE
    sep #$20
    .a8
@setup:
    ldx #0
    jsr sample_hv
    rep #$20
    .a16
    lda a:MAP_BEGIN
    lsr a
    sta VMADD
    lda a:MAP_BEGIN
    clc
    adc #MAP
    sta a:$4302
    lda a:MAP_BYTES
    sta a:$4305
    ; Channel zero retains mode 1, $2118 and bank zero from tile DMA.
    ; VRAM word increment remains one after the high byte.
    sep #$20
    .a8
    lda #1
    sta a:$420b
    ldx #HV_END-HV_START
    jsr sample_hv
    jsr draw_sprites
.ifdef STAGE_OVERLOAD_QUEUE
    rep #$20
    .a16
    lda a:$0010
    beq @cosmetic_done
    lda a:MAP_BYTES
    cmp #1024
    bcc @cosmetic_fit
    ; Planted oversized 5,632-byte cosmetic queue exceeds VBlank alongside heavy
    ; scene DMA: defer before a missed pad edge, torn scene or VBlank overrun.
    inc a:COSMETIC_DEFERRED
    bra @cosmetic_done
@cosmetic_fit:
    ; Next scene light update has VBlank margin: run a bounded 256-byte cosmetic
    ; transfer to offscreen row 28 and re-latch HV_END.
    lda #$0380
    sta VMADD
    lda #MAP
    sta a:$4302
    lda #256
    sta a:$4305
    sep #$20
    .a8
    lda #1
    sta a:$420b
    ldx #HV_END-HV_START
    jsr sample_hv
    rep #$20
    .a16
    inc a:COSMETIC_RUNS
    lda a:ACT
    sta a:COSMETIC_EPOCH
@cosmetic_done:
    sep #$20
    .a8
.endif
    lda #$0f
    sta INIDISP
    rep #$20
    .a16
    rts
.endproc
.proc review
    .a16
    ldx a:REPLAY
    lda acts-2,x
    tax
    ldy #18*64+4
    jsr line
    ldx a:REPLAY
    lda a:SHOW_CATCH
    beq @success
    lda a:CAUGHT_CUES-2,x
    tax
    lda cues,x
    tax
    ldy #20*64+4
    jsr line
    ldx a:REPLAY
    lda a:SCENES-2,x
    and #1
    ldx #caught_right
    cmp #0
    beq :+
    ldx #caught_left
:
    ldy #22*64+4
    jsr line
    ldx #caught_hand
    bra @ending
@success:
    lda a:CUES-2,x
    tax
    lda cues,x
    tax
    ldy #20*64+4
    jsr line
    ldx a:REPLAY
    lda a:FALLS-2,x
    beq @clean
    lda flubs-2,x
    bra @tell
@clean:
    lda reveals-2,x
@tell:
    tax
    ldy #22*64+4
    jsr line
    ldx a:REPLAY
    lda endings-2,x
    tax
@ending:
    ldy #24*64+4
    jsr line
    ldx #review_hint
    ldy #26*64+4
    jmp line
.endproc
; The map uses 64 bytes per row. Scene rows 0..15 depend on act and
; gaze. Row 20 depends on the message and row 22 on the hand. Act
; transitions can also replace the best score and erase both control rows.
.proc plan_upload
    .a16
    stz a:MAP_BEGIN
    lda a:$0010
    bne @live
    lda #2048
    bra @remember
@live:
    lda a:ACT
    cmp a:PAINTED_ACT
    beq @same_act
    lda #27*64
    bra @count
@same_act:
    ; Select the first and last changed sections independently, since a
    ; cue or encore can change several fields in one controller edge.
    lda a:GAZE
    cmp a:PAINTED_GAZE
    bne @end
    lda #20*64
    sta a:MAP_BEGIN
    lda a:MESSAGE
    cmp a:PAINTED_MESSAGE
    bne @end
    lda #22*64+4+2*(left_side-left)
    sta a:MAP_BEGIN
    lda a:WING
    cmp a:PAINTED_WING
    bne @end
    stz a:MAP_BYTES
    rts
@end:
    lda a:WING
    cmp a:PAINTED_WING
    beq :+
    lda #22*64+4+2*(right_end-right)
    bra @size
:
    lda a:MESSAGE
    cmp a:PAINTED_MESSAGE
    beq :+
    lda #21*64
    bra @size
:
    lda #16*64
@size:
    sec
    sbc a:MAP_BEGIN
@count:
    cmp a:ACTIVE_PEAK
    bcc @remember
    sta a:ACTIVE_PEAK
@remember:
    sta a:MAP_BYTES
    lda a:ACT
    sta a:PAINTED_ACT
    lda a:GAZE
    sta a:PAINTED_GAZE
    lda a:MESSAGE
    sta a:PAINTED_MESSAGE
    lda a:WING
    sta a:PAINTED_WING
    rts
.endproc
.proc write_message
    .a16
    lda a:MESSAGE
    asl a
    tax
    lda messages,x
    tax
    ldy #20*64+4
    jmp line
.endproc
.proc line
    .a16
@char:
    lda a:0,x
    and #255
    beq @done
    cmp #32
    bne :+
    lda #64
:
    sec
    sbc #64
    sta a:MAP,y
    iny
    iny
    inx
    bra @char
@done:
    rts
.endproc
.include "pad_map.inc"
.include "station_audio.inc"
rti_stub: rti
acts: .word bird,glove,chair,bows
cues: .word silk_l,silk_r,0,0,bell_l,bell_r
reveals: .word bird_clean,glove_clean,chair_clean
flubs: .word bird_flub,glove_flub,chair_flub
endings: .word bird_end,glove_end,chair_end
replay_hint: .asciiz "A REPLAY THE TRICKS"
review_hint: .asciiz "A NEXT   B BACK   SELECT NEW"
compare_hint: .asciiz "X SEE THE LAST CATCH"
return_hint: .asciiz "X BACK TO THE REVEAL"
caught_left: .asciiz "EYES LEFT   SWAP LEFT"
caught_right: .asciiz "EYES RIGHT   SWAP RIGHT"
caught_hand: .asciiz "THEY SAW YOUR HAND"
silk_l: .asciiz "YOUR CUE   SILK ON THE LEFT"
silk_r: .asciiz "YOUR CUE   SILK ON THE RIGHT"
bell_l: .asciiz "YOUR CUE   BELL ON THE LEFT"
bell_r: .asciiz "YOUR CUE   BELL ON THE RIGHT"
bird_clean: .asciiz "THE BIRD SLIPPED THE CAGE"
bird_flub: .asciiz "THE CROWD SAW THE STRING"
bird_end: .asciiz "THE BIRD TOOK A BOW ANYWAY"
glove_clean: .asciiz "A GLOVE FLEW TO THE BALCONY"
glove_flub: .asciiz "A BOY SHOUTED WRONG HAND"
glove_end: .asciiz "FIVE FINGERS WAVED GOODBYE"
chair_clean: .asciiz "NOBODY SAT IN THE CHAIR"
chair_flub: .asciiz "WE ALL HEARD THE CHAIR CREAK"
chair_end: .asciiz "NOBODY STOOD UP AND CLAPPED"
messages: .word lesson,watch,caught,clear,waiting,wrong,undone
title: .asciiz "THE VANISHING ACT"
bird: .asciiz "THE WOODEN BIRD   LEFT TABLE"
glove: .asciiz "THE LOST GLOVE   RIGHT TABLE"
chair: .asciiz "THE EMPTY CHAIR   LEFT TABLE"
bows: .asciiz "CURTAIN CALL   SELECT ENCORE"
lesson: .asciiz "CUE ONE SIDE  SWAP THE OTHER"
watch: .asciiz "WATCH THE VOLUNTEER EYES"
waiting: .asciiz "GIVE THE VOLUNTEER A CUE"
wrong: .asciiz "PROP IS ON THE OTHER TABLE"
caught: .asciiz "CAUGHT  L UNDO OR CUE AGAIN"
clear: .asciiz "THE HAND WAS QUICKER"
undone: .asciiz "MOVE UNDONE  TRY ANOTHER CUE"
this_spotless: .asciiz "THIS SHOW   NO CAUGHT SWAPS"
this_recovered: .asciiz "THIS SHOW   RECOVERED"
spotless: .asciiz "BEST SHOW   NO CAUGHT SWAPS"
recovered: .asciiz "BEST SHOW   RECOVERED"
left: .byte "YOUR HAND   "
left_side: .asciiz "LEFT"
right: .byte "YOUR HAND   "
right_side: .byte "RIGHT"
right_end: .byte 0
.assert right_side-right = left_side-left, error, "hand suffixes must align"
.assert right_end-right_side = 5, error, "hand upload covers five cells"
hints: .asciiz "LEFT RIGHT MOVE   B SWAP"
controls: .asciiz "A SILK  Y BELL  SELECT RESET"
.byte "TOKENS4SNES-STAGE",0
policy: .res 32
palette: .res 32
scenery: .res 8192
tiles: .res 8192
sprite_tiles: .res 768
.segment "SAVE_LAYOUT"
.byte "T4SR",1,2
.faraddr SAVE+SAVE_START
.word SAVE_STRIDE,SAVE_COMPLEMENT+2
.byte 2
.segment "HEADER"
.byte "THE VANISHING ACT    "
.byte $20,2,5,3,1,0,0
.word 0,0
.segment "VECTORS"
.word 0,0,rti_stub,rti_stub,rti_stub,rti_stub,0,rti_stub
.word 0,0,rti_stub,0,rti_stub,rti_stub,reset,rti_stub
