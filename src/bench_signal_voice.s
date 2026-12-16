; Concurrent Signal Voice diagnostic cartridge (#8, speech.md Option A).
; Runs a deterministic Mode-7-safe 8-token compute workload + live caption +
; operator portrait mouth sync concurrently with streaming formant-wave speech
; to the SPC700 over $2140-$2143.
;
; Pad controls at boot / live:
;   Normal: Voice ON + 8-token compute + live caption + mouth sync
;   Hold Y at boot: Voice MUTED (verifies identical tokens/CRC/caption)
;   Hold X at boot: Fault drill (invalid phone $77 + 20-event queue flood + cancel)
;   Press B live:   Mid-utterance cancel/flush ($FE -> zero stale audio)
.p816
.smart
.include "hw.inc"
.include "ppu_init.inc"

W_CANARY       = $01b0
W_DONE         = $0300
W_TOKENS       = $0302 ; 8 bytes: $0302..$0309
W_TOK_CRC      = $030a ; u16 CRC-16/CCITT
W_SENT         = $030c ; u16 events sent
W_FIRST_SENT_F = $030e ; u16 VBlank frame of first event send
W_LAST_STATUS  = $0310 ; u8 last SPC $2141 status
W_CANCEL_F     = $0312 ; u16 VBlank frame when B cancel sent
W_FRAMES       = $0314 ; u16 VBlank frame counter
W_EPOCH        = $0316 ; u8 current mailbox epoch
W_CANCELLED    = $0318 ; u8
W_BOOT_PAD     = $031a ; u16 pad sampled on frame 1
W_PAD          = $031c ; u16 current pad
W_EDGE         = $031e ; u16 rising pad edge
W_TOK_IDX      = $0320 ; u16 0..8
W_STEP_IDX     = $0322 ; u16 compute rounds per token
W_STATE_CRC    = $0324 ; u16 rolling CRC
W_HUD_DIRTY    = $0326 ; u8
W_PHONE_IDX    = $0328 ; u16 next phone event index
W_FAULT_MODE   = $032a ; u8
W_MOUTH_SEEN   = $032c ; u8 bitmask of mouth poses observed on $2142
W_FIRST_MOUTH_F = $032e ; u16 first frame where mouth pose != $ff/3

W_STATE        = $0340 ; 64-byte neural state buffer ($0340..$037f)
W_HUD          = $0400 ; 64-byte caption row 26 DMA buffer

FONT           = PORTRAIT_BYTES/32 - 27
CANARY_VAL     = $ac35
TOK_COUNT      = 8
ROUNDS_PER_TOK = 48

.segment "CODE"

.proc rti_stub
    rti
.endproc

.proc nmi_isr
    php
    rep #$30
    .a16
    .i16
    pha
    phx
    phy
    sep #$20
    .a8
    lda a:$4210
    rep #$20
    .a16
    inc a:W_FRAMES
    sep #$20
    .a8
    ; Inline row-26 HUD DMA if dirty (preflight requires no JSR in NMI).
    lda a:W_HUD_DIRTY
    beq @nmi_mouth
    stz a:W_HUD_DIRTY
    lda #$80
    sta VMAIN
    lda #$40
    sta VMADD
    lda #$23
    sta VMADD+1
    lda #1
    sta a:$4300
    lda #$18
    sta a:$4301
    ldx #W_HUD
    stx a:$4302
    stz a:$4304
    ldx #64
    stx a:$4305
    lda #1
    sta a:$420b
@nmi_mouth:
    ; Inline portrait_poll on exact VBlank (4 bytes to BG1 mouth cells).
    lda a:$2142
    cmp a:$18
    beq @nmi_track
    sta a:$18
    cmp #3
    bcc @m_pose
    lda #3
@m_pose:
    rep #$20
    .a16
    and #$00ff
    asl
    asl
    tax
    lda #$2000+14*32+15
    sta VMADD
    lda portrait_poses,x
    sta VMDATAL
    lda portrait_poses+2,x
    sta VMDATAL
    sep #$20
    .a8
@nmi_track:
    ; Record observed mouth poses and first non-idle mouth frame on exact VBlank.
    lda a:$2142
    cmp #3
    bcs @nmi_done
    rep #$20
    .a16
    and #$0003
    tax
    sep #$20
    .a8
    lda a:bit_mask,x
    ora a:W_MOUTH_SEEN
    sta a:W_MOUTH_SEEN
    rep #$20
    .a16
    lda a:W_FIRST_MOUTH_F
    bne @nmi_done
    lda a:W_FRAMES
    sta a:W_FIRST_MOUTH_F
@nmi_done:
    rep #$30
    .a16
    .i16
    ply
    plx
    pla
    plp
    rti
.endproc

.proc reset
    .a8
    .i8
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

    lda #CANARY_VAL
    sta a:W_CANARY
    ldx #0
@clr:
    stz a:$0300,x
    inx
    inx
    cpx #$0180
    bne @clr

    ; Initialize deterministic 64-byte state vector for 8-token compute workload.
    sep #$20
    .a8
    ldx #0
@init_st:
    txa
    asl
    eor #$5a
    sta a:W_STATE,x
    inx
    cpx #64
    bne @init_st

    lda #$80
    sta INIDISP
    ppu_quiet
    stz NMITIMEN
    jsr portrait_init
    jsr install_station_audio
    sta a:W_EPOCH

    ; Blank row 26 HUD buffer
    rep #$20
    .a16
    ldx #0
@clr_hud:
    lda #FONT
    sta a:W_HUD,x
    inx
    inx
    cpx #64
    bne @clr_hud
    lda #1
    sta a:W_HUD_DIRTY
    lda #$ffff
    sta a:W_STATE_CRC
    sta a:W_PAD

    sep #$20
    .a8
    lda #$81
    sta NMITIMEN ; enable VBlank NMI + auto joypad read

    ; Sample frame-1 boot controls (Y = mute, X = fault drill).
    jsr wait_vblank
    rep #$20
    .a16
    lda a:$4218
    sta a:W_BOOT_PAD
    sta a:W_PAD

    ; Y ($4000) held at boot -> send MUTE ($FD, 1) before starting speech.
    bit #$4000
    beq @chk_fault
    sep #$20
    .a8
    lda #$fd
    ldx #$0001
    jsr send_spc
    rep #$20
    .a16
    bra @main_loop

@chk_fault:
    lda a:W_BOOT_PAD
    bit #$0040 ; X ($0040) held at boot -> run invalid ID + queue flood fault drill!
    beq @main_loop
    sep #$20
    .a8
    lda #1
    sta a:W_FAULT_MODE
    ; 1) Inject invalid phone ID $77 -> must set bit 7 ($80) in status without hang.
    lda #$77
    ldx #$0004
    jsr send_spc
    ; 2) Flood 20 rapid valid events into 16-entry queue -> must set overflow ($40).
    ldy #20
@flood:
    phy
    lda #4 ; AA
    ldx #$0810 ; dur=16, f0=8
    jsr send_spc
    ply
    dey
    bne @flood
    ; Record status before cancelling cleanly so inference still completes clean!
    lda a:$2141
    sta a:W_LAST_STATUS
    lda #$fe ; CANCEL/FLUSH
    ldx #$0000
    jsr send_spc
    rep #$20
    .a16

@main_loop:
    .a16
    jsr wait_vblank

    ; Update rising edge + check B ($8000) cancel!
    lda a:W_PAD
    eor #$ffff
    and a:$4218
    sta a:W_EDGE
    lda a:$4218
    sta a:W_PAD

    lda a:W_EDGE
    bit #$8000
    beq @step_work
    lda a:W_CANCELLED
    and #$00ff
    bne @step_work
    sep #$20
    .a8
    lda #1
    sta a:W_CANCELLED
    lda #$fe ; CANCEL/FLUSH immediately
    ldx #$0000
    jsr send_spc
    rep #$20
    .a16
    lda a:W_FRAMES
    sta a:W_CANCEL_F

@step_work:
    ; Advance deterministic 8-token compute workload (1 token per 2 frames,
    ; streaming speech events concurrently while compute is actively running!).
    lda a:W_DONE
    bne @main_loop

    ; Queue caption & next phone event if not cancelled and not in fault mode.
    lda a:W_CANCELLED
    and #$00ff
    bne @do_compute
    lda a:W_FAULT_MODE
    and #$00ff
    bne @do_compute
    ; Reveal caption on frame 2 and stream 1 phone per frame until all phones sent.
    lda a:W_PHONE_IDX
    cmp a:phone_count
    bcs @do_compute
    cmp #0
    bne @send_next_ph
    jsr build_caption_hud
    lda a:W_FRAMES
    sta a:W_FIRST_SENT_F
@send_next_ph:
    ; Each phone record in ROM is 3 bytes: (phone_id, dur_ticks, f0_idx)
    lda a:W_PHONE_IDX
    asl
    clc
    adc a:W_PHONE_IDX
    tax
    sep #$20
    .a8
    lda a:phone_stream+2,x ; f0_idx
    xba
    lda a:phone_stream+1,x ; dur_ticks
    rep #$20
    .a16
    tay ; Y low = dur, Y high = f0_idx
    sep #$20
    .a8
    lda a:phone_stream,x ; phone_id
    tyx
    jsr send_spc
    rep #$20
    .a16
    inc a:W_PHONE_IDX
    inc a:W_SENT

@do_compute:
    ; Run one Mode-7-safe compute block on W_STATE[0..63] and emit token every 2 frames.
    jsr compute_step
    lda a:W_TOK_IDX
    cmp #TOK_COUNT
    bcs @mark_done
    jmp @main_loop
@mark_done:
    lda a:W_STATE_CRC
    sta a:W_TOK_CRC
    lda #1
    sta a:W_DONE
    jmp @main_loop
.endproc

; Wait for next VBlank NMI tick and auto-joypad completion (HUD + mouth run in NMI).
.proc wait_vblank
    .a16
    .i16
    lda a:W_FRAMES
@wait_nmi:
    cmp a:W_FRAMES
    beq @wait_nmi
    sep #$20
    .a8
@j1:
    lda a:$4212
    and #1
    bne @j1
    rep #$20
    .a16
    rts
.endproc

bit_mask: .byte 1, 2, 4, 8

; Send command A = $2141 (phone_id/cmd), X low = $2142 (dur), X high = $2143 (f0_idx).
.proc send_spc
    .a8
    .i16
    sta a:$2141
    rep #$20
    .a16
    txa
    sep #$20
    .a8
    sta a:$2142
    xba
    sta a:$2143
    lda a:W_EPOCH
    inc a
    bne @nz
    inc a
@nz:
    sta a:W_EPOCH
    sta a:$2140
    ldy #0
@wait_ack:
    dey
    beq @timeout
    cmp a:$2140
    bne @wait_ack
@timeout:
    lda a:$2141
    ora a:W_LAST_STATUS
    sta a:W_LAST_STATUS
    rts
.endproc

; Mode-7-safe deterministic 65816 compute step updating W_STATE[0..63] and emitting
; 1 token + updating CRC-16/CCITT every 2 frames (zero $211B-$2120 or $4202/$4203).
.proc compute_step
    .a16
    .i16
    ldy #ROUNDS_PER_TOK
@round:
    sep #$20
    .a8
    ldx #0
    lda a:W_STATE+63
@mix:
    clc
    adc a:W_STATE,x
    asl
    adc a:W_STATE,x
    eor #$3d
    sta a:W_STATE,x
    inx
    cpx #64
    bne @mix
    rep #$20
    .a16
    dey
    bne @round

    inc a:W_STEP_IDX
    lda a:W_STEP_IDX
    and #1
    bne @ret

    ; Emit one token byte from folded state and fold into CRC-16/CCITT.
    ldx a:W_TOK_IDX
    cpx #TOK_COUNT
    bcs @ret
    sep #$20
    .a8
    lda a:W_STATE
    eor a:W_STATE+21
    eor a:W_STATE+42
    sta a:W_TOKENS,x
    jsr crc16_byte
    rep #$20
    .a16
    inc a:W_TOK_IDX
@ret:
    rts
.endproc

.proc crc16_byte
    .a8
    .i16
    ; Fold A into W_STATE_CRC (poly $1021, bitwise exact).
    eor a:W_STATE_CRC+1
    sta a:W_STATE_CRC+1
    ldy #8
@bit:
    rep #$20
    .a16
    lda a:W_STATE_CRC
    asl
    bcc @nx
    eor #$1021
@nx:
    sta a:W_STATE_CRC
    sep #$20
    .a8
    dey
    bne @bit
    rts
.endproc

.proc build_caption_hud
    .a16
    .i16
    ldx #0
    ldy #4 ; start at column 2 on row 26
@lp:
    lda a:caption_text,x
    and #$00ff
    beq @done
    cmp #' '
    beq @sp
    cmp #'.'
    beq @sp
    sec
    sbc #'A'-1
    bra @put
@sp:
    lda #0
@put:
    clc
    adc #FONT
    sta a:W_HUD,y
    iny
    iny
    inx
    bra @lp
@done:
    lda #1
    sta a:W_HUD_DIRTY
    rts
.endproc

caption_text: .asciiz "LOUD NOISE"

.byte "SIG-VOICE-STREAM",0
phone_count:  .word 0
phone_stream: .res 96 ; up to 32 * 3-byte events (phone_id, dur_ticks, f0_idx)

.include "station_audio.inc"
.include "voice_portrait.inc"

.segment "HEADER"
    .byte "SIGNAL VOICE LIVE    "
    .byte $20, $00, $05, $00, $01, $00, $00
    .word 0, 0

.segment "VECTORS"
    .word 0, 0, rti_stub, rti_stub, rti_stub, nmi_isr, 0, rti_stub
    .word 0, 0, rti_stub, 0, rti_stub, nmi_isr, reset, rti_stub
