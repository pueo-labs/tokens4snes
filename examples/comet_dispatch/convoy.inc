; Competing-convoy scored shift, between-wave frozen director, musical
; resolution cadence, Mode 7 multiplier guard and H/V paint timing (#5).

.proc checked_m7_mul
    .a16
    lda a:VIDEO_MODE
    cmp #7
    bne @safe_mul
    inc a:MATH_BLOCKED
    rts
@safe_mul:
    sep #$20
    .a8
    lda #7
    sta M7A
    stz M7A
    lda #3
    sta M7B
    rep #$20
    .a16
    lda a:$2134
    sta a:MATH_PRODUCT
    inc a:MATH_COUNT
    rts
.endproc

.proc latch_hv_start
    .a16
    sep #$20
    .a8
    lda a:$2137
    lda a:$213c
    sta a:HV_START
    lda a:$213c
    and #1
    sta a:HV_START+1
    lda a:$213d
    sta a:HV_START+2
    lda a:$213d
    and #1
    sta a:HV_START+3
    rep #$20
    .a16
    rts
.endproc

.proc latch_hv_end
    .a16
    sep #$20
    .a8
    lda a:$2137
    lda a:$213c
    sta a:HV_END
    lda a:$213c
    and #1
    sta a:HV_END+1
    lda a:$213d
    sta a:HV_END+2
    lda a:$213d
    and #1
    sta a:HV_END+3
    rep #$20
    .a16
    rts
.endproc

; Rising two-note musical resolution on the final rescue of a shift:
; 500 Hz for 6 frames, then 750 Hz for 10 frames, then clean silence.
.proc resolve_chord
    .a16
    stz a:BEEP
    lda #16
    sta a:CADENCE
    lda #1
    jmp tone
.endproc

.proc cadence_tick
    .a16
    lda a:CADENCE
    beq @check_beep
    dec a:CADENCE
    lda a:CADENCE
    beq @mute
    cmp #10
    bne @done
    lda #2
    jmp tone
@mute:
    lda #0
    jmp tone
@check_beep:
    lda a:BEEP
    beq @done
    dec a:BEEP
    bne @done
    lda #0
    jmp tone
@done:
    rts
.endproc

; Freeze the authored convoy pattern for the current WAVE before its first
; forecast frame. Reads only WAVE and PREV_OUTCOME (never future pad state).
.proc convoy_load_wave
    .a16
    lda a:RETRY_SAME
    beq @pick_director
    lda a:WAVE
    asl
    tax
    lda a:LAST_PATS,x
    bra @got_pat
@pick_director:
    lda a:WAVE
    asl
    asl
    ora a:PREV_OUTCOME
    and #15
    tax
    lda convoy_director,x
    and #7
    pha
    lda a:WAVE
    asl
    tax
    pla
    sta a:LAST_PATS,x
@got_pat:
    sta a:PAT_ID
    asl
    asl
    asl
    tax
    lda convoy_patterns,x
    and #255
    sta a:LANE_A
    lda convoy_patterns+1,x
    and #255
    sta a:COLUMN
    lda convoy_patterns+2,x
    and #255
    sta a:SPD_A
    lda convoy_patterns+3,x
    and #255
    sta a:LANE_B
    lda convoy_patterns+4,x
    and #255
    sta a:COL_B
    lda convoy_patterns+5,x
    and #255
    sta a:SPD_B
    lda a:ORBIT_DRIFT
    beq @no_drift
    lda convoy_patterns+6,x
    and #255
    beq @no_drift
    ; Next-orbit debris drift shifts convoy B to the third lane.
    lda a:LANE_B
    inc a
    cmp #3
    bcc :+
    lda #0
:
    cmp a:LANE_A
    bne :+
    inc a
    cmp #3
    bcc :+
    lda #0
:
    sta a:LANE_B
@no_drift:
    stz a:TICK
    stz a:TICK_B
    lda #1
    sta a:ALIVE_A
    sta a:ALIVE_B
    lda #18
    sta a:FORECAST
    rts
.endproc

; One 60 Hz frame of the competing-convoy shift.
.proc convoy_frame
    .a16
    inc a:FRAMES
    lda a:PAD
    and #$0c80
    beq @after_pad
    inc a:EDGES
    lda a:PAD
    and #$0c00
    cmp #$0800
    bne @chk_down
    lda a:LANE
    beq @chk_fire
    dec a:LANE
    bra @chk_fire
@chk_down:
    cmp #$0400
    bne @chk_fire
    lda a:LANE
    cmp #2
    beq @chk_fire
    inc a:LANE
@chk_fire:
    lda a:PAD
    bit #$0080
    beq @after_pad
    lda a:FORECAST
    beq @try_fire
    lda #2                  ; TOO SOON   WAIT FOR AMBER
    sta a:STATUS
    jsr message
    bra @after_pad
@try_fire:
    jsr convoy_fire
@after_pad:
    lda a:FORECAST
    beq @advance
    dec a:FORECAST
    bne @draw_only
    lda #1
    sta a:STATUS
    jsr paint
    rts
@draw_only:
    jsr convoy_traffic
    rts
@advance:
    ; Advance convoy A if active.
    lda a:ALIVE_A
    cmp #1
    bne @adv_b
    inc a:TICK
    lda a:TICK
    cmp a:SPD_A
    bcc @adv_b
    stz a:TICK
    inc a:COLUMN
    lda a:COLUMN
    cmp #14
    bne @chk_a_miss
    lda a:CADENCE
    bne @adv_b
    lda #1
    jsr blip
    bra @adv_b
@chk_a_miss:
    cmp #22
    bcc @adv_b
    lda #3                  ; missed
    sta a:ALIVE_A
    inc a:MISSES
    lda #5
    sta a:STATUS
    jsr erase_a_tail
    jsr message
@adv_b:
    lda a:ALIVE_B
    cmp #1
    bne @chk_wave_done
    inc a:TICK_B
    lda a:TICK_B
    cmp a:SPD_B
    bcc @chk_wave_done
    stz a:TICK_B
    inc a:COL_B
    lda a:COL_B
    cmp #14
    bne @chk_b_miss
    lda a:CADENCE
    bne @chk_wave_done
    lda #1
    jsr blip
    bra @chk_wave_done
@chk_b_miss:
    cmp #22
    bcc @chk_wave_done
    lda #3                  ; missed
    sta a:ALIVE_B
    inc a:MISSES
    lda #5
    sta a:STATUS
    jsr erase_b_tail
    jsr message
@chk_wave_done:
    lda a:ALIVE_A
    cmp #1
    bne :+
    brl @still_flying
:
    lda a:ALIVE_B
    cmp #1
    bne :+
    brl @still_flying
:
    ; Both convoys in this wave resolved. Record explicit consequence.
    lda a:ALIVE_A
    cmp #2
    bne @a_was_missed
    lda a:ALIVE_B
    cmp #2
    bne @safe_single
    ; Double save!
    stz a:PREV_OUTCOME
    stz a:ORBIT_DRIFT
    lda #14
    bra @record_wave
@safe_single:
    lda #1
    sta a:PREV_OUTCOME
    sta a:ORBIT_DRIFT
    lda #15
    bra @record_wave
@a_was_missed:
    lda a:ALIVE_B
    cmp #2
    bne @double_miss
    lda #2
    sta a:PREV_OUTCOME
    lda #1
    sta a:ORBIT_DRIFT
    lda #16
    bra @record_wave
@double_miss:
    lda #3
    sta a:PREV_OUTCOME
    lda #1
    sta a:ORBIT_DRIFT
    lda #17
@record_wave:
    sta a:STATUS
    inc a:WAVE
    lda a:WAVE
    cmp #3
    bcc @next_wave
    lda #2
    sta a:PHASE
    lda a:SAVES
    clc
    adc #18                 ; 18..24 convoy result messages (0..6 saved)
    sta a:STATUS
    jsr paint
    jsr result_hint
    rts
@next_wave:
    jsr convoy_load_wave
    jsr paint
    rts
@still_flying:
    lda a:FRAMES
    cmp #30
    bne :+
    jsr latch_hv_start
    jsr convoy_traffic
    jsr latch_hv_end
    rts
:
    jsr convoy_traffic
    rts
.endproc

.proc convoy_fire
    .a16
    ; Check convoy A on current lane first.
    lda a:ALIVE_A
    cmp #1
    bne @check_b
    lda a:LANE
    cmp a:LANE_A
    bne @check_b
    lda a:COLUMN
    cmp #14
    bcs :+
    brl @too_soon
:
    lda #2
    sta a:ALIVE_A
    jsr erase_a_here
    inc a:SAVES
    lda a:WAVE
    asl
    tax
    lda convoy_masks,x
    and #255
    ora a:HITS
    sta a:HITS
    ; Musical resolution on the final rescue of wave 2!
    lda a:WAVE
    cmp #2
    bne @blip_a
    lda a:ALIVE_B
    cmp #1
    beq @blip_a
    jsr resolve_chord
    bra @status_a
@blip_a:
    lda #2
    jsr blip
@status_a:
    lda #12                 ; FIRST SAFE  RACE SECOND
    sta a:STATUS
    jsr draw_lamps
    jsr message
    rts
@check_b:
    lda a:ALIVE_B
    cmp #1
    bne @wrong_lane
    lda a:LANE
    cmp a:LANE_B
    bne @wrong_lane
    lda a:COL_B
    cmp #14
    bcc @too_soon
    lda #2
    sta a:ALIVE_B
    jsr erase_b_here
    inc a:SAVES
    lda a:WAVE
    asl
    inc a
    tax
    lda convoy_masks,x
    and #255
    ora a:HITS
    sta a:HITS
    lda a:WAVE
    cmp #2
    bne @blip_b
    lda a:ALIVE_A
    cmp #1
    beq @blip_b
    jsr resolve_chord
    bra @status_b
@blip_b:
    lda #2
    jsr blip
@status_b:
    lda #13                 ; SECOND SAFE  HOLD LINE
    sta a:STATUS
    jsr draw_lamps
    jsr message
    rts
@too_soon:
    lda #2
    sta a:STATUS
    jsr message
    rts
@wrong_lane:
    lda #3
    sta a:STATUS
    jsr message
    rts
.endproc

.proc erase_a_tail
    .a16
    lda a:LANE_A
    asl
    tax
    lda rows,x
    clc
    adc #2+21
    sta VMADD
    sep #$20
    .a8
    lda #35
    put_tile
    rep #$20
    .a16
    rts
.endproc

.proc erase_b_tail
    .a16
    lda a:LANE_B
    asl
    tax
    lda rows,x
    clc
    adc #2+21
    sta VMADD
    sep #$20
    .a8
    lda #35
    put_tile
    rep #$20
    .a16
    rts
.endproc

.proc erase_a_here
    .a16
    lda a:LANE_A
    asl
    tax
    lda rows,x
    clc
    adc #2
    adc a:COLUMN
    sta VMADD
    ldx a:COLUMN
    sep #$20
    .a8
    lda rail,x
    put_tile
    rep #$20
    .a16
    rts
.endproc

.proc erase_b_here
    .a16
    lda a:LANE_B
    asl
    tax
    lda rows,x
    clc
    adc #2
    adc a:COL_B
    sta VMADD
    ldx a:COL_B
    sep #$20
    .a8
    lda rail,x
    put_tile
    rep #$20
    .a16
    rts
.endproc

.proc convoy_traffic
    .a16
    ; Update beacons and sound-off lane cue column (rows[i]+1) for all 3 lanes.
    ldx #0
@beacons:
    lda rows,x
    sta VMADD
    txa
    lsr
    sta a:ROW
    cmp a:LANE
    sep #$20
    .a8
    beq @sel
    lda #31
    bra @w_bcn
@sel:
    lda #32
@w_bcn:
    put_tile
    ; Column 4 cue: forecast chevron (43) during forecast, amber gate-lit diamond (42)
    ; whenever an active convoy on this lane is inside [14..21], else blank (0).
    rep #$20
    .a16
    lda a:FORECAST
    beq @live_cue
    lda a:ROW
    cmp a:LANE_A
    beq @show_forecast
    cmp a:LANE_B
    beq @show_forecast
    lda #0
    bra @put_cue
@show_forecast:
    lda #43
    bra @put_cue
@live_cue:
    lda a:ALIVE_A
    cmp #1
    bne @chk_b_cue
    lda a:ROW
    cmp a:LANE_A
    bne @chk_b_cue
    lda a:COLUMN
    cmp #14
    bcs @show_ready
@chk_b_cue:
    lda a:ALIVE_B
    cmp #1
    bne @no_cue
    lda a:ROW
    cmp a:LANE_B
    bne @no_cue
    lda a:COL_B
    cmp #14
    bcs @show_ready
@no_cue:
    lda #0
    bra @put_cue
@show_ready:
    lda #42
@put_cue:
    sep #$20
    .a8
    put_tile
    rep #$20
    .a16
    inx
    inx
    cpx #6
    beq :+
    brl @beacons
:

    ; Draw convoy A if active.
    lda a:ALIVE_A
    cmp #1
    bne @draw_b
    lda a:LANE_A
    asl
    tax
    lda rows,x
    clc
    adc #2
    adc a:COLUMN
    sta VMADD
    ldx a:COLUMN
    beq @head_a
    dec a
    sta VMADD
    sep #$20
    .a8
    lda rail-1,x
    put_tile
    rep #$20
    .a16
@head_a:
    sep #$20
    .a8
    lda #33
    cpx #14
    bcc :+
    lda #34
:
    put_tile
    rep #$20
    .a16
@draw_b:
    lda a:ALIVE_B
    cmp #1
    bne @done
    lda a:LANE_B
    asl
    tax
    lda rows,x
    clc
    adc #2
    adc a:COL_B
    sta VMADD
    ldx a:COL_B
    beq @head_b
    dec a
    sta VMADD
    sep #$20
    .a8
    lda rail-1,x
    put_tile
    rep #$20
    .a16
@head_b:
    sep #$20
    .a8
    lda #33
    cpx #14
    bcc :+
    lda #34
:
    put_tile
    rep #$20
    .a16
@done:
    rts
.endproc

convoy_masks: .byte 1,2,4,8,16,32,0,0
.byte "COMET-DIRECTOR-TABLE",0
convoy_patterns: .res 64
convoy_director: .res 16
