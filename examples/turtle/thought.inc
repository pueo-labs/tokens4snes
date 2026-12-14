; Native pond narrator. The frozen pencil and the last kept visit must name
; opposite shores at the same east log. Only an explicitly kept fact is saved.
LIVE_FINISHED=$7e3520
LIVE_PAIR=$7e3522
LIVE_END=$7e3524
LIVE_STACK=$7e3528
LIVE_IDS=$7e352a
LIVE_PROMPT=$7e3540
LIVE_GAME=$7e3580
IRQ_GAME=$7e3600
NMI_COUNT=$7e3670
NMI_EDGES=$7e3672
NMI_MOVES=$7e3674
STOP_ACTION=$7e3676
STOP_REASON=$7e3678
SITE_EPOCH=$7e367a
PENCIL_EPOCH=$7e367c
FROZEN_SITE=$7e367e
FROZEN_DAY=$7e3680
FROZEN_FACT=$7e3682
PENDING_THOUGHT=$7e3684
FIRST_MODE=$7e3688
THOUGHT_SHOWN=$7e368a
SHOW_WAIT=$7e368c
PAD_HEAD=$7e3690
PAD_TAIL=$7e3692
PAD_PEAK=$7e3694
PAD_OVERFLOW=$7e3696
DISPLAY_SLOT=$7e3698
DISPLAY_DATA=$7e36a0
PAD_FIFO=$7e3700
PAD_CONSUMED=$7e369a
.proc thought_boot
    .a16
    lda #0
    ldx #$16
@clear:
    sta f:NMI_COUNT,x
    dex
    dex
    bpl @clear
    sta f:FIRST_MODE
    sta f:THOUGHT_SHOWN
    sta f:SHOW_WAIT
    sta f:LIVE_FINISHED
    sta f:LIVE_IDS
    sta f:LIVE_IDS+2
    rts
.endproc
.proc thought_walk
    .a16
    lda a:POS
    pha
.include "step.inc"
@body:
    pla
    cmp #200
    bcc @outside
    lda a:POS
    cmp #200
    bcs @done
    bra @cross
@outside:
    lda a:POS
    cmp #200
    bcc @done
@cross:
    lda f:SITE_EPOCH
    inc a
    sta f:SITE_EPOCH
@done:
    rts
.endproc
.proc thought_valid
    .a16
    lda a:DIVE
    bne @no
    lda a:VIDEO_MODE
    cmp #1
    bne @no
    lda a:POS
    cmp #200
    bcc @no
    lda a:ARRIVAL
    clc
    adc #4
    cmp a:DRAFT
    bne @no
    lda a:HISTORY
    and #255
    cmp #4
    bcc @no
    cmp #6
    bcs @no
    cmp a:DRAFT
    beq @no
    lda f:SITE_EPOCH
    cmp f:PENCIL_EPOCH
    bne @no
    sec
    rts
@no:
    clc
    rts
.endproc
.proc thought_request
    .a16
    lda #0
    sta f:LIVE_IDS
    sta f:LIVE_IDS+2
    sta f:FIRST_MODE
    sta f:THOUGHT_SHOWN
    sta f:SHOW_WAIT
    sta f:NMI_COUNT
    sta f:NMI_EDGES
    sta f:NMI_MOVES
    sta f:STOP_ACTION
    sta f:STOP_REASON
    sta f:PAD_HEAD
    sta f:PAD_TAIL
    sta f:PAD_PEAK
    sta f:PAD_OVERFLOW
    sta f:PAD_CONSUMED
    sta f:DISPLAY_SLOT
    jsr thought_pose
    lda #4
    sta a:STATUS
    jsr thought_valid
    bcs @evidence
    lda #4
    sta f:LIVE_FINISHED
    jsr ui
    rts
@evidence:
    lda f:SITE_EPOCH
    sta f:FROZEN_SITE
    lda a:DAY
    sta f:FROZEN_DAY
    lda a:DRAFT
    sta f:FROZEN_FACT
    lda a:HISTORY
    and #1
    sta f:LIVE_PAIR
    beq :+
    ldx #34
    bra @context
:
    ldx #0
@context:
    lda prompts,x
    sta a:$1f4e
    inc a
    sta f:LIVE_END
    ldy #0
@ids:
    lda prompts+2,x
    phx
    tyx
    sta f:LIVE_PROMPT,x
    plx
    inx
    inx
    iny
    iny
    cpy #32
    bne @ids
    lda #1
    sta f:LIVE_FINISHED
    jsr ui
    ldx #0
@snapshot:
    lda a:LAST_PAD,x
    sta f:LIVE_GAME,x
    inx
    inx
    cpx #DIVE_LAST+2-LAST_PAD
    bne @snapshot
    tsc
    sta f:LIVE_STACK
    stz a:$1f46
    stz a:$1f4a
    stz a:$0004
    lda #1
    sta a:$1f48
    lda #$ffff
    sta a:$1f4c
    lda #$0080
    sta f:$7e3204
    lda #$2100
    tcd
    phk
    plb
    sep #$20
    .a8
    lda #$81
    sta NMITIMEN
    jml f:$808000
.endproc
.include "scene_live_choose.inc"
; Called at a kernel row boundary when the NMI has queued a controller
; sample. Borrow and restore the interrupted kernel's low scratch exactly.
.proc thought_service
    php
    rep #$30
    .a16
    .i16
    phx
    phy
    phd
    phb
    phk
    plb
    lda #0
    tcd
    ldx #0
@borrow:
    lda a:LAST_PAD,x
    sta f:IRQ_GAME,x
    lda f:LIVE_GAME,x
    sta a:LAST_PAD,x
    inx
    inx
    cpx #DIVE_LAST+2-LAST_PAD
    bne @borrow
@consume:
    lda f:PAD_TAIL
    cmp f:PAD_HEAD
    bne :+
    jmp @give
:
    tax
    inc a
    inc a
    and #30
    pha
    lda f:PAD_FIFO,x
    tax
    pla
    sta f:PAD_TAIL
    inc a:FRAME
    lda f:PAD_CONSUMED
    inc a
    sta f:PAD_CONSUMED
    txa
    eor a:LAST_PAD
    stx a:LAST_PAD
    and a:LAST_PAD
    sta a:HELD
    lda a:HELD
    bit #$0f00
    beq :+
    lda f:NMI_EDGES
    inc a
    sta f:NMI_EDGES
:
    jsr echo
    lda a:STEPS
    pha
    jsr thought_walk
    pla
    cmp a:STEPS
    beq :+
    lda f:NMI_MOVES
    inc a
    sta f:NMI_MOVES
:
    jsr thought_pose
    lda a:HELD
    and #$b080              ; B, Start, Select or A interrupts the thought
    beq @place
    ; Judge the chord on the sampled field, before the thought winds down.
    ldx a:LAST_PAD
    cpx #$1000
    beq :+
    and #$efff
:
    ora f:STOP_ACTION
    sta f:STOP_ACTION
    lda #3
    bra @stop
@place:
    lda f:SITE_EPOCH
    cmp f:FROZEN_SITE
    bne :+
    jmp @consume
:
    lda #5
@stop:
    sta f:STOP_REASON
    lda #1
    sta f:$7e3205
    jmp @consume
@give:
    ldx #0
@restore:
    lda a:LAST_PAD,x
    sta f:LIVE_GAME,x
    lda f:IRQ_GAME,x
    sta a:LAST_PAD,x
    inx
    inx
    cpx #DIVE_LAST+2-LAST_PAD
    bne @restore
    plb
    pld
    ply
    plx
    plp
    rtl
.endproc
.proc thought_pose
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
    lda shoreline,x
    sec
    sbc #12
    pha
    rep #$20
    .a16
    lda f:DISPLAY_SLOT
    eor #4
    tax
    sep #$20
    .a8
    pla
    sta f:DISPLAY_DATA+1,x
    lda a:POS
    sec
    sbc #8
    sta f:DISPLAY_DATA,x
    lda a:LAST_PAD+1
    and #3
    beq @idle
    cmp #3
    beq @idle
    lda a:FRAME
    and #8
    lsr
    bra @tile
@idle:
    lda #0
@tile:
    sta f:DISPLAY_DATA+2,x
    lda a:FACE
    ora #$30
    sta f:DISPLAY_DATA+3,x
    rep #$20
    .a16
    txa
    sta f:DISPLAY_SLOT
    rts
.endproc
thought_cancel:
    rep #$30
    .a16
    .i16
    lda f:STOP_REASON
    bne thought_restore
    lda #5
    bra thought_restore
thought_done:
    rep #$30
    .a16
    .i16
    lda #2
thought_restore:
    tax
    sep #$20
    .a8
    lda #1
    sta f:$004200
    ; Drain any last physical sample before restoring the main game. No new
    ; sample can arrive after disabling NMI, including at a token boundary.
    lda f:PAD_HEAD
    cmp f:PAD_TAIL
    beq :+
    jsl f:$8f800c
:
    rep #$30
    .a16
    .i16
    phk
    plb
    lda f:LIVE_STACK
    tcs
    lda #0
    tcd
    txa
    pha
    ldx #0
@bank:
    lda f:LIVE_GAME,x
    sta a:LAST_PAD,x
    inx
    inx
    cpx #DIVE_LAST+2-LAST_PAD
    bne @bank
    pla
    cmp #2
    bne @reject
    lda f:STOP_REASON
    bne @reject
    jsr thought_valid
    bcc @stale
    lda a:DAY
    cmp f:FROZEN_DAY
    bne @stale
    lda a:DRAFT
    cmp f:FROZEN_FACT
    bne @stale
    lda f:SITE_EPOCH
    cmp f:FROZEN_SITE
    bne @stale
    lda #2
    bra @publish
@stale:
    lda #5
@reject:
    pha
    lda #0
    sta f:LIVE_IDS
    sta f:LIVE_IDS+2
    pla
@publish:
    sta f:LIVE_FINISHED
    lda #2
    sta f:SHOW_WAIT
    lda f:STOP_ACTION
    bit #$8000
    bne @paint
    bit #$1000
    beq :+
    jsr enter_next
    bra @paint
:
    bit #$2000
    beq :+
    stz a:HISTORY_VIEW
    lda #3
    sta a:STATUS
    bra @paint
:
    bit #$0080
    beq @paint
    jsr observe
@paint:
    ; Finish text and OAM writes during a complete VBlank. Preserve the
    ; first controller edge after the kernel transition for the normal loop.
    sep #$20
    .a8
    lda #$8f
    sta INIDISP
    rep #$20
    .a16
    lda #1
    sta a:FLIP_PENDING
    jsr ui
    jsr sprite
    rts
.proc thought_departed
    .a16
    lda f:SHOW_WAIT
    beq :+
    dec a
    sta f:SHOW_WAIT
    bne :+
    lda f:LIVE_FINISHED
    sta f:THOUGHT_SHOWN
:
    lda a:STATUS
    cmp #4
    bne @done
    lda f:LIVE_FINISHED
    cmp #2
    bne @done
    lda f:FROZEN_SITE
    cmp f:SITE_EPOCH
    beq @done
    lda #5
    sta f:LIVE_FINISHED
    lda #0
    sta f:LIVE_IDS
    sta f:LIVE_IDS+2
    jsr ui
@done:
    rts
.endproc
.proc thought_caption
    .a16
    ldx #needs
    lda f:LIVE_FINISHED
    cmp #1
    bne :+
    ldx #working
    rts
:
    cmp #3
    bne :+
    ldx #folded
    rts
:
    cmp #5
    bne :+
    ldx #gone
    rts
:
    cmp #2
    bne @done
    ldy #0
    lda f:LIVE_IDS
    cmp live_vocab
    beq :+
    iny
    iny
    iny
    iny
:
    lda f:LIVE_IDS+2
    cmp live_vocab+4
    beq :+
    iny
    iny
:
    lda lines,y
    tax
@done:
    rts
.endproc
needs: .asciiz "KEEP BOTH ROUTES ON TWO DAYS"
working: .asciiz "POND THOUGHT   WALK OR WAIT"
folded: .asciiz "THOUGHT LET GO"
gone: .asciiz "THE MOMENT HAS PASSED"
think_hint: .asciiz "Y THINK  START KEEP  B UNDO"
thinking_hint: .asciiz "WALK THE BANK   B TO STOP"
lines: .addr i_play,i_want,we_play,we_want
i_play: .asciiz "I PLAY WHERE TWO PATHS MEET"
i_want: .asciiz "I WANT TO COME HERE AGAIN"
we_play: .asciiz "WE PLAY WHERE TWO PATHS MEET"
we_want: .asciiz "WE WANT TO COME HERE AGAIN"
reed_first: .asciiz "FIRST REEDS   NOW CLOVER"
clover_first: .asciiz "FIRST CLOVER   NOW REEDS"
recall_keys: .asciiz "Y THINK AGAIN   START KEEP"
.byte "TURTLE-LIVE-PROMPTS",0
prompts: .res 68
live_vocab: .res 8
