; Compact textbook PPU dot. The host fills the two contiguous weight
; matrices and their input vectors in the marked payload before reset.
; Copy each vector to WRAM once. Each row returns a signed 24-bit sum.
.p816
.smart
.include "hw.inc"
.include "ppu_init.inc"
.ifdef STATION_PLAY
.include "station_play_layout.inc"
.endif
.if .defined(WIDE_DRAFT) .or .defined(TERMINAL_SETTINGS)
.include "terminal_layout.inc"
.endif
.if .defined(MUSEUM_LIVE) .or .defined(COMET_LIVE) .or .defined(NOTICE_LIVE) .or .defined(TURTLE_LIVE) .or .defined(CLUB_LIVE)
SCENE_LIVE = 1
.endif
.ifdef NIGHT_ENTRY
.include "night_beam.inc"
.endif
.segment "CODE"
.ifdef FIRST_LAYER
    jmp layer_body
.ifdef FERRY_CARD
    jmp reset
.endif
.ifdef TERMINAL_INPUT
    ; All layer banks reach the editor through this fixed bank-zero entry.
    jmp edit_again
.ifdef ACTION_INPUT
    jmp action_next_entry
.endif
.elseif .defined(SCENE_LIVE)
    jml f:$8f8006
.elseif .defined(NIGHT_ENTRY)
    jmp abort_night
    jmp start_night
    jmp describe_night
    jmp resume_night
.endif
.endif

; At these boundaries the accumulator is disposable. Leave an interrupted
; matrix only after the NMI has returned with all caller registers restored.
.macro check_edit
.ifdef FERRY_CARD
    ; NMI latches a fresh B press while the ferry is underway. Return to
    ; bank zero with NMI paused, reset the stack, and reopen only a committed card.
    sep #$20
    .a8
    lda f:$7e3759
    beq :+
    lda #1
    sta f:$004200
    jml f:$008003
:
.endif
.ifdef KEYBOARD_MODEL
    sep #$20
    .a8
.ifdef TURTLE_LIVE
    lda f:$7e3690
    cmp f:$7e3692
    beq :+
    jsl f:$8f800c
:
.endif
    lda f:$7e3205
    beq :+
    jml f:$008003
:
.endif
.endmacro

; Indexed station diagnostics store at most six 16-bit vocabulary IDs.
STATION_ROW_IDS = $7e3700
STATION_ROW_CURSOR = $0094
; Word-format diagnostics expand the 172-byte input to 344 bytes.
MATRIX_INPUT = $0700
.assert MATRIX_INPUT >= $0200 && MATRIX_INPUT+344 <= $0900, error, "matrix input crosses stack or scaled output"

; Select the instruction addressing mode as well as the register address.
; WRAM operands are valid in both cartridge mirrors.
.ifdef WRAM_DP
.define MAC_WORD_PORT a:$211a
.define MAC_A a:$211b
.define MAC_B a:$211c
.define PRODUCT_LOW a:$2134
.define PRODUCT_MID a:$2135
.define LATCH_HV a:$2137
.define HCOUNT a:$213c
.define VCOUNT a:$213d
.define ACC_LOW z:$12
.define ACC_MID z:$13
.define ACC_HIGH z:$14
.define RESULT_INDEX_LOW z:$18
.define RESULT_INDEX_HIGH z:$19
.define CORRECTION_LOW z:$1a
.define CORRECTION_HIGH z:$1b
.else
.define MAC_WORD_PORT z:$1a
.define MAC_A z:$1b
.define MAC_B z:$1c
.define PRODUCT_LOW z:$34
.define PRODUCT_MID z:$35
.ifdef CALLER_STATE
; Timing marks run in the caller, where D belongs to the display.
.define LATCH_HV a:$2137
.define HCOUNT a:$213c
.define VCOUNT a:$213d
.else
.define LATCH_HV z:$37
.define HCOUNT z:$3c
.define VCOUNT z:$3d
.endif
.define ACC_LOW a:$0012
.define ACC_MID a:$0013
.define ACC_HIGH a:$0014
.define RESULT_INDEX_LOW a:$0018
.define RESULT_INDEX_HIGH a:$0019
.define CORRECTION_LOW a:$001a
.define CORRECTION_HIGH a:$001b
.endif

.proc rti_stub
    rti
.endproc

.ifdef FERRY_CARD
; Ferry Post at sea. Every 16 fields, show zero to three radio dots after
; RECEIVING HARBOR RADIO on map row 18. Sample auto-read for a fresh B edge
; into FERRY_CANCEL. Long addressing only: no direct page, data bank, kernel
; register or PPU multiply latch is used.
FERRY_TICK = $7e3756
FERRY_PHASE = $7e3757
FERRY_B_HELD = $7e3758
FERRY_CANCEL = $7e3759
.proc ferry_nmi
    rep #$20
    .a16
    pha
    sep #$20
    .a8
    lda f:$004210
@poll_start:
    lda f:$004212
    bmi :+
    bra @dots
:
    and #1
    beq @poll_start
@auto_read:
    lda f:$004212
    and #1
    bne @auto_read
    lda f:$004219
    and #$80
    beq @b_released
    lda f:FERRY_B_HELD
    bne @dots
    lda #1
    sta f:FERRY_CANCEL
    bra @dots
@b_released:
    lda #0
    sta f:FERRY_B_HELD
@dots:
    lda f:FERRY_TICK
    inc a
    sta f:FERRY_TICK
    and #$0f
    bne @return
    lda f:FERRY_TICK
    lsr a
    lsr a
    lsr a
    lsr a
    and #3
    sta f:FERRY_PHASE
    lda #$80
    sta f:$002115
    rep #$20
    .a16
    lda #18*32+24
    sta f:$002116
    sep #$20
    .a8
    .repeat 3, dot
    lda f:FERRY_PHASE
    cmp #dot+1
    lda #0
    bcc :+
    lda #28
:
    sta f:$002118
    lda #0
    sta f:$002119
    .endrepeat
@return:
    rep #$20
    .a16
    pla
    rti
.endproc
.endif

.ifdef TIMED
; Native NMI. DBR selects a system bank on both reset paths. Preserve A and
; flags. The counter advances at VBlank (line 225 in this non-overscan ROM).
.proc count_nmi
    rep #$20
    .a16
    pha
    sep #$20
    .a8
    lda a:$4210
    rep #$20
    .a16
    inc a:$0020
    pla
    rti
.endproc

; Capture the same NMI count on both sides of the latch/register reads.
; If a VBlank intervenes, take a fresh sample. X indexes a 7-byte record.
.proc mark
    .a8
    .i16
again:
    rep #$20
    .a16
    lda a:$0020
    sta a:$0030,x
    sep #$20
    .a8
    lda a:$213f
    lda LATCH_HV
    lda HCOUNT
    sta a:$0032,x
    lda HCOUNT
    sta a:$0033,x
    lda VCOUNT
    sta a:$0034,x
    lda VCOUNT
    sta a:$0035,x
    lda a:$213f
    sta a:$0036,x
    rep #$20
    .a16
    lda a:$0030,x
    cmp a:$0020
    sep #$20
    .a8
    bne again
    rts
.endproc
.endif

.ifdef SCALED
.include "projection_scale.inc"
.include "embedding.inc"
.ifdef FROM_TOKEN
.include "rms64.inc"
Q_M = N_M
Q_E = N_E
.include "rope64.inc"
.if ::TOKEN_POSITION = 0
.include "bos_attention.inc"
.endif
.endif
.endif

.macro projection weights, vector, width, result, data_bank, rows
    projection_rows weights, vector, width, result, data_bank, rows, 0
.endmacro

.macro projection_rows weights, vector, width, result, data_bank, rows, indexed
.local copy, row, term, positive, sign, keep, negative, correction
    .a8
    .i16
    ldy #0
.ifdef WORDMAC
    ldx #0
.endif
copy:
    lda vector,y
.ifdef WORDMAC
    sta a:MATRIX_INPUT,x
    inx
    lda #0
    sta a:MATRIX_INPUT,x
    inx
.else
    sta a:MATRIX_INPUT,y
.endif
    iny
    cpy #width
    bne copy
.ifdef BANKED
    lda #data_bank
    pha
    plb
.endif
.ifdef CHAIN
    ; With the same cyclic seed, the zero-weight pass gives exactly E.
    ; Accumulate -E once per input. Its magnitude is at most width*128.
    lda a:MATRIX_INPUT + width - 1
    sta MAC_B
    ldy #0
    stz CORRECTION_LOW
    stz CORRECTION_HIGH
correction:
    stz MAC_A
    lda a:MATRIX_INPUT,y
    sta MAC_B
    rep #$20
    .a16
    lda CORRECTION_LOW
    sec
    sbc PRODUCT_MID
    sta CORRECTION_LOW
    sep #$20
    .a8
    iny
    cpy #width
    bne correction
.endif
    ldx #0
    stz RESULT_INDEX_LOW
    stz RESULT_INDEX_HIGH
.if indexed
    stz a:STATION_ROW_CURSOR
    stz a:STATION_ROW_CURSOR+1
.endif
row:
.if indexed
    ; Original immutable 64-byte embedding row in its packed ROM bank.
    .assert width = 64, error, "indexed head requires 64-byte rows"
    rep #$20
    .a16
    ldx a:STATION_ROW_CURSOR
    lda f:STATION_ROW_IDS,x
    .repeat 6
        asl a
    .endrepeat
    tax
    inc a:STATION_ROW_CURSOR
    inc a:STATION_ROW_CURSOR
    sep #$20
    .a8
.endif
    check_edit
.ifdef CHAIN
    lda a:MATRIX_INPUT + width - 1
    sta MAC_B
    rep #$20
    .a16
    lda CORRECTION_LOW
    sta ACC_LOW
    sep #$20
    .a8
.else
    stz ACC_LOW
    stz ACC_MID
.endif
    stz ACC_HIGH
    ldy #0
.ifdef WORDMAC
    ; Seed old=0. Each 16-bit activation store leaves it zero for the next MAC.
    stz MAC_B
.endif
term:
.ifdef WORDMAC
    rep #$20
    .a16
    lda weights,x
    sta MAC_WORD_PORT
    lda a:MATRIX_INPUT,y
    sta MAC_B
    lda ACC_LOW
    clc
    adc PRODUCT_MID
.elseif .defined(CHAIN)
    lda weights,x
    sta MAC_A
    lda a:MATRIX_INPUT,y
    sta MAC_B
    rep #$20
    .a16
    lda ACC_LOW
    clc
    adc PRODUCT_MID
.else
    lda a:MATRIX_INPUT,y
    sta MAC_A
    bpl positive
    lda #$ff
    bra sign
positive:
    lda #0
sign:
    sta MAC_A
    lda weights,x
    sta MAC_B
    rep #$20
    .a16
    lda ACC_LOW
    clc
    adc PRODUCT_LOW
.endif
    sta ACC_LOW
    sep #$20
    .a8
    bvc keep
    ; N after the 16-bit add determines the direction of signed overflow.
    bmi negative
    dec a:$0014
    bra keep
negative:
    inc a:$0014
keep:
    inx
    iny
.ifdef WORDMAC
    inx
    iny
    cpy #width*2
.else
    cpy #width
.endif
    bne term
    ldy a:$0018
    rep #$20
    .a16
    lda ACC_LOW
    sta result,y
    sep #$20
    .a8
    lda ACC_HIGH
    sta result+2,y
    iny
    iny
    iny
    sty a:$0018
    cpy #rows*3
.if indexed && .defined(STATION_PLAY)
    beq :+
    jmp row
:
.else
    bne row
.endif
.ifdef BANKED
.ifndef CALLER_STATE
    phk
    plb
.endif
.endif
.endmacro

.ifdef CALLER_STATE
; Each matrix accepts the caller's display page and arbitrary system DBR.
; Switch to the code bank for the ROM vector copy, then the projection
; selects its packed weight bank. Restore both caller registers on return.
.macro callable_matrix name, weights, vector, width, result, data_bank
.proc name
    .a8
    .i16
    phd
    phb
    phk
    plb
    rep #$20
    .a16
.ifdef WRAM_DP
    lda #0
.else
    lda #$2100
.endif
    tcd
    sep #$20
    .a8
    projection weights, vector, width, result, data_bank, 64
    plb
    pld
    rts
.endproc
.endmacro
callable_matrix call_wq, WQ_ADDR, xq, 64, $0400, WQ_BANK
callable_matrix call_w2, W2_ADDR, x2, 172, $04c0, W2_BANK

; Save actual returned registers through long addresses, even if DBR is
; wrong. The records are outside both timed regions.
.macro record_caller slot
    ldx #slot
    rep #$20
    .a16
    phd
    pla
    sta f:$7e0060,x
    sep #$20
    .a8
    phb
    pla
    sta f:$7e0062,x
.endmacro
.endif

.ifdef BOS_LAYER
.include "bos_ff.inc"
.endif

.ifdef FIRST_LAYER
.if ::FIRST_LAYER < 2
CACHE_BASE = $7e4000 + FIRST_LAYER * 256 * 68
.else
CACHE_BASE = $7f0000 + (FIRST_LAYER - 2) * 256 * 68
.endif
    .assert .bankbyte(CACHE_BASE) = .bankbyte(CACHE_BASE + 256 * 68 - 1), error, "KV layer crosses bank"
.endif

.ifdef SEQUENCE
.include "sequence_attention.inc"
.assert FF_PACK+174 <= FF_H1, error, "packed activation overlaps feed-forward inputs"
.assert FF_END+128 <= SEQ_QUERY && SEQ_QUERY+66 <= SEQ_HEAD, error, "residual crosses saved query or head"
.assert SEQ_IDS+32 <= SEQ_EMB && SEQ_EMB+128 <= $2000, error, "short token history or embedding crosses its slot"
.endif

.if .defined(NIGHT_OUTPUT) .or .defined(SAVED_REPLAY) .or .defined(TERMINAL_SETTINGS)
.include "radio_sampler.inc"
.endif
.ifdef SAVED_REPLAY
.include "saved_replay.inc"
.endif
.ifdef DRY_OUTPUT
.include "dry_sampler.inc"
.endif

.ifdef PREFIX_LENGTH
.include "rom_prefix.inc"
.endif

.if .defined(TERMINAL_INPUT) .or .defined(NIGHT_ENTRY) .or .defined(SCENE_LIVE)
.include "terminal_nmi.inc"
.ifdef NIGHT_ENTRY
.include "night_flash_steps.inc"
.endif
.endif

.proc reset
    sei
    clc
    xce
    cld
.ifdef FERRY_CARD
    ; An in-flight return can arrive from any layer bank. Disable NMI before
    ; saved_boot reads SRAM or repaints the desk.
    phk
    plb
    sep #$20
    .a8
    stz a:$4200
    lda #0
    sta f:FERRY_CANCEL
.endif
    rep #$30
    .a16
    .i16
.ifdef SCENE_LIVE
    sep #$20
    .a8
    lda #1
    sta MEMSEL
    jml f:$8f8000
    .a16
.endif
.ifdef NIGHT_ENTRY
.ifdef FASTPATH
    sep #$20
    .a8
    lda #1
    sta MEMSEL
    jml f:$8f8000
.else
    jml f:$0f8000
.endif
night_entry:
    rep #$30
    .a16
    .i16
    phk
    plb
    lda #0
    tcd
    stx a:SEQ_TOKEN
    sty a:SEQ_PREFIX_LEN
    stz a:$0010
    lda #$0080
    sta f:$7e3204
    sep #$20
    .a8
    lda #$81
    sta NMITIMEN
    rep #$20
    .a16
.endif
.ifdef TERMINAL_INPUT
.ifdef TERMINAL_SETTINGS
.ifdef FASTPATH
    sep #$20
    .a8
    lda #1
    sta MEMSEL
    .byte $5c
    .word fast_editor
    .byte $80
fast_editor:
    rep #$20
    .a16
.endif
    lda #0
    sta f:TERMINAL_DECODE_MODE
    sta f:OPENING_MODE
.endif
    ; Power-on WRAM is not zero on a console. Clear the cancel flag and done
    ; byte so the first editor never reports an interrupted or finished turn.
    lda #0
    sta f:$7e3204
    stz a:$0010
    stz a:$1f70
.ifdef CHAT_CAST
    ; Session only. A retry of the free writer enters at edit_entry.
    sta f:$7e33f0
    sta f:$7e33f2
    sta f:$7e33f4
    sta f:$7e33f6
    ldx #238
@cast_clear:
    sta f:$7e3a00,x
    dex
    dex
    bpl @cast_clear
.endif
.ifdef STATION_PLAY
    lda #0
    sta f:SHIFT_STAGE
    sta f:SHIFT_FILINGS
    sta f:SHIFT_FILINGS+2
    sta f:SHIFT_MODEL_CALLS
.endif
edit_entry:
    rep #$30
    .a16
    .i16
    phk
    plb
.endif
.ifndef NIGHT_ENTRY
    ldx #$01ff
    txs
.endif
.ifdef TERMINAL_INPUT
    sep #$20
    .a8
    stz NMITIMEN
    rep #$20
    .a16
    stz a:$1f42
.ifdef CHAT_V1
    lda #0
    sta f:CHAT_STOP
.endif
.ifdef ACTION_INPUT
    lda #0
    sta f:$7e38b0
    sta f:$7e38b2
    sta f:$7e38b4
    sta f:$7e38b6
.endif
    lda #0
    tcd
.ifdef ACTION_INPUT
    sep #$20
    .a8
    lda #1
    sta a:$420d
    jsl f:$8e8000
.else
    jsl f:$0e8000
.ifdef CHAT_QUICK
    ; The encoder has returned with the complete joint BPE result.
    ; DMA is ours until joypad auto-read and the cancel NMI are re-enabled.
    rep #$30
    .a16
    .i16
    jsl f:$0e800f
    sta f:$7e33ee
.endif
.endif
.ifdef TERMINAL_SETTINGS
    ; Each submission owns a fresh draw stream, including a retry after B.
    rep #$20
    .a16
    lda f:TERMINAL_DECODE_MODE
    beq :+
    lda #$ace1
:
    sta f:PULSE_STATE
.endif
.ifdef ACTION_INPUT
    rep #$30
    .a16
    .i16
    lda a:SEQ_PREFIX_LEN
    asl a
    tax
@copy_prompt:
    dex
    dex
    lda a:$1f76,x
    sta f:$7e3900,x
    cpx #0
    bne @copy_prompt
action_next:
    rep #$30
    .a16
    .i16
    ldx #$01ff
    txs
    lda #0
    tcd
.endif
    rep #$30
    .a16
    .i16
    phk
    plb
    stz a:$0010
    lda #$0080
    sta f:$7e3204
    sep #$20
    .a8
    lda #$81
    sta a:$4200
    rep #$20
    .a16
.endif
.ifdef WRAM_DP
    lda #0
.else
    lda #$2100
.endif
    tcd
.ifdef SEQUENCE
.ifdef ACTION_INPUT
    ; Only a confirmed follow-up reaches here with a resident prefix. Later
    ; speculative phrase slots get overwritten as new observations advance.
    lda f:$7e38b6
    sta a:SEQ_POS
.elseif .defined(CHAT_QUICK)
    lda f:$7e33ee
    sta a:SEQ_POS
.else
    stz a:SEQ_POS
.endif
    stz a:SEQ_HEADS_DONE
.ifdef SAVED_REPLAY
    .if ::FIRST_LAYER = 0
    jsr saved_boot
.ifdef FERRY_CARD
    ; Restate bank zero so the FastROM enable below is a provable bank-zero store.
    phk
    plb
.endif
    .endif
.endif
    .if ::FIRST_LAYER = 0
.if .not (.defined(TERMINAL_INPUT) .or .defined(NIGHT_ENTRY))
.ifdef SINK_RING64
        lda f:$0e8000
.else
        lda seq_prompt_len
.endif
        sta a:SEQ_PREFIX_LEN
.endif
    .endif
    lda #$ffff
    sta a:SEQ_CRC
    stz a:$0004
.ifndef NIGHT_ENTRY
    lda #INPUT_TOKEN
    sta a:SEQ_TOKEN
.endif
.ifdef PREFIX_LENGTH
.ifndef COLD_RELAY_PREFIX
    jsr restore_scene_prefix
.endif
.endif
.endif
    sep #$20
    .a8
.ifdef FASTPATH
    lda #1
    sta MEMSEL
    .byte $5c
    .word body
    .byte $80
.endif
body:
    phk
    plb
.ifdef TIMED
    stz NMITIMEN
    stz a:$2133
    stz a:$0020
    stz a:$0021
    lda #$80
    sta a:$2100
    ppu_quiet
.ifdef DISPLAY
    lda #1
    sta a:$2105
    stz a:$212c
    stz a:$212d
    stz a:$2130
    stz a:$2131
    stz a:$2121
    lda #$c2
    sta a:$2122
    lda #$38
    sta a:$2122
    lda #$0f
    sta a:$2100
    lda #$80
.endif
    sta a:$4201
    lda a:$4210
    lda #$80
    sta NMITIMEN
    ; Start away from the reset scanline. This delay precedes every mark.
.ifndef START_DELAY
START_DELAY = 620
.endif
.ifdef CALLER_STATE
    rep #$20
    .a16
    lda #$0200
    tcd
    sep #$20
    .a8
    lda #$81
    pha
    plb
.endif
    ldx #START_DELAY
phase:
    dex
    bne phase
    ldx #0
    jsr mark
.endif
.ifdef FROM_TOKEN
    rep #$20
    .a16
    stz a:RS_SAT
    sep #$20
    .a8
    .ifdef FIRST_LAYER
        .if ::FIRST_LAYER > 0
            rep #$20
            .a16
            ldx #0
@carry:
            lda a:FF_END,x
            sta a:EMB_OUT,x
            inx
            inx
            cpx #128
            bne @carry
            sep #$20
            .a8
        .else
            .ifdef SEQUENCE
                rep #$20
                .a16
.if (.defined(NIGHT_ENTRY) = 0) .or .defined(COLD_RELAY_PREFIX)
                lda a:SEQ_POS
                cmp a:SEQ_PREFIX_LEN
                bcs @generated
                asl a
                tax
.ifdef ACTION_INPUT
                lda f:$7e3900,x
.elseif .defined(SCENE_LIVE)
                lda f:$7e3540,x
.elseif .defined(TERMINAL_INPUT)
.ifdef WIDE_DRAFT
                lda f:DRAFT_IDS,x
.else
                lda a:$1f76,x
.endif
.else
.ifdef SINK_RING64
                lda f:$0e8002,x
    ; A sentinel consumes the previous native prediction between turns.
                cmp #$ffff
                beq @generated
.else
                lda seq_prompt_ids,x
.endif
.endif
                sta a:SEQ_TOKEN
@generated:
.ifdef SAVED_REPLAY
                jsr saved_input
.endif
.endif
.ifdef DRY_HISTORY
                lda a:SEQ_POS
                asl a
                tax
                lda a:SEQ_TOKEN
                sta f:$7e3c00,x
.endif
                sep #$20
                .a8
                ldy a:SEQ_TOKEN
            .else
                ldy #INPUT_TOKEN
            .endif
            jsr load_embedding
        .endif
    .else
        ldy #INPUT_TOKEN
        jsr load_embedding
    .endif
    rep #$20
    .a16
    lda #EMB_OUT
    sta a:N_SOURCE
    stz a:N_GAIN_OFFSET
    sep #$20
    .a8
    jsr rms64
    projection WQ_ADDR, N_INPUT, 64, $0400, WQ_BANK, 64
.elseif .defined(CALLER_STATE)
    jsr call_wq
.elseif .defined(BANKED)
    projection WQ_ADDR, xq, 64, $0400, WQ_BANK, 64
.else
    projection wq, xq, 64, $0400, 0, 64
.endif
.ifdef TIMED
    ldx #7
    jsr mark
.endif
.ifndef BOS_LAYER
.ifdef CALLER_STATE
    record_caller 0
    ldx #21
    jsr mark
    jsr call_w2
.elseif .defined(BANKED)
    projection W2_ADDR, x2, 172, $04c0, W2_BANK, 64
.else
    projection w2, x2, 172, $04c0, 0, 64
.endif
.ifdef TIMED
    ldx #14
    jsr mark
.ifdef CALLER_STATE
    record_caller 3
    ; Resume ordinary scaling and embedding checks after the timed call.
    phk
    plb
    rep #$20
    .a16
.ifdef WRAM_DP
    lda #0
.else
    lda #$2100
.endif
    tcd
    sep #$20
    .a8
.endif
.endif
.endif
.ifdef FROM_TOKEN
    projection WK_ADDR, N_INPUT, 64, $0c00, WK_BANK, 32
    projection WV_ADDR, N_INPUT, 64, $0c60, WV_BANK, 32
.endif
.ifdef SCALED
    rep #$20
    .a16
    stz a:RS_SAT
    sep #$20
    .a8
    scale_rows $0400, $0900, SQ_ADDR, SQ_BANK, Q_M, Q_E, 9, 64, 1
    .ifndef BOS_LAYER
    scale_rows $04c0, $0980, S2_ADDR, S2_BANK, F_M, F_E, 11, 64, 0
    .endif
.ifdef FROM_TOKEN
    rep #$20
    .a16
    lda a:RS_SAT
    pha
    stz a:RS_SAT
    sep #$20
    .a8
    scale_rows $0c00, $0d00, SK_ADDR, SK_BANK, Q_M, Q_E, 9, 32, 1
    scale_rows $0c60, $0d40, SV_ADDR, SV_BANK, Q_M, Q_E, 11, 32, 1
    rep #$20
    .a16
    lda a:RS_SAT
    sta a:$0d80
    pla
    sta a:RS_SAT
    sep #$20
    .a8
.ifdef SEQUENCE
    ldy a:SEQ_POS
.else
    ldy #TOKEN_POSITION
.endif
.ifdef TERMINAL_SETTINGS
    ; Service a pending B between foreground stages, even when the
    ; row loops finish just before the controller latch.
    check_edit
.endif
    jsr rotate_qk
.ifdef TERMINAL_SETTINGS
    check_edit
.endif
    jsr pack_attention
.if ::TOKEN_POSITION = 0
    rep #$20
    .a16
    lda a:RS_SAT
    pha
    sep #$20
    .a8
.ifdef SEQUENCE
    jsr sequence_mix
.else
    jsr mix_first_position
.endif
    projection WO_ADDR, BOS_PACK, 64, BOS_RAW, WO_BANK, 64
    rep #$20
    .a16
    stz a:RS_SAT
    sep #$20
    .a8
    scale_rows BOS_RAW, BOS_WO, SO_ADDR, SO_BANK, PACK_M, PACK_E, 11, 64, 1
    rep #$20
    .a16
    lda a:RS_SAT
    sta a:BOS_CLAMPS+2
    pla
    sta a:RS_SAT
    sep #$20
    .a8
    add_residual EMB_OUT, BOS_WO, BOS_RES, BOS_CLAMPS+4
    jsr finish_bos_layer
.ifdef FIRST_LAYER
    .include "first_position.inc"
.endif
.ifdef TIMED
    ldx #14
    jsr mark
.endif
.endif
.endif
    .ifndef FROM_TOKEN
    ldy #INPUT_TOKEN
    jsr load_embedding
    .endif
.endif
.ifdef TIMED
    stz NMITIMEN
.endif
    lda #1
    sta a:$0010
done:
.ifdef TERMINAL_OUTPUT
    jml f:$0e8006
.endif
    check_edit
    bra done
.endproc

.ifdef TERMINAL_INPUT
edit_again = reset::edit_entry
.ifdef ACTION_INPUT
action_next_entry = reset::action_next
.endif
.endif
.ifdef NIGHT_ENTRY
start_night = reset::night_entry
; Supply the immutable prompt that matches the validated bank-14 KV prefix.
; A = address in bank zero, X = token count, Y = requested output count.
describe_night:
    .a16
    .i16
    lda #seq_prompt_ids
    ldx #PREFIX_LENGTH
    ldy #(SEQ_COUNT-PREFIX_LENGTH+1)
    rtl
resume_night:
.ifdef WRAM_DP
    lda #0
.else
    lda #$2100
.endif
    tcd
    sep #$20
    .a8
.ifdef FASTPATH
    jml f:$808000
.else
    jml f:$008000
.endif
abort_night:
    ; Return through the same mirror the reset used to enter bank 15.
.ifdef FASTPATH
    jml f:$8f8006
.else
    jml f:$0f8006
.endif
.endif
layer_body = reset::body
.ifdef SCORE_PHRASES
.include "phrase_choice.inc"
.endif
.ifdef FIRST_LAYER
    .if FIRST_LAYER = 4
.ifdef TOOL_ONLY
agent_weights: .res 5 * 64, 0
agent_scales: .res 5 * 2, 0
.endif
tool_rows: .res 10, 0
    .endif
.endif

.ifdef SEQUENCE
    .if FIRST_LAYER = 0
seq_prompt_len: .word 1
seq_prompt_ids: .res 16 * 2
    .endif
.endif
.byte "TOKENS4SNES-PROJECTIONS", 0
.ifdef BANKED
    .assert WQ_ADDR >= $8000 && WQ_ADDR + 64*64 <= $10000, error, "Wq bank crossing"
    .assert W2_ADDR >= $8000 && W2_ADDR + 64*172 <= $10000, error, "W2 bank crossing"
.else
wq: .res 64*64, 0
.ifdef WORDMAC
    .res 64*64, 0
.endif
.endif
.ifndef FROM_TOKEN
xq: .res 64, 0
.endif
.ifndef BANKED
w2: .res 64*172, 0
.ifdef WORDMAC
    .res 64*172, 0
.endif
.endif
.ifndef BOS_LAYER
x2: .res 172, 0
.endif

.segment "HEADER"
.ifdef CLUB_LIVE
.byte "INTERMISSION CLUB    "
.elseif .defined(TURTLE_LIVE)
.byte "SUPER TURTLE         "
.elseif .defined(MUSEUM_LIVE)
.byte "THE FERRY CHEST      "
.elseif .defined(NOTICE_LIVE)
.byte "VILLAGE NOTICE BOARD "
.elseif .defined(COMET_LIVE)
.byte "SUPER COMET DISPATCH "
.elseif .defined(NIGHT_ENTRY)
.byte "SUPER MIDNIGHT SIGNAL"
.elseif .defined(ACTION_INPUT)
.byte "STATION ACTION DESK  "
.elseif .defined(TERMINAL_INPUT)
.byte "TOKENS4SNES TERMINAL "
.else
.byte "PROJECTION BENCH     "
.endif
.ifdef FASTPATH
.byte $30
.else
.byte $20
.endif
.if .defined(NIGHT_ENTRY) .or .defined(MUSEUM_LIVE) .or .defined(TURTLE_LIVE) .or .defined(CLUB_LIVE)
.byte $02
.else
.byte $00
.endif
.ifdef BANKED
.byte $09
.else
.byte $05
.endif
.if .defined(MUSEUM_LIVE) .or .defined(TURTLE_LIVE) .or .defined(CLUB_LIVE)
.byte $01
.elseif .defined(NIGHT_ENTRY)
.byte $05
.else
.byte $00
.endif
.byte $01,$00
.ifdef CLUB_LONG
.byte 2
.elseif .defined(CLUB_LIVE)
.byte 1
.else
.byte 0
.endif
.word 0,0
.segment "VECTORS"
.word 0,0,rti_stub,rti_stub,rti_stub
.ifdef TIMED
.word count_nmi
.elseif .defined(TERMINAL_INPUT) .or .defined(NIGHT_ENTRY) .or .defined(SCENE_LIVE)
.word terminal_nmi
.elseif .defined(FERRY_CARD)
.word ferry_nmi
.else
.word rti_stub
.endif
.word 0,rti_stub
.word 0,0,rti_stub,0,rti_stub,rti_stub,reset,rti_stub
