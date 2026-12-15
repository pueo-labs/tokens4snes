; Preserve the canonical 68-byte layer record before recycling scratch.
.ifndef SEQUENCE
    rep #$20
    .a16
    ldx #0
@record:
    lda a:$1100,x
    sta f:CACHE_BASE,x
    inx
    inx
    cpx #68
    bne @record
    sep #$20
    .a8
.endif
.ifdef SEQUENCE
    ; The gap after the second layer cache has 14 KiB free. Dump all
    ; 64 residual words for each layer and position without reusing a slot.
    rep #$20
    .a16
.ifdef INSPECT_CACHE
    ; This layer has finished and its K/V record for SEQ_POS is resident.
    lda a:SEQ_POS
    inc a
    sta f:$7e3210+2*FIRST_LAYER
.endif
.if ::SEQ_COUNT > 16
    ; Keep every layer's raw-byte CRC plus full words at named milestones.
    lda a:SEQ_CRC
    pha
    lda #$ffff
    sta a:SEQ_CRC
    ldx #0
@crc_layer:
    lda a:FF_END,x
    jsr sequence_crc_byte
    inx
    cpx #128
    bne @crc_layer
    lda a:SEQ_POS
    asl a
    asl a
    clc
    adc a:SEQ_POS
    clc
    adc #FIRST_LAYER
    asl a
    tax
    lda a:SEQ_CRC
    sta f:$7fcc00,x
    pla
    sta a:SEQ_CRC
    lda a:SEQ_POS
    cmp #16
    bcc @dump_at
    cmp #84
    bne @last_context
    lda #16
    bra @dump_at
@last_context:
    cmp #255
    bne @last_requested
    lda #17
    bra @dump_at
@last_requested:
    cmp #SEQ_COUNT-1
    bne @advance
    lda #18
@dump_at:
    sta a:$1c0e
.else
    lda a:SEQ_POS
.endif
    asl a
    asl a
    clc
.if ::SEQ_COUNT > 16
    adc a:$1c0e
.else
    adc a:SEQ_POS
.endif
    clc
    adc #FIRST_LAYER
    .repeat 7
        asl a
    .endrepeat
    tax
    ldy #0
@dump:
    lda a:FF_END,y
    sta f:$7ec800,x
    inx
    inx
    iny
    iny
    cpy #128
    bne @dump
@advance:
.if ::SEQ_COUNT > 16
    inc a:$0004
.endif
    sep #$20
    .a8
.if ::SEQ_COUNT <= 16
    inc a:$0004
.endif
.else
    lda #(FIRST_LAYER+1)
    sta a:$0004
.endif
.if ::FIRST_LAYER < 4
    jml f:NEXT_BANK * $10000 + $8000
.else
    rep #$20
    .a16
    ; Classifier lifetimes start after the final residual has been copied.
    ; The Q9 logits reuse the two now-dead SwiGLU inputs.
CLASS_RAW = $1100
CLASS_LOGITS = FF_H1
CLASS_WINNER = $1c00
    .assert CLASS_RAW+512*3 <= CLASS_LOGITS && CLASS_LOGITS+512*2 <= CLASS_WINNER, error, "classifier rows or logits overlap"
    .assert CLASS_WINNER+16 <= FF_END, error, "classifier state overlaps layer residual"
.ifdef SKIP_PROMPT_LOGITS
    ; A teacher-forced prefix already supplies the next ID. Future layers
    ; read only its KV, so omit final normalization and the classifier.
    lda a:SEQ_POS
    inc a
    cmp a:SEQ_PREFIX_LEN
    bcs @classify
    lda #$ffff
    sta a:CLASS_WINNER
    sta a:$1c04
    sta a:$1c0a
    sta a:$1c0c
    jmp terminal_record_decision
@classify:
.endif
    lda #FF_END
    sta a:N_SOURCE
    lda #256
    sta a:N_GAIN_OFFSET
    sep #$20
    .a8
    jsr rms64
.ifdef STATION_ROWS
.include "station_head.inc"
.elseif .defined(STATION_PLAY)
.include "station_play_head.inc"
.else
.ifdef TOOL_ONLY
    projection agent_weights, N_INPUT, 64, CLASS_RAW, TOOL_BANK, 5
    scale_rows CLASS_RAW, CLASS_LOGITS, agent_scales, TOOL_BANK, N_M, N_E, 9, 5, 1
    rep #$20
    .a16
.else
    projection EW_ADDR, N_INPUT, 64, CLASS_RAW, EW_BANK, 512
    scale_rows CLASS_RAW, CLASS_LOGITS, ES_ADDR, ES_BANK, N_M, N_E, 9, 512, 1
    rep #$20
    .a16
.ifdef DRY_OUTPUT
    jsr dry_logits
    lda f:$7e3400
.else
    lda a:CLASS_LOGITS
.endif
    eor #$8000
    sta a:$1c02
    stz a:CLASS_WINNER
    ldx #2
@argmax:
.ifdef DRY_OUTPUT
    lda f:$7e3400,x
.else
    lda a:CLASS_LOGITS,x
.endif
    eor #$8000
    cmp a:$1c02
    bcc @next
    beq @next
    sta a:$1c02
    txa
    lsr a
    sta a:CLASS_WINNER
@next:
    inx
    inx
    cpx #1024
    bne @argmax
.endif
.ifdef SCENE_LIVE
    jsl f:$8f8009
.endif
.ifdef SAVED_REPLAY
    jsr saved_sample
.endif
.if .defined(NIGHT_OUTPUT) .or .defined(TERMINAL_SETTINGS)
    jsr radio_sample
.endif
    ; Compare only the five legal first-token rows. A tie keeps the first
    ; tool and records a zero gap so the caller can request phrase scoring.
    stz a:$1c04
    stz a:$1c06
    stz a:$1c08
    ldx #0
@tool:
    lda tool_rows,x
    tay
    lda a:CLASS_LOGITS,y
    eor #$8000
    cmp a:$1c06
    bcc @runner
    beq @runner
    ldy a:$1c06
    sty a:$1c08
    sta a:$1c06
    txa
    lsr a
    sta a:$1c04
    bra @advance
@runner:
    cmp a:$1c08
    bcc @advance
    sta a:$1c08
@advance:
    inx
    inx
    cpx #10
    bne @tool
    lda a:$1c06
    sec
    sbc a:$1c08
    sta a:$1c0a
    cmp #256
    lda #0
    rol a
    sta a:$1c0c
.ifdef SCORE_PHRASES
    jsr score_action
    bcc @phrase_finished
.ifdef ACTION_UI
    ; Each scored phrase position marks the desk's progress row.
    jsl f:$0e8006
    check_edit
.endif
    sep #$20
    .a8
    jml f:$808000
@phrase_finished:
.ifdef ACTION_UI
    sep #$20
    .a8
    lda #1
    sta f:$004200
    lda f:$7e3205
    beq :+
    jml f:$008003
:
    jml f:$0e8003
.endif
    sep #$20
    .a8
    lda #1
    sta a:$0010
    jmp done
.endif
.endif ; STATION_ROWS
    sep #$20
    .a8
.ifdef SEQUENCE
    rep #$20
    .a16
terminal_record_decision:
    ; Claim each token commit atomically with NMI paused so a same-frame B
    ; either aborts before touching committed state or lets the commit finish.
.ifdef FERRY_CARD
    sep #$20
    .a8
    lda #1
    sta f:$004200
    lda f:$7e3759
    beq :+
    jml f:$008003
:
    rep #$20
    .a16
.elseif .defined(KEYBOARD_MODEL) .and (.not .defined(TURTLE_LIVE))
    sep #$20
    .a8
    lda #1
    sta f:$004200
    lda f:$7e3205
    beq :+
.ifdef NIGHT_OUTPUT
    rep #$20
    .a16
    rtl
.elseif .defined(SCENE_LIVE)
    jml f:$8f8006
.else
    jml f:$008003
.endif
:
    rep #$20
    .a16
.endif
    ; Preserve the decision at each position before the next classifier.
    lda a:SEQ_POS
    asl a
    sta a:$1c0e
    asl a
    clc
    adc a:$1c0e
    tax
    lda a:$1c04
    sta f:$7e2000,x
    lda a:$1c0a
    sta f:$7e2002,x
    lda a:$1c0c
    sta f:$7e2004,x
    lda a:SEQ_POS
    asl a
    tax
    lda a:CLASS_WINNER
.if ::SEQ_COUNT > 16
    sta f:$7e3000,x
.else
    sta a:SEQ_IDS,x
.endif
    sta a:SEQ_TOKEN
    lda a:SEQ_POS
    inc a
    cmp a:SEQ_PREFIX_LEN
    bcc @crc_ready
    lda a:SEQ_TOKEN
    jsr sequence_crc_byte
    lda a:SEQ_TOKEN
    xba
    jsr sequence_crc_byte
@crc_ready:
    lda a:SEQ_POS
    asl a
    tax
    lda a:SEQ_CRC
.if ::SEQ_COUNT > 16
    sta f:$7e2600,x
.else
    sta f:$7e2080,x
.endif
    inc a:SEQ_POS
.ifdef SAVED_REPLAY
    jsr saved_checkpoint
.endif
    inc a:$0004
.ifdef SCENE_LIVE
    lda a:SEQ_POS
    cmp f:$7e3524
    bcc :+
    jml f:$8f8003
:
    sep #$20
    .a8
.ifndef TURTLE_LIVE
    lda #$81
    sta f:$004200
.endif
    jml f:$808000
.elseif .defined(NIGHT_OUTPUT)
.ifdef COLD_RELAY_PREFIX
    ; The experimental cold receiver teacher-forces every scene token.
    ; Return to the game only once a generated decision is available.
    lda a:SEQ_POS
    cmp a:SEQ_PREFIX_LEN
    bcs :+
    sep #$20
    .a8
    lda #$81
    sta f:$004200
.ifdef FASTPATH
    jml f:$808000
.else
    jml f:$008000
.endif
:
    .a16
.endif
    ; The default receiver starts at the last position of its restored prefix.
    ; Return one completed token with NMI still paused for atomic WRAM commit.
    rtl
.else
.ifdef TERMINAL_OUTPUT
    lda a:SEQ_POS
    cmp a:SEQ_PREFIX_LEN
    bcs @show_piece
    ; A prompt position has no text yet. Mark it on the writing footer.
    sep #$20
    .a8
    lda #$81
    sta f:$004200
    rep #$20
    .a16
    jsl f:$0e8009
    bra @next_position
@show_piece:
.ifdef CHAT_V1
    lda a:SEQ_TOKEN
    jsl f:$0e800c
.endif
    ; Keep NMI paused across show_result so WRAM commit and VRAM transcript
    ; upload complete atomically for every token.
    jsl f:$0e8003
    rep #$30
    .a16
    .i16
.ifdef CHAT_V1
    lda f:CHAT_STOP
    bne @keep_nmi_off
.endif
    lda a:SEQ_POS
    cmp #SEQ_COUNT
    beq @keep_nmi_off
    sep #$20
    .a8
    lda #$81
    sta f:$004200
@keep_nmi_off:
@next_position:
    rep #$30
    .a16
    .i16
.elseif .defined(ACTION_UI)
    ; Mark each prompt position on the desk while the order is read.
    sep #$20
    .a8
    lda #$81
    sta f:$004200
    rep #$20
    .a16
    jsl f:$0e8006
    rep #$30
    .a16
    .i16
.endif
.ifdef CHAT_V1
    lda f:CHAT_STOP
    bne @chat_finish
    lda a:SEQ_POS
    cmp #SEQ_COUNT
    bne @chat_continue
    lda #4
    sta f:CHAT_STOP
@chat_finish:
    sep #$20
    .a8
    bra @seq_done
@chat_continue:
    .a16
.else
    lda a:SEQ_POS
    cmp #SEQ_COUNT
.endif
    sep #$20
    .a8
.ifndef CHAT_V1
    beq @seq_done
.endif
.ifdef FERRY_CARD
    lda #$81
    sta f:$004200
.endif
    check_edit
    .ifdef FASTPATH
        jml f:$808000
    .else
        jml f:$008000
    .endif
@seq_done:
.endif
.endif
.endif
