; Super Midnight Signal, authored Cape Orion night watch.
.p816
.smart
.include "hw.inc"
.include "ppu_init.inc"
.include "night_beam.inc"
PAGE = $1540
PICK = $1542
CLUE = $1544
PREV = $1546
ARCHIVE = $1548
SHADOW = $0800
VOICE = $7e3304
VISIBLE_PIECE = $7e33c4
.segment "CODE"
.ifdef NIGHT_JA
.include "night_ja.inc"
.else
NIGHT_FONT_BYTES = 480
.macro caption message
    .asciiz message
.endmacro
.endif

.macro upload source, target, size
    rep #$20
    .a16
    lda #target
    sta VMADD
    lda #source
    sta a:$4302
    lda #size
    sta a:$4305
    sep #$20
    .a8
    lda #1
    sta a:$420b
.endmacro

.ifdef LIVE_NIGHT
    jmp reset
    jmp return_voice
    jmp cancel_voice
.include "midnight_live.inc"
.include "station_audio.inc"
.endif
.include "night_log.inc"
.assert SHADOW >= $0200 && SHADOW+2048 <= PAGE, error, "watch map crosses stack or page state"
.assert ARCHIVE+2 <= LOG_SLOT && LOG_ENTRIES+2 <= $2000, error, "watch log crosses scene state or mirror"
.ifdef LIVE_NIGHT
.assert RADIO_DP >= $0200 && RADIO_DP+RT_GENERATED+2 <= SHADOW, error, "radio control block overlaps stack or map"
.assert VOICE_ROW+58 <= CUE_EPOCH && CUE_EPOCH+2 <= ARCHIVE_MODE, error, "radio DMA source crosses control fields"
.assert ARCHIVE_MODE+2 <= VISIBLE_PIECE && VISIBLE_PIECE+2 <= AIR_COUNT, error, "radio progress fields overlap"
.assert AIR_COUNT+2 <= AIR_IDS && AIR_IDS+16 <= RADIO_ID, error, "radio token record crosses count or ID"
.assert RADIO_ID+2 <= RADIO_EPOCH && RADIO_EPOCH+2 <= PULSE_SEED, error, "radio backend fields overlap"
.assert PULSE_SEED+2 <= PULSE_STATE && PULSE_STATE+2 <= $7e4000, error, "radio seed crosses stock KV cache"
.endif
.proc reset
    sei
    clc
    xce
    cld
    rep #$30
    .a16
    .i16
    lda #0
    tcd
    ldx #$01ff
    txs
.ifdef STACK_FILL
    ; Diagnostic cold boot only, before the first push. Both fill values
    ; take the same cycles. Restore the ordinary reset register values.
    lda #STACK_FILL
    ldx #$01fe
@stack_fill:
    sta f:$7e0000,x
    dex
    dex
    cpx #$00fe
    bne @stack_fill
    lda #0
    ldx #$01ff
.endif
    phk
    plb
    stz a:PAGE
.ifdef LIVE_NIGHT
    stz a:$0010
    lda #RADIO_DP
    tcd
    lda #1
    jsr rt_init
    lda #0
    tcd
    sta f:VOICE
    sta f:VOICE_LEN
    sta f:ARCHIVE_MODE
    sta f:CUE_EPOCH
    sta f:VISIBLE_PIECE
.ifdef CAPE_HV_TRACE
    ldx #0
@zero_hv:
    sta f:$7e3800,x
    inx
    inx
    cpx #$0030
    bne @zero_hv
    sep #$20
    .a8
    lda a:$213f
    rep #$20
    .a16
    lda #0
.endif
.endif
    stz a:PICK
    stz a:CLUE
    stz a:ARCHIVE
    ; A button held through power-on is not a press until it is released.
    lda #$ffff
    sta a:PREV
    lda #0
    sta f:$7e3310
    sep #$20
    .a8
    lda #$8f
    sta INIDISP
    ppu_quiet
    stz NMITIMEN
    stz HDMAEN
    stz TM
    stz TS
    lda #9
    sta BGMODE
    stz BG1SC
    lda #4
    sta BG3SC
    lda #$21
    sta BG12NBA
    lda #4
    sta BG34NBA
    stz BG1HOFS
    stz BG1HOFS
    stz BG2HOFS
    stz BG2HOFS
    stz BG3HOFS
    stz BG3HOFS
    lda #$ff
    sta BG1VOFS
    stz BG1VOFS
    sta BG3VOFS
    stz BG3VOFS
    sta BG2VOFS
    stz BG2VOFS
    lda #$80
    sta VMAIN
    stz CGADD
    ldx #0
@color:
    lda colors,x
    sta CGDATA
    inx
    cpx #64
    bne @color
    lda #1
    sta a:$4300
    lda #$18
    sta a:$4301
.ifdef LIVE_NIGHT
    lda #$0f
    sta a:$4304
.else
    stz a:$4304
.endif
    upload scene_map, 0, 2048
    upload scene_tiles, $1000, 8192
    upload font, $4000, NIGHT_FONT_BYTES
.ifdef LIVE_NIGHT
    upload flash_tiles, $4600, 96
.endif
    upload beam_tiles, $2000, 4096
    ; Fill the four 32x32 maps first so random VRAM cannot show below the beam.
    lda #9
    sta a:$4300
    upload zero_byte, $5000, 8192
    lda #1
    sta a:$4300
    .repeat 4,I
        upload beam_maps+I*512, $5000+I*$0400, 512
    .endrepeat
    lda #$50
    sta BG2SC
    jsr repaint
    lda #7
    sta TM
    lda #$0f
    sta INIDISP
    lda #1
    sta NMITIMEN
input_loop:
@visible:
    lda a:$4212
    bmi @visible
@blank:
    lda a:$4212
    bpl @blank
@start_read:
    lda a:$4212
    bpl @visible
    and #1
    beq @start_read
@finish_read:
    lda a:$4212
    and #1
    bne @finish_read
    sweep_beam
    rep #$20
    .a16
    lda a:PREV
    eor #$ffff
    and a:$4218
    ldx a:$4218
    stx a:PREV
.ifdef LIVE_NIGHT
    bit #$4000
    beq @receiver
    ldx a:PAGE
    bne @receiver
    lda f:ARCHIVE_MODE
    eor #1
    sta f:ARCHIVE_MODE
    jmp @paint
@receiver:
.endif
    bit #$0040
    beq @ordinary
    ldx a:PAGE
    cpx #1
    bne :+
    jsr load_log
    lda a:LOG_COUNT
    beq @callback_idle
    lda #1
    sta a:ARCHIVE
    jmp @paint
@callback_idle:
    jmp @idle
:
    cpx #2
    bne @ordinary
.ifdef LIVE_NIGHT
    lda f:ARCHIVE_MODE
    bne :+
    jmp request_voice
:
.endif
    lda #1
    sta a:ARCHIVE
    jmp @paint
@ordinary:
    bit #$2000
    beq :+
    ldx a:PAGE
    bne :+
    lda #5
    sta a:PAGE
    bra @paint
:
    bit #$8000
    bne @back
    bit #$0f00
    bne @pick
    bit #$1080
    bne @confirm
    bra @idle
@back:
    lda a:PAGE
    beq @idle
    cmp #3
    bcs @title
    dec a:PAGE
    bra @default_pick
@pick:
    lda a:PAGE
    beq @idle
    cmp #3
    bcs @idle
    lda a:PICK
    eor #1
    sta a:PICK
    bra @paint
@confirm:
    lda a:PAGE
    cmp #3
    bcs @title
    cmp #1
    bne @advance
    ldx a:PICK
    stx a:CLUE
@advance:
    inc a:PAGE
    lda a:PAGE
    cmp #3
    bne @default_pick
    jsr file_night
    lda #3
    clc
    adc a:PICK
    sta a:PAGE
    bra @default_pick
@title:
    stz a:PAGE
    stz a:CLUE
@default_pick:
    stz a:ARCHIVE
.ifdef LIVE_NIGHT
    lda #0
    sta f:VOICE
    sta f:VOICE_LEN
.endif
    stz a:PICK
@paint:
    jsr repaint
@idle:
    sep #$20
    .a8
    jmp @visible
.endproc

poll_watch = reset::input_loop

; Compose in the mirror, then wait for the next VBlank if the screen is on.
.proc repaint
    rep #$30
    .a16
    .i16
    ldx #0
    lda #0
@clear:
    sta a:SHADOW,x
    inx
    inx
    cpx #2048
    bne @clear
    lda a:PAGE
    asl a
    tax
    ldy pages,x
@line:
    lda $0000,y
    beq @end
    cmp #$fffe
    bne :+
    jmp @transfer_page
:
    cmp #$ffff
    beq @upload
    tax
    iny
    iny
@char:
    lda $0000,y
    and #$ff
    iny
    cmp #0
    beq @line
    cmp #32
    bne @letter
    lda #64
@letter:
    sec
    sbc #64
    ora #$2000
    sta a:SHADOW,x
    inx
    inx
    bra @char
@end:
    lda a:PAGE
    beq @upload
    cmp #3
    bcs @upload
    lda a:PICK
    beq @cursor_a
    lda #$201b
    sta a:SHADOW+24*64+4
    bra @clue
@cursor_a:
    lda #$201b
    sta a:SHADOW+22*64+4
@clue:
    lda a:PAGE
    cmp #2
    bne @upload
    lda a:CLUE
    bne @cadence
    ldy #stamp
    bra @line
@cadence:
    ldy #pulse
    bra @line
@upload:
    lda a:PAGE
    cmp #1
    bne @other_page
    jsr load_log
    lda a:LOG_COUNT
    beq @other_page
    ldy #callback_hint
    lda a:ARCHIVE
    beq @show_call
    lda a:LOG_ENTRIES
    and #3
    asl a
    tax
    ldy callbacks,x
@show_call:
    jmp @line
@other_page:
.ifdef LIVE_NIGHT
    lda a:PAGE
    bne @entry_audio
    ldy #receiver_live
    lda f:ARCHIVE_MODE
    beq @receiver_label
    ldy #receiver_archive
@receiver_label:
    jmp @line
@entry_audio:
    lda f:ARCHIVE_MODE
    beq @transfer_page
.endif
    lda a:PAGE
    cmp #2
    bne @other
    lda a:ARCHIVE
    beq @hint
    lda a:CLUE
    bne @bells
    ldy #old_voice
    bra @archive
@bells:
    ldy #old_bells
    bra @archive
@hint:
    ldy #archive_hint
@archive:
    ; These final lines terminate at the common transfer path.
    jmp @line
@other:
@transfer_page:
    lda a:PAGE
    cmp #5
    bne :+
    jsr draw_log
:
.ifdef LIVE_NIGHT
    lda f:ARCHIVE_MODE
    bne :+
    jsr draw_voice
:
.endif
    sep #$20
    .a8
@out:
    lda a:$4212
    bmi @out
@in:
    lda a:$4212
    bpl @in
@transfer:
    ; Prefix restore used channel zero for $2180. Re-establish the complete
    ; tilemap transfer contract on every handoff from inference.
    lda #$80
    sta VMAIN
    lda #1
    sta a:$4300
    lda #$18
    sta a:$4301
    lda #$7e
    sta a:$4304
    upload SHADOW, $0400, 2048
    rts
.endproc
.macro line row, col, message
    .local caption_start
    .word row*64+col*2
caption_start:
    caption message
    .assert row >= 1 && row <= 26 && col >= 2, error, "caption outside the CRT safe rows"
    .assert * - caption_start + col <= 31, error, "caption crosses the CRT safe column 29"
.endmacro
pages: .word title, watch, entry, corrected, original, logbook
callbacks: .word date_changed, channel_clear, voice_named, tape_slowed
title:
    line 17,2,"MIDNIGHT SIGNAL"
    line 20,2,"CAPE ORION IS CALLING"
.ifndef LIVE_NIGHT
    line 22,2,"MODEL OFF   ARCHIVE REEL"
.endif
    line 24,2,"A  TAKE THE NIGHT WATCH"
    line 26,2,"SELECT  PAST NIGHTS"
    .word 0
watch:
    line 16,2,"CAPE ORION"
    line 17,2,"A DEAD RELAY IS ON THE AIR"
    line 22,4,"CHECK THE VOICE STAMP"
    line 24,4,"COUNT THE SERVICE PULSES"
    line 26,2,"PAD  TUNE  A  LOG  B  BACK"
    .word 0
callback_hint:
    line 19,2,"X  ANSWER THE DAY WATCH"
    .word $fffe
date_changed:
    line 19,2,"WE MOVED THE CHART DATE"
    line 20,2,"THAT VOICE WAS LAST WINTER"
    .word $fffe
channel_clear:
    line 19,2,"CHANNEL MARKED AS OLD TAPE"
    line 20,2,"THE NIGHT BOAT CAN USE IT"
    .word $fffe
voice_named:
    line 19,2,"WE PLAYED THE VOICE FOR MIRA"
    line 20,2,"SHE KNEW WHO WAS ON WATCH"
    .word $fffe
tape_slowed:
    line 19,2,"WE SLOWED YOUR TAPE BY HALF"
    line 20,2,"A BREATH AFTER PULSE THREE"
    .word $fffe
entry:
    line 16,2,"WATCH LOG"
    line 22,4,"FILE A CORRECTION"
    line 24,4,"KEEP THE RAW ENTRY"
    line 26,2,"PAD  PICK  A  FILE  B  BACK"
    .word 0
stamp:
    line 17,2,"THE VOICE STAMP PREDATES YOU"
    .word $ffff
pulse:
    line 17,2,"THREE PULSES ON AN OLD TAPE"
    .word $ffff
.ifdef LIVE_NIGHT
receiver_live:
    line 22,2,"MODEL ON   Y  SWITCH TO TAPE"
    .word $fffe
receiver_archive:
    line 22,2,"MODEL OFF  Y  SWITCH TO LIVE"
    .word $fffe
.endif
archive_hint:
    line 19,2,"X  HEAR THE ARCHIVE"
    .word $fffe
old_voice:
    line 19,2,"TAPE  I KEPT THE LAMP LIT"
    .word $fffe
old_bells:
    line 19,2,"TAPE  THREE BELLS THEN HOME"
    .word $fffe
corrected:
    line 17,2,"CORRECTION FILED"
    line 20,2,"DAY WATCH CHANGES THE CHART"
    line 22,2,"THE TAPE STAYS IN THE LOG"
    line 26,2,"A OR B  ANOTHER NIGHT"
    .word 0
original:
    line 17,2,"RAW ENTRY KEPT"
    line 20,2,"THE DAY CREW CAN HEAR IT ALL"
    line 22,2,"YOUR QUESTION STAYS OPEN"
    line 26,2,"A OR B  ANOTHER NIGHT"
    .word 0
logbook:
    line 16,2,"PAST NIGHTS"
    line 26,2,"A OR B  RETURN TO TITLE"
    .word 0
rti_stub: rti
.byte "TOKENS4SNES-MIDNIGHT",0
colors: .res 64
scene_map: .res 2048
scene_tiles: .res 8192
font: .res NIGHT_FONT_BYTES
beam_tiles: .res 4096
beam_maps: .res 2048
zero_byte: .byte 0
.ifdef LIVE_NIGHT
.byte "TOKENS4SNES-DISPLAY",0
display_offsets: .res 1024
display_pieces: .res 8192
.endif
.segment "HEADER"
.byte "SUPER MIDNIGHT SIGNAL"
.byte $20,$02,$05,$05,$01,$00,$00
.word 0,0
.segment "VECTORS"
.word 0,0,rti_stub,rti_stub,rti_stub,rti_stub,0,rti_stub
.word 0,0,rti_stub,0,rti_stub,rti_stub,reset,rti_stub
