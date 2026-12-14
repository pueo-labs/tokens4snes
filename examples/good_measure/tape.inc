; The deck borrows the full concert score and the studio mix. It never
; advances the evening, pushes a recipe or runs the applause transition.
.proc tape_start
    .a8
    .i16
    lda z:EPOCH
    bne :+
    rts
:
    jsr band_stop
    ldx #RECIPE_BYTES-1
@save:
    lda a:RECIPE,x
    sta a:DRAFT,x
    dex
    bpl @save
    jsr recall_song
    jsr compile
    jsr band_load
    stz z:VENUE
    stz z:POSE
    stz z:HAND_TIMER
    stz z:TAPE_PHASE
    lda #120
    sta z:TAPE_WAIT
    lda #TAPE_CARD
    sta z:CARD
    lda #$ff
    sta z:SHOWN_ROOM
    rts
.endproc

.proc tape_tick
    .a8
    .i16
    lda z:PAD+1
    bit #$80
    bne @close
    lda z:TAPE_PHASE
    cmp #1
    beq @music
    dec z:TAPE_WAIT
    bne @done
    lda z:TAPE_PHASE
    bne @close
    inc z:TAPE_PHASE
    jmp band_play
@music:
    lda z:ENDED
    beq @done
    inc z:TAPE_PHASE
    lda #180
    sta z:TAPE_WAIT
@done:
    rts
@close:
    jsr band_stop
    ldx #RECIPE_BYTES-1
@restore:
    lda a:DRAFT,x
    sta a:RECIPE,x
    dex
    bpl @restore
    ; Restore the compiler's scratch fields and retire any interrupted
    ; notebook audition so its page can turn when the book closes.
    jsr clear_song
    stz z:SKETCHED
    lda #3
    sta z:CARD
    lda #$ff
    sta z:SHOWN_ROOM
    rts
.endproc

.proc draw_tape
    .a8
    .i16
    lda #20
    ldx #label
    jsr ink_line
    lda #22
    sta z:ROW
    lda #PAL_GOLD
    sta z:PAL
    jsr page_ready
    lda #25
    sta z:ROW
    lda #PAL_INK
    sta z:PAL
    ldx #leader
    lda z:TAPE_PHASE
    beq @show
    ldx #tail
    cmp #2
    beq @show
    jsr buf_start
    ldx #playing
    jsr buf_cstr
    lda z:BAND_BAR
    inc a
    jsr buf_num
    jsr buf_show
    bra @keys
@show:
    jsr show_cstr
@keys:
    lda #26
    ldx #stop
    jmp ink_line
label:   .asciiz "[O-----O]  STUDIO TAPE"
leader:  .asciiz "LEAD IN"
playing: .asciiz "PLAYING   BAR "
tail:    .asciiz "TAIL"
stop:    .asciiz "B STOP"
.endproc
