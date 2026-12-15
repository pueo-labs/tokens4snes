; Original orbital chart. Warm-up three-contact shift and competing-convoy
; scored shift with between-wave frozen director, sound-off lane cues, musical
; resolution, Mode 7 multiplier guard and optional Mode 1 comparison build (#5).
.p816
.smart
.include "hw.inc"
.include "ppu_init.inc"

.ifndef ROW_STRIDE
ROW_STRIDE = 128
.endif
.macro put_tile
    sta VMDATAL
.ifdef COMET_MODE1
    stz VMDATAL+1
.endif
.endmacro

LAST_PAD = $30
MAP = $0800
PHASE = $40             ; 0 survey, 1 flying, 2 filed
WAVE = $42
LANE = $44
COLUMN = $46
TICK = $48
SAVES = $4a
SHIFTS = $4c
FRAMES = $4e
EDGES = $50
ROW = $52
EPOCH = $54
PAD = $56
HITS = $58              ; wave bit mask (bits 0..2 warm-up, bits 0..5 convoy)
SCANS = $5a
ZOOM = $5c
STATUS = $5e
MISSES = $60
BEEP = $62
CADENCE = $64
VIDEO_MODE = $66
MATH_COUNT = $68
MATH_BLOCKED = $6a
MATH_PRODUCT = $6c
SHIFT_MODE = $6e        ; 0 warm-up (3 contacts), 1 convoy shift (3 dual waves)
FORECAST = $70
PAT_ID = $72
PREV_OUTCOME = $74
ORBIT_DRIFT = $76
LANE_A = $78
SPD_A = $7a
ALIVE_A = $7c
LANE_B = $7e
COL_B = $80
TICK_B = $82
SPD_B = $84
ALIVE_B = $86
LAST_PATS = $88         ; 3 words ($88..$8d) frozen wave pattern IDs
RETRY_SAME = $8e
HV_START = $90          ; 4 bytes ($90..$93)
HV_END = $94            ; 4 bytes ($94..$97)
COMET_LAST = $96

.segment "CODE"

.ifdef COMET_GAME
    jmp reset
    jmp comet_done
    jmp comet_cancel
    jmp live_choose
.endif

.proc reset
    sei
    clc
    xce
    cld
    rep #$30
    .i16
    .a16
    ldx #$01ff
    txs
    lda #0
    tcd
    phk
    plb
    ldx #COMET_LAST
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
    jsr install_station_audio
    sta a:EPOCH
    stz CGADD
    ldx #0
@palette:
    lda palette,x
    sta CGDATA
    inx
    cpx #32
    bne @palette
.ifdef COMET_MODE1
    lda #1
    sta BGMODE
    sta a:VIDEO_MODE
    sta TM
    stz TS
    stz BG1SC
    lda #1
    sta BG12NBA
    stz BG1HOFS
    stz BG1HOFS
    lda #$ff
    sta BG1VOFS
    stz BG1VOFS
    lda #$80
    sta VMAIN
    ldx #$1000
    stx VMADD
    ldx #0
@tiles_m1:
    lda tiles,x
    sta VMDATAL
    lda tiles+1,x
    sta VMDATAL+1
    inx
    inx
    cpx #4096
    bne @tiles_m1
    ldx #0
    stx VMADD
@chart_m1:
    lda chart,x
    sta VMDATAL
    stz VMDATAL+1
    inx
    cpx #896
    bne @chart_m1
    rep #$20
    .a16
.else
    lda #7
    sta BGMODE
    sta a:VIDEO_MODE
    lda #1
    sta TM
    stz TS
    stz M7SEL
    stz BG1HOFS
    stz BG1HOFS
    lda #$ff
    sta BG1VOFS
    sta BG1VOFS
    stz M7B
    stz M7B
    stz M7C
    stz M7C
    lda #128
    sta M7X
    stz M7X
    lda #112
    sta M7Y
    stz M7Y
    jsr normal_scale
    ; Mode 7 fetches the map from low VRAM bytes and chunky tiles from high bytes.
    lda #$80
    sta VMAIN
    ldx #0
    stx VMADD
@tiles:
    lda tiles,x
    sta VMDATAL+1
    inx
    cpx #8192
    bne @tiles
    stz VMAIN
    rep #$20
    .a16
    ldx #0
    ldy #0
@row:
    sty VMADD
    sep #$20
    .a8
@cell:
    lda chart,x
    sta VMDATAL
    inx
    txa
    and #31
    bne @cell
    rep #$20
    .a16
    tya
    clc
    adc #128
    tay
    cpx #896
    bne @row
.endif
    .ifdef COMET_GAME
    jsr setup_radio
    .endif
    jsr paint
    sep #$20
    .a8
    lda #1
    sta NMITIMEN
    lda #15
    sta INIDISP
@loop:
    jsr pad_edge
    .a16
    sta a:PAD
    inc a:SCANS
    jsr cadence_tick
.ifdef COMET_M7_PROBE
    lda a:SCANS
    cmp #5
    bne :+
    jsr checked_m7_mul
:
.endif
.ifdef COMET_M7_VIOLATION
    ; Planted diagnostic hazard: bypass guard and clobber M7A/M7B during Mode 7.
    lda a:SCANS
    cmp #5
    bne :+
    sep #$20
    .a8
    lda #7
    sta M7A
    stz M7A
    lda #3
    sta M7B
    rep #$20
    .a16
:
.endif

    lda a:PHASE
    cmp #1
    bne @not_flying
    jmp @flight
@not_flying:
    ; SELECT toggles between 3-contact Night Watch warm-up and Convoy Shift.
    lda a:PAD
    bit #$2000
    beq @chk_zoom
    lda a:SHIFT_MODE
    eor #1
    sta a:SHIFT_MODE
    stz a:PHASE
    stz a:STATUS
    stz a:HITS
    stz a:SAVES
    stz a:MISSES
    stz a:RETRY_SAME
    stz a:ORBIT_DRIFT
    stz a:PREV_OUTCOME
    jsr paint
    lda #25*ROW_STRIDE+2
    sta VMADD
    ldx #controls
    jsr chart_line
    jmp @loop
@chk_zoom:
    lda a:LAST_PAD
    and #$4000
    cmp a:ZOOM
    beq @launch
    sta a:ZOOM
    sep #$20
    .a8
    lda a:ZOOM+1
    beq @normal
    jsr survey_scale
    bra @scaled
@normal:
    jsr normal_scale
@scaled:
    rep #$20
    .a16
@launch:
.ifdef COMET_GAME
    lda a:PHASE
    cmp #2
    bne :+
    lda a:PAD
    bit #$0040            ; X requests a sign-off after the full flight log exists
    beq :+
    jsr comet_request
    jmp @loop
:
.endif
    ; R on a completed Convoy Shift immediately retries the exact saved patterns.
    lda a:PHASE
    cmp #2
    bne @chk_a_launch
    lda a:SHIFT_MODE
    beq @chk_a_launch
    lda a:PAD
    bit #$0010
    beq @chk_a_launch
    lda #1
    sta a:RETRY_SAME
    bra @start_shift
@chk_a_launch:
    lda a:PAD
    bit #$0080
    bne :+
    jmp @loop
:
    stz a:RETRY_SAME
@start_shift:
    inc a:SHIFTS
    stz a:CADENCE
    stz a:BEEP
    lda #0
    jsr tone
.ifdef COMET_GAME
    lda #0
    sta f:LIVE_FINISHED
    sta f:LIVE_IDS
    sta f:LIVE_IDS+2
.endif
    lda #25*ROW_STRIDE+2
    sta VMADD
    ldx #controls
    jsr chart_line
    stz a:WAVE
    stz a:LANE
    stz a:COLUMN
    stz a:TICK
    stz a:SAVES
    stz a:FRAMES
    stz a:EDGES
    stz a:HITS
    stz a:ZOOM
    stz a:MISSES
    stz a:PREV_OUTCOME
    stz a:ORBIT_DRIFT
    lda #1
    sta a:PHASE
    lda a:SHIFT_MODE
    beq @start_warmup
    jsr convoy_load_wave
    lda #10                 ; FORECAST  BOTH LANES ARMED
    sta a:STATUS
    bra @finish_launch
@start_warmup:
    lda #1
    sta a:STATUS
@finish_launch:
    sep #$20
    .a8
    jsr normal_scale
    rep #$20
    .a16
    jsr paint
    jmp @loop
@flight:
    lda a:SHIFT_MODE
    beq @warmup_flight
    jsr convoy_frame
    jmp @loop
@warmup_flight:
    inc a:FRAMES
    lda a:PAD
    and #$0c80
    beq @move
    inc a:EDGES
    lda a:PAD
    and #$0c00
    cmp #$0800
    bne @down
    lda a:LANE
    beq @fire
    dec a:LANE
    bra @fire
@down:
    cmp #$0400
    bne @fire
    lda a:LANE
    cmp #2
    beq @fire
    inc a:LANE
@fire:
    lda a:PAD
    bit #$0080
    beq @move
    lda a:WAVE
    cmp a:LANE
    bne @wrong
    lda a:COLUMN
    cmp #14
    bcc @early
    lda a:WAVE
    cmp #2
    bne @normal_save_blip
    jsr resolve_chord
    bra @count_save
@normal_save_blip:
    lda #2
    jsr blip
@count_save:
    inc a:SAVES
    ldx a:WAVE
    lda masks,x        ; byte below masks is masked away
    and #255
    ora a:HITS
    sta a:HITS
    lda #4
    sta a:STATUS
    bra @next
@wrong:
    lda #3
    bra @feedback
@early:
    lda #2
@feedback:
    sta a:STATUS
    jsr message
@move:
    inc a:TICK
    lda a:TICK
    cmp #3
    bcc @traffic
    stz a:TICK
    inc a:COLUMN
    lda a:COLUMN
    cmp #14
    bne :+
    lda #1
    jsr blip
    bra @traffic
:
    cmp #22
    bcc @traffic
    inc a:MISSES
    lda #5
    sta a:STATUS
@next:
    inc a:WAVE
    stz a:COLUMN
    stz a:TICK
    lda a:WAVE
    cmp #3
    bcc @signal
    lda #2
    sta a:PHASE
    lda a:SAVES
    clc
    adc #6
    sta a:STATUS
@signal:
    jsr paint
    lda a:PHASE
    cmp #2
    bne :+
    ; The results card replaces the steering legend with what works now.
    jsr result_hint
:
    jmp @loop
@traffic:
    lda a:FRAMES
    cmp #44
    bne :+
    jsr latch_hv_start
    jsr traffic
    jsr latch_hv_end
    jmp @loop
:
    jsr traffic
    jmp @loop
.endproc

.proc normal_scale
    .a8
.ifndef COMET_MODE1
    stz HDMAEN
    stz M7A
    lda #1
    sta M7A
    stz M7D
    sta M7D
    lda #128
    sta M7X
    stz M7X
.endif
    rts
.endproc

; Hold Y to magnify only the lanes. HDMA keeps the heading rows above line
; 48 and the status and legend rows from line 176 at full size. With unit
; scale the centre has no effect, so moving it to x 16 only anchors the
; magnified band at the left margin, where the lane names stay readable.
.proc survey_scale
    .a8
.ifndef COMET_MODE1
    lda #16
    sta M7X
    stz M7X
    lda #2
    sta a:$4310
    sta a:$4320
    lda #<M7A
    sta a:$4311
    lda #<M7D
    sta a:$4321
    ldx #survey_bands
    stx a:$4312
    stx a:$4322
    phk
    pla
    sta a:$4314
    sta a:$4324
    lda #6
    sta HDMAEN
.endif
    rts
.ifndef COMET_MODE1
survey_bands:
    .byte 48
    .word $0100
    .byte 64
    .word $00c0
    .byte 64
    .word $00c0
    .byte 1
    .word $0100
    .byte 0
.endif
.endproc

; Y is free here. X is a zero-terminated caption written from VMADD.
.proc chart_line
    .a16
    sep #$20
    .a8
    ldy #28
@print:
    lda a:0,x
    beq @blank
    inx
    cmp #32
    bne :+
    lda #64
:
    sec
    sbc #64
    put_tile
    dey
    bne @print
    bra @done
@blank:
    lda #0
    put_tile
    dey
    bne @blank
@done:
    rep #$20
    .a16
    rts
.endproc

; Write a short 12-character header label (no full-row overwrite).
.proc short_label
    .a16
    sep #$20
    .a8
    ldy #12
@print:
    lda a:0,x
    beq @blank
    inx
    cmp #32
    bne :+
    lda #64
:
    sec
    sbc #64
    put_tile
    dey
    bne @print
    bra @done
@blank:
    lda #0
    put_tile
    dey
    bne @blank
@done:
    rep #$20
    .a16
    rts
.endproc

.proc result_hint
    .a16
    lda #25*ROW_STRIDE+2
    sta VMADD
.ifdef COMET_GAME
    ; X is printed together with the flight result, where it becomes available.
    ldx #radio_hint
.else
    ldx #survey_hint
    lda a:SHIFT_MODE
    beq :+
    ldx #convoy_hint
:
.endif
    jmp chart_line
.endproc

.proc blip
    .a16
    ldx #6
    stx a:BEEP
    ; Fall through to the shared command sender.
.endproc
.proc tone
    .a16
    tax
    sep #$20
    .a8
    lda a:EPOCH
    beq @done
    inc a
    bne :+
    inc a
:
    sta a:EPOCH
    txa
    sta a:$2141
    lda a:EPOCH
    sta a:$2140
@done:
    rep #$20
    .a16
    rts
.endproc

.proc draw_lamps
    .a16
    lda a:SHIFT_MODE
    bne @convoy_lamps
    ; Warm-up: clear col 23 and 27..28 in case coming from convoy mode, then 3 lamps at 24..26.
    lda #4*ROW_STRIDE+23
    sta VMADD
    sep #$20
    .a8
    lda #0
    put_tile
    rep #$20
    .a16
    ldx #0
@lamps:
    txa
    clc
    adc #4*ROW_STRIDE+24
    sta VMADD
    lda masks,x
    and a:HITS
    and #255
    sep #$20
    .a8
    beq @dark
    lda #37
    bra @lamp
@dark:
    lda #36
@lamp:
    put_tile
    rep #$20
    .a16
    inx
    cpx #3
    bne @lamps
    lda #4*ROW_STRIDE+27
    sta VMADD
    sep #$20
    .a8
    lda #0
    put_tile
    put_tile
    rep #$20
    .a16
    rts
@convoy_lamps:
    ldx #0
@clamps:
    txa
    clc
    adc #4*ROW_STRIDE+23
    sta VMADD
    lda convoy_masks,x
    and a:HITS
    and #255
    sep #$20
    .a8
    beq @cdark
    lda #37
    bra @clamp
@cdark:
    lda #36
@clamp:
    put_tile
    rep #$20
    .a16
    inx
    cpx #6
    bne @clamps
    rts
.endproc

; Repaint the 22 track cells and beacon in each lane on a transition.
.proc paint
    .a16
    lda #4*ROW_STRIDE+2
    sta VMADD
    ldx #hdr_warmup
    lda a:SHIFT_MODE
    beq :+
    ldx #hdr_convoy
:
    jsr short_label
    ldx #0
@lane:
    lda rows,x
    sta VMADD
    sep #$20
    .a8
    lda #31
    put_tile
    lda #0
    put_tile
    ldy #0
@track:
    lda rail,y
    put_tile
    iny
    cpy #22
    bne @track
    rep #$20
    .a16
    inx
    inx
    cpx #6
    bne @lane
    jsr draw_lamps
    jsr message
    lda a:PHASE
    cmp #1
    bne @done
    lda a:SHIFT_MODE
    beq @warm_tr
    jsr convoy_traffic
    rts
@warm_tr:
    jsr traffic
@done:
    rts
.endproc

.proc traffic
    .a16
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
    beq @selected
    lda #31
    bra @write
@selected:
    lda #32
@write:
    put_tile
    ; Sound-off visual lane cue at col 4: amber diamond (42) when comet is in gate [14..21].
    rep #$20
    .a16
    lda a:ROW
    cmp a:WAVE
    bne @no_cue
    lda a:COLUMN
    cmp #14
    bcc @no_cue
    lda #42
    bra @put_cue
@no_cue:
    lda #0
@put_cue:
    sep #$20
    .a8
    put_tile
    rep #$20
    .a16
    inx
    inx
    cpx #6
    bne @beacons
    lda a:WAVE
    asl
    tax
    lda rows,x
    clc
    adc #2
    adc a:COLUMN
    sta VMADD
    ldx a:COLUMN
    beq @head
    dec a
    sta VMADD
    sep #$20
    .a8
    lda rail-1,x
    put_tile
    rep #$20
    .a16
@head:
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
    rts
.endproc

.proc message
    .a16
    lda #23*ROW_STRIDE+2
    sta VMADD
    lda a:STATUS
    asl
    tax
    lda messages,x
    tax
    jmp chart_line
.endproc

.include "convoy.inc"
.ifdef COMET_GAME
.include "signoff.inc"
.endif
.include "pad_map.inc"
.include "station_audio.inc"
rows: .word 11*ROW_STRIDE+3,15*ROW_STRIDE+3,19*ROW_STRIDE+3
masks: .byte 1,2,4,0
rail: .repeat 14,I
    .byte 28
.endrepeat
.byte 29,30,30,30,30,30,30,35
messages:
    .word launch,steady,early,wrong,saved,missed,zero,one,two,three
    .word fc_armed,fc_drift,first_ok,second_ok,out_double,out_single,out_recov,out_both
    .word c_zero,c_one,c_two,c_three,c_four,c_five,c_six
hdr_warmup: .asciiz "NIGHT WATCH"
hdr_convoy: .asciiz "CONVOY SHIFT"
launch: .asciiz "A LAUNCH   HOLD Y TO SURVEY"
steady: .asciiz "ARM THE LIT LANE AT THE GATE"
early: .asciiz "TOO SOON   WAIT FOR AMBER"
wrong: .asciiz "WRONG LANE   FOLLOW THE TAIL"
saved: .asciiz "REDIRECTED   NEXT APPROACH"
missed: .asciiz "MISSED   WATCH THE NEXT LANE"
zero: .asciiz "NONE SAVED   A TO RETRY"
one: .asciiz "ONE SAVED   A TO RETRY"
two: .asciiz "TWO SAVED   A TO RETRY"
three: .asciiz "ALL SAFE   A TO FLY AGAIN"
fc_armed: .asciiz "FORECAST  BOTH LANES ARMED"
fc_drift: .asciiz "ORBIT DRIFT  CHECK LANES"
first_ok: .asciiz "FIRST SAFE  RACE SECOND"
second_ok: .asciiz "SECOND SAFE  HOLD LINE"
out_double: .asciiz "DOUBLE SAVE  CLEAN ORBIT"
out_single: .asciiz "SAFE SINGLE  SECOND PASSED"
out_recov: .asciiz "RECOVERED  SECOND CAUGHT"
out_both: .asciiz "BOTH PASSED  ORBIT DRIFT"
c_zero: .asciiz "NONE OF SIX  R SAME  A NEW"
c_one: .asciiz "ONE OF SIX   R SAME  A NEW"
c_two: .asciiz "TWO OF SIX   R SAME  A NEW"
c_three: .asciiz "THREE OF SIX R SAME  A NEW"
c_four: .asciiz "FOUR OF SIX  R SAME  A NEW"
c_five: .asciiz "FIVE OF SIX  R SAME  A NEW"
c_six: .asciiz "ALL SIX SAFE  CLEAN ORBIT"
controls: .asciiz "UP DOWN STEER   A REDIRECT"
.ifndef COMET_GAME
survey_hint: .asciiz "A RETRY   HOLD Y TO SURVEY"
convoy_hint: .asciiz "A NEW SHIFT  R RETRY SAME"
.endif
rti_stub: rti
.byte "TOKENS4SNES-DISPATCH",0
palette: .res 32
chart: .res 896
.ifdef COMET_MODE1
tiles: .res 4096
.else
tiles: .res 8192
.endif
.segment "HEADER"
.byte "SUPER COMET DISPATCH "
.byte $20,0,5,0,1,0,0
.word 0,0
.segment "VECTORS"
.word 0,0,rti_stub,rti_stub,rti_stub,rti_stub,0,rti_stub
.word 0,0,rti_stub,0,rti_stub,rti_stub,reset,rti_stub
