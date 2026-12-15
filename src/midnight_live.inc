; Persistent radio state lives outside the model's layer scratch.
; 0 idle, 1 waiting, 2 live fragment ready, 3 cancelled.
VOICE_LEN = $7e3306
VOICE_TEXT = $7e3340
CUE_EPOCH = $7e33c0
ARCHIVE_MODE = $7e33c2
; 28 BG3 words: LIVE, one space and 23 generated tiles end at column 29.
VOICE_ROW = VOICE_TEXT-10
.include "radio_sampler.inc"
RADIO_DP = $0300
RT_FRAGMENT_CAP = 2
.include "story_runtime.inc"
RADIO_ID = $7e33e0
RADIO_EPOCH = $7e33e2

; X tunes the receiver. Install the resident bank only on the first listen.
; After boot both commands are single mailbox writes. The SPC owns the voice.
.proc tune_receiver
    .a8
    .i16
    lda f:CUE_EPOCH
    bne @send
    jsr install_station_audio
    beq @done
@send:
    inc a
    bne :+
    inc a
:
    sta f:CUE_EPOCH
    lda #3
    sta a:$2141
    lda f:CUE_EPOCH
    sta a:$2140
@done:
    rts
.endproc

.proc mute_receiver
    .a8
    lda f:CUE_EPOCH
    beq @done
    inc a
    bne :+
    inc a
:
    sta f:CUE_EPOCH
    stz a:$2141
    sta a:$2140
@done:
    rts
.endproc

.proc request_voice
    .a16
    lda a:PREV
    sta f:$7e3312
    lda a:CLUE
    sta f:$7e3300
    beq @seed
    ; Tune the service pulses at a different beam phase for another model draw.
    lda f:$7e3310
    and #127
    sta f:PULSE_SEED
    xba
    ora f:PULSE_SEED
    eor #$ace1
@seed:
    sta f:PULSE_SEED
    sta f:PULSE_STATE
    lda a:PICK
    sta f:$7e3302
    lda #1
    sta f:VOICE
    lda #0
    sta f:VOICE_LEN
    sta f:AIR_COUNT
    sta f:$7e33c6
    sta f:VISIBLE_PIECE
    ldx #56
@clear:
    sta f:VOICE_ROW,x
    dex
    dex
    bpl @clear
    ldx #6
@label:
    lda live_tiles,x
    sta f:VOICE_ROW,x
    dex
    dex
    bpl @label
    jsr repaint
    sep #$20
    .a8
    jsr tune_receiver
    rep #$30
    .a16
    .i16
    lda #RADIO_DP
    tcd
    jsl f:$008009
    sta z:RT_PROMPT_ADDR
    stz z:RT_PROMPT_BANK
    stx z:RT_PROMPT_LEN
    sty z:RT_OUTPUT_LIMIT
    jsr rt_begin_job
    bcs @cancel
    lda z:RT_EPOCH
    sta f:RADIO_EPOCH
@step:
    jsr rt_step
    lda f:$7e3205
    and #255
    bne @cancel
    lda f:RADIO_EPOCH
    jsr rt_get_fragment
    cmp #2
    bne @cancel
    jsr receive_piece
    lda z:RT_STATE
    cmp #RT_DONE
    beq @done
    sep #$20
    .a8
    lda #$81
    sta f:$004200
    lda f:$7e3205
    rep #$20
    .a16
    and #255
    bne @cancel
    bra @step
@cancel:
    jmp cancel_voice
@done:
    jmp return_voice
.endproc

live_tiles: .word $200c,$2009,$2016,$2005

; Run one position. The first call restores the fixed prompt's KV prefix.
; The kernel returns directly from its classifier with the new ID at $1f48.
.proc rt_advance
    .a16
    .i16
    phb
    lda z:RT_GENERATED
    bne @resume
    lda z:RT_ACTIVE_LEN
    asl a
    dec a
    dec a
    tay
    lda [RT_ACTIVE_ADDR],y
    tax
    ldy z:RT_ACTIVE_LEN
    jsl f:$008006
    bra @piece
@resume:
    jsl f:$00800c
@piece:
    rep #$30
    .a16
    .i16
    plb
    lda #RADIO_DP
    tcd
    lda f:$7e3205
    and #255
    sta z:RT_CANCEL_REQ
    lda a:$1f48
    sta f:RADIO_ID
    lda #2
    clc
    rts
.endproc

; Only an epoch-checked, consumed token reaches the log and the BG3 row.
.proc receive_piece
    .a16
    .i16
    phb
    phk
    plb
    lda f:AIR_COUNT
    cmp #8
    bcs :+
    inc a
    sta f:AIR_COUNT
    dec a
    asl a
    tax
    lda f:RADIO_ID
    sta f:AIR_IDS,x
:
    lda f:RADIO_ID
    asl a
    tax
    lda display_offsets,x
    tay
    lda display_pieces,y
    and #255
    bne :+
    jmp @return
:
    ; X indexes output words. Y walks the length-prefixed token piece.
    clc
    adc f:VOICE_LEN
    cmp #24
    bcc :+
    lda #23
:
    asl a
    pha
    lda f:VOICE_LEN
    asl a
    tax
@letter:
    txa
    cmp 1,s
    beq @complete
    iny
    lda display_pieces,y
    and #255
    ora #$2000
    sta f:VOICE_TEXT,x
    inx
    inx
    bra @letter
@complete:
    pla
    lsr a
    cmp f:VOICE_LEN
    beq @return
    sta f:VOICE_LEN
    lda f:VISIBLE_PIECE
    bne @transfer
    ; Leading spaces stay in the received text but do not replace the tuning hint.
@ink:
    dex
    dex
    lda f:VOICE_TEXT,x
    and #31
    bne @transfer
    cpx #0
    bne @ink
    bra @return
@transfer:
    ; The controller NMI owns the cursor. On intermediate pieces re-enable NMI
    ; while waiting for VBlank so beam sweep and cancel remain responsive; on the
    ; final committed piece keep NMI paused straight into return_voice.
    sep #$20
    .a8
    lda z:RT_STATE
    cmp #RT_DONE
    beq @active
    lda #$81
    sta f:$004200
@active:
    lda a:$4212
    bmi @active
@blank:
    lda a:$4212
    bpl @blank
    lda f:$7e3205
    beq :+
    rep #$20
    .a16
    plb
    rts
:
    .a8
    ; Channel zero belongs to model prefix restores and scene repaints.
    ; Channel one transfers this stable WRAM row to alternating VRAM ports.
    lda #$80
    sta VMAIN
    lda #<VOICE_ROW
    sta a:$4312
    lda #>VOICE_ROW
    sta a:$4313
    lda #^VOICE_ROW
    sta a:$4314
    rep #$20
    .a16
    lda #$1801
    sta a:$4310
    lda #56
    sta a:$4315
    lda #$0662
    sta VMADD
    sep #$20
    .a8
.ifdef CAPE_HV_TRACE
    jsr cape_dma_start
.endif
    lda #2
    sta a:$420b
.ifdef CAPE_HV_TRACE
    jsr cape_dma_end
.endif
    rep #$20
    .a16
    lda f:VOICE_LEN
    sta f:VISIBLE_PIECE
@return:
    plb
    rts
.endproc

.ifdef CAPE_HV_TRACE
.proc cape_dma_start
    .a8
    lda f:$00213f
    lda f:$002137
    lda f:$00213c
    sta f:$7e3828
    lda f:$00213c
    and #1
    sta f:$7e3829
    lda f:$00213d
    sta f:$7e382a
    lda f:$00213d
    and #1
    sta f:$7e382b
    rts
.endproc

.proc cape_dma_end
    .a8
    lda f:$002137
    lda f:$00213c
    sta f:$7e382c
    lda f:$00213c
    and #1
    sta f:$7e382d
    lda f:$00213d
    sta f:$7e382e
    lda f:$00213d
    and #1
    sta f:$7e382f
    rep #$20
    .a16
    lda f:$7e3810
    inc a
    sta f:$7e3810
    lda f:$7e382e
    cmp #225
    bcs @in_vb
    lda f:$7e381e
    inc a
    sta f:$7e381e
    bra @done
@in_vb:
    cmp f:$7e3816
    bcc @done
    bne @store
    lda f:$7e382c
    cmp f:$7e3818
    bcc @done
@store:
    lda f:$7e382a
    sta f:$7e3812
    lda f:$7e3828
    sta f:$7e3814
    lda f:$7e382e
    sta f:$7e3816
    lda f:$7e382c
    sta f:$7e3818
@done:
    sep #$20
    .a8
    rts
.endproc
.endif

.proc return_voice
    rep #$30
    .a16
    .i16
    ldx #$01ff
    txs
    phk
    plb
    lda #0
    tcd
    lda #2
    sta f:VOICE
    jmp restore_watch
.endproc

.proc cancel_voice
    rep #$30
    .a16
    .i16
    ldx #$01ff
    txs
    phk
    plb
    lda #RADIO_DP
    tcd
    jsr rt_cancel
    lda #0
    tcd
    sta f:VOICE_LEN
    sta f:VISIBLE_PIECE
    sta f:RADIO_ID
    sta f:AIR_COUNT
    ldx #46
@discard:
    sta f:VOICE_TEXT,x
    dex
    dex
    bpl @discard
    lda #3
    sta f:VOICE
.endproc
restore_watch:
    sep #$20
    .a8
    jsr mute_receiver
    lda #1
    sta NMITIMEN
    rep #$30
    .a16
    .i16
    lda #2
    sta a:PAGE
    lda f:$7e3300
    sta a:CLUE
    lda f:$7e3302
    sta a:PICK
    lda f:$7e3205
    and #255
    cmp #2
    bne @pad
    jsr file_night
    lda a:PICK
    clc
    adc #3
    sta a:PAGE
    stz a:PICK
    stz a:ARCHIVE
    lda #0
    sta f:VOICE
@pad:
    lda #$ffff
    sta a:PREV
    jsr repaint
    .a8
@visible:
    lda a:$4212
    bmi @visible
@blank:
    lda a:$4212
    bpl @blank
    lda f:VOICE
    cmp #2
    bne @poll
    lda #1
    sta a:$0010
@poll:
    jmp poll_watch

.proc draw_voice
    .a16
    .i16
    lda a:PAGE
    cmp #2
    beq :+
    rts
:
    lda f:VOICE
    cmp #1
    bne @status
    ; While the model runs, B skips the relay and Y plays the lamp challenge.
    ; The NMI draws the lamp's progress mark at column 29 of the hint row.
    ldx #20*64+4
    ldy #flash_hint
    jsr put_caption
    ldx #26*64+4
    lda #0
@clear_footer:
    sta a:SHADOW,x
    inx
    inx
    cpx #26*64+60
    bne @clear_footer
    ldx #26*64+4
    ldy #receiving_footer
    jsr put_caption
@status:
    lda f:VOICE
    asl a
    tax
    ldy voice_labels,x
    cpx #0
    bne :+
    lda a:CLUE
    beq :+
    ldy #tune_pulses
:
    cpx #4
    bne :+
    lda f:VISIBLE_PIECE
    bne :+
    ldy #no_line
:
    ldx #19*64+4
    jsr put_caption
    lda f:VOICE
    cmp #2
    bne @done
    lda f:VISIBLE_PIECE
    beq @done
    ldx #0
@copy:
    txa
    lsr a
    cmp f:VOICE_LEN
    bcs @done
    lda f:VOICE_TEXT,x
    ora #$2000
    sta a:SHADOW+19*64+14,x
    inx
    inx
    bra @copy
@done:
    rts
; Copy one zero-terminated caption at Y to the mirror at X.
put_caption:
    lda $0000,y
    and #255
    beq @end
    sec
    sbc #64
.ifndef NIGHT_JA
    and #31
.endif
    ora #$2000
    sta a:SHADOW,x
    iny
    inx
    inx
    bra put_caption
@end:
    rts
voice_labels: .word quiet, pending, live, skipped
flash_hint: caption "Y  LOW HIGH LOW HIGH  LAMP"
receiving_footer: caption "PAD  PICK  A  FILE  B  SKIP"
quiet: caption "X  HEAR THE RELAY"
tune_pulses: caption "X  TUNE TO THE BEAM"
pending: caption "RECEIVING  B SKIP"
live: caption "LIVE"
no_line: caption "NO LINE RECEIVED"
skipped: caption "RELAY SKIPPED"
.endproc

; Single BG3 tile displays completed flashes, a lit lamp or a missed beat.
flash_tiles:
    .word 0,0,0,0,0,0,0,0
    .word 0,0,$80,$80,$80,0,0,0
    .word 0,0,$a0,$a0,$a0,0,0,0
    .word 0,0,$a8,$a8,$a8,0,0,0
    .word $10,$54,$38,$7c,$38,$10,$38,0
    .word 0,$44,$28,$10,$28,$44,0,0
