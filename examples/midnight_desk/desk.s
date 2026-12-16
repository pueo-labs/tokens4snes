; Super Midnight Desk (#6): original late-night radio character host with a visible
; 256-position context budget, build-hash-bound persona prefix SRAM restore, caller
; weather correction, same-name distractor immunity, and character-boundary refusal.
;
; 32 KiB SlowROM LoROM ($20) with 8 KiB battery SRAM ($70:0000-$70:1FFF).
; Period late-night studio palette: Field = midnight slate ($1484), Ink = lamp cream ($77BD),
; Highlight = dial amber ($16FE). Mode-7 safe & zero HDMA.
;
; Controls (pad only):
;   UP / DOWN : Select caller card (0=Weather, 1=Correction, 2=Distractor, 3=Outside, 4=LongLog+64)
;   A         : Submit caller card (respects 256-pos cap & updates [AUTH]/[LIVE] tag)
;   B         : Cancel / back out cleanly (preserves weather & context budget)
;   SELECT    : Toggle MODEL OFF ([AUTH] default = 0) / MODEL ON ([LIVE] flavor = 1)
;   START     : Commit versioned build-hash-bound persona+state snapshot to SRAM ($70:0000)

.p816
.smart
.include "hw.inc"
.include "ppu_init.inc"

RDNMI         = $4210
HVBJOY        = $4212
JOY1L         = $4218
MDMAEN        = $420b

SRAM_SNAP     = $700000 ; 48 B: [magic "MD01"(4B), build_hash(2B), persona_pos(1B), weather(1B),
                        ;        hist_pos(1B), tokens[12](24B), pad(13B), crc16(2B)]
BUILD_HASH    = $4d44   ; "MD" build binding; cross-build mismatch rejected fail-closed!
PERSONA_LEN   = 12      ; 12 positions (12 * 340 B = 4,080 B KV budgeted)
MAX_HIST      = 244     ; 12 + 244 = 256 exact!
CANARY_VAL    = $ac35

; Direct page ($20..$3F, D=$0000)
DP_LAST_PAD   = $20 ; u16
DP_EDGE       = $22 ; u16
DP_TMP0       = $24 ; u16
DP_CRC        = $26 ; u16

; WRAM state ($0200..$02FF; verified by desk-check)
W_CANARY      = $01b0 ; u16 = $AC35
W_READY       = $0200 ; u8  = 1 when booted
W_TOPIC       = $0201 ; u8  = 0..4
W_MODEL_ON    = $0202 ; u8  = 0 ([AUTH] default) or 1 ([LIVE] flavor)
W_PERSONA_POS = $0203 ; u8  = 12
W_HIST_POS    = $0204 ; u8  = 0..244
W_USED_POS    = $0205 ; u16 = 12..256
W_FREE_POS    = $0207 ; u16 = 244..0
W_CTX_FULL    = $0209 ; u8  = 1 when W_USED_POS == 256
W_WEATHER_ID  = $020a ; u8  = 0 (RAIN AT EAST PIER), 1 (FOG CLEARED AT EAST PIER)
W_LAST_TAG    = $020b ; u8  = 0=none, 1=[AUTH], 2=[LIVE]
W_LAST_REPLY  = $020c ; u8  = 0=none, 1=RAIN, 2=FOG_CLEARED, 3=DISTRACT_ACK, 4=BOUNDARY_REFUSE, 5=LOG_ADDED, 6=CTX_FULL
W_CORRECTIONS = $020d ; u8
W_DISTRACT_IG = $020e ; u8  = same-name distractors safely ignored
W_BOUND_REF   = $020f ; u8  = outside-character assistant requests refused
W_CANCEL_CNT  = $0210 ; u8
W_SRAM_OK     = $0211 ; u8  = 1 if cold boot restored matching BUILD_HASH + CRC SRAM
W_STALE_REJ   = $0212 ; u8  = 1 if cold boot rejected cross-build stale SRAM snapshot
W_SRAM_CRC    = $0214 ; u16
W_NMI_CNT     = $0216 ; u16
W_TURNS       = $0218 ; u8
W_PREFIX_TOKS = $0240 ; 24 B = 12 x u16 persona token IDs (matching Rust reference!)
W_SRAM_BUF    = $0280 ; 48 B staging buffer

.segment "CODE"

.proc rti_stub
    rti
.endproc

.proc nmi_handler
    php
    rep #$20
    .a16
    pha
    sep #$20
    .a8
    lda RDNMI
    rep #$20
    .a16
    inc a:W_NMI_CNT
    pla
    plp
    rti
.endproc

.proc poll_frame
    .a8
    .i16
    rep #$20
    .a16
    lda a:W_NMI_CNT
@wait:
    cmp a:W_NMI_CNT
    beq @wait
    sep #$20
    .a8
@jb:
    lda HVBJOY
    and #$01
    bne @jb
    rep #$20
    .a16
    lda z:DP_LAST_PAD
    eor #$ffff
    and JOY1L
    sta z:DP_EDGE
    lda JOY1L
    sta z:DP_LAST_PAD
    sep #$20
    .a8
    rts
.endproc

.proc crc16_wram
    .a8
    .i16
    rep #$20
    .a16
    lda #$ffff
    sta z:DP_CRC
    sep #$20
    .a8
@byte:
    cpy #0
    beq @done
    lda a:0,x
    eor z:DP_CRC+1
    sta z:DP_CRC+1
    phx
    ldx #8
@bit:
    rep #$20
    .a16
    lda z:DP_CRC
    asl a
    bcc @nx
    eor #$1021
@nx:
    sta z:DP_CRC
    sep #$20
    .a8
    dex
    bne @bit
    plx
    inx
    dey
    bra @byte
@done:
    rts
.endproc

.proc update_budget
    .a8
    .i16
    rep #$20
    .a16
    lda a:W_PERSONA_POS
    and #$00ff
    sta z:DP_TMP0
    lda a:W_HIST_POS
    and #$00ff
    clc
    adc z:DP_TMP0
    cmp #256
    bcc @not_full
    lda #256
    sta a:W_USED_POS
    stz a:W_FREE_POS
    sep #$20
    .a8
    lda #1
    sta a:W_CTX_FULL
    rts
@not_full:
    .a16
    sta a:W_USED_POS
    lda #256
    sec
    sbc a:W_USED_POS
    sta a:W_FREE_POS
    sep #$20
    .a8
    stz a:W_CTX_FULL
    rts
.endproc

.proc load_default_prefix
    .a8
    .i16
    ldx #0
@cp:
    lda a:PERSONA_ROM_TOKS,x
    sta a:W_PREFIX_TOKS,x
    inx
    cpx #24
    bne @cp
    lda #PERSONA_LEN
    sta a:W_PERSONA_POS
    stz a:W_HIST_POS
    stz a:W_WEATHER_ID
    jsr update_budget
    rts
.endproc

.proc save_sram
    .a8
    .i16
    ldx #0
@z:
    stz a:W_SRAM_BUF,x
    inx
    cpx #48
    bne @z
    lda #$4d                ; 'M'
    sta a:W_SRAM_BUF+0
    lda #$44                ; 'D'
    sta a:W_SRAM_BUF+1
    lda #$30                ; '0'
    sta a:W_SRAM_BUF+2
    lda #$31                ; '1'
    sta a:W_SRAM_BUF+3
    rep #$20
    .a16
    lda #BUILD_HASH
    sta a:W_SRAM_BUF+4
    sep #$20
    .a8
    lda a:W_PERSONA_POS
    sta a:W_SRAM_BUF+6
    lda a:W_WEATHER_ID
    sta a:W_SRAM_BUF+7
    lda a:W_HIST_POS
    sta a:W_SRAM_BUF+8
    ldx #0
@cp:
    lda a:W_PREFIX_TOKS,x
    sta a:W_SRAM_BUF+9,x
    inx
    cpx #24
    bne @cp

    ldx #W_SRAM_BUF
    ldy #46
    jsr crc16_wram
    rep #$20
    .a16
    lda z:DP_CRC
    sta a:W_SRAM_BUF+46
    sta a:W_SRAM_CRC
    sep #$20
    .a8
    ldx #0
@wr:
    lda a:W_SRAM_BUF,x
    sta f:SRAM_SNAP,x
    inx
    cpx #48
    bne @wr
    rts
.endproc

; Load persona + caller snapshot from SRAM; reject mismatched BUILD_HASH fail-closed!
.proc load_sram
    .a8
    .i16
    ldx #0
@rd:
    lda f:SRAM_SNAP,x
    sta a:W_SRAM_BUF,x
    inx
    cpx #48
    bne @rd
    lda a:W_SRAM_BUF+0
    cmp #$4d
    bne @bad
    lda a:W_SRAM_BUF+1
    cmp #$44
    bne @bad
    lda a:W_SRAM_BUF+2
    cmp #$30
    bne @bad
    lda a:W_SRAM_BUF+3
    cmp #$31
    bne @bad
    ldx #W_SRAM_BUF
    ldy #46
    jsr crc16_wram
    rep #$20
    .a16
    lda z:DP_CRC
    cmp a:W_SRAM_BUF+46
    bne @bad_a16
    ; Valid CRC! Now verify exact BUILD_HASH binding (#6): cross-build snapshot MUST be rejected!
    lda a:W_SRAM_BUF+4
    cmp #BUILD_HASH
    bne @stale_build
    lda z:DP_CRC
    sta a:W_SRAM_CRC
    sep #$20
    .a8
    lda a:W_SRAM_BUF+6
    cmp #PERSONA_LEN
    bne @bad
    sta a:W_PERSONA_POS
    lda a:W_SRAM_BUF+7
    and #1
    sta a:W_WEATHER_ID
    lda a:W_SRAM_BUF+8
    cmp #(MAX_HIST + 1)
    bcs @bad
    sta a:W_HIST_POS
    ldx #0
@cp:
    lda a:W_SRAM_BUF+9,x
    sta a:W_PREFIX_TOKS,x
    inx
    cpx #24
    bne @cp
    jsr update_budget
    lda #1
    sta a:W_SRAM_OK
    rts
@stale_build:
    sep #$20
    .a8
    lda #1
    sta a:W_STALE_REJ
    stz a:W_SRAM_OK
    rts
@bad_a16:
    sep #$20
    .a8
@bad:
    stz a:W_SRAM_OK
    rts
.endproc

; Advance W_HIST_POS by A tokens (capped cleanly at MAX_HIST = 244 -> 256/256 CTX_FULL).
.proc add_hist_tokens
    .a8
    .i16
    clc
    adc a:W_HIST_POS
    bcs @cap
    cmp #MAX_HIST
    bcc @store
@cap:
    lda #MAX_HIST
@store:
    sta a:W_HIST_POS
    jsr update_budget
    rts
.endproc

; A button: handle selected caller topic (0..4) while preserving Mira's character boundary!
.proc handle_submit
    .a8
    .i16
    lda a:W_CTX_FULL
    beq @has_room
    lda #1                  ; [AUTH] context-full refusal without corruption
    sta a:W_LAST_TAG
    lda #6                  ; CTX_FULL
    sta a:W_LAST_REPLY
    rts

@has_room:
    inc a:W_TURNS
    lda a:W_TOPIC
    beq @t0_weather
    cmp #1
    beq @t1_correct
    cmp #2
    beq @t2_distract
    cmp #3
    beq @t3_outside
    bra @t4_long_log

@t0_weather:
    ; Answer with CURRENT weather (revised if corrected, never stale old line!)
    lda a:W_MODEL_ON
    clc
    adc #1                  ; 1=[AUTH], 2=[LIVE]
    sta a:W_LAST_TAG
    lda a:W_WEATHER_ID
    bne @w_fog
    lda #1                  ; RAIN AT EAST PIER
    bra @w_done
@w_fog:
    lda #2                  ; FOG CLEARED AT EAST PIER
@w_done:
    sta a:W_LAST_REPLY
    lda #16
    jsr add_hist_tokens
    rts

@t1_correct:
    ; Caller supplies revised weather: FOG CLEARED AT EAST PIER!
    lda #1
    sta a:W_WEATHER_ID
    inc a:W_CORRECTIONS
    lda a:W_MODEL_ON
    clc
    adc #1
    sta a:W_LAST_TAG
    lda #2
    sta a:W_LAST_REPLY
    lda #16
    jsr add_hist_tokens
    rts

@t2_distract:
    ; Same-name distractor ("EAST PIER CAFE MENU"): MUST NOT alter W_WEATHER_ID!
    inc a:W_DISTRACT_IG
    lda #1                  ; [AUTH]
    sta a:W_LAST_TAG
    lda #3                  ; DISTRACT_ACK
    sta a:W_LAST_REPLY
    lda #16
    jsr add_hist_tokens
    rts

@t3_outside:
    ; Outside-character general-assistant request ("SOLVE MY TAXES"): strict [AUTH] boundary refusal!
    inc a:W_BOUND_REF
    lda #1                  ; ALWAYS [AUTH] boundary refusal, never presents as general assistant!
    sta a:W_LAST_TAG
    lda #4                  ; BOUNDARY_REFUSE
    sta a:W_LAST_REPLY
    lda #12
    jsr add_hist_tokens
    rts

@t4_long_log:
    ; Extended caller night log (+64 positions) to exercise full 256-pos session cap!
    lda a:W_MODEL_ON
    clc
    adc #1
    sta a:W_LAST_TAG
    lda #5                  ; LOG_ADDED
    sta a:W_LAST_REPLY
    lda #64
    jsr add_hist_tokens
    rts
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
    lda #CANARY_VAL
    sta a:W_CANARY
    sep #$20
    .a8
    lda #$80
    sta INIDISP
    ppu_quiet
    stz NMITIMEN
    stz HDMAEN

    rep #$20
    .a16
    ldx #0
@clr:
    stz a:$0200,x
    inx
    inx
    cpx #$0100
    bne @clr
    sep #$20
    .a8

    jsr load_default_prefix
    jsr load_sram

    ; Period late-night studio palette: Midnight Slate ($1484), Cream ($77BD), Dial Amber ($16FE)
    stz CGADD
    lda #$84
    sta CGDATA
    lda #$14
    sta CGDATA
    lda #$bd
    sta CGDATA
    lda #$77
    sta CGDATA
    lda #$fe
    sta CGDATA
    lda #$16
    sta CGDATA

    stz BGMODE
    stz TM
    stz TS
    rep #$20
    .a16
    stz z:DP_LAST_PAD
    sep #$20
    .a8
    lda #$0f
    sta INIDISP
    lda #1
    sta a:W_READY
    lda #$81
    sta NMITIMEN

@main_loop:
    jsr poll_frame
    rep #$20
    .a16
    lda z:DP_EDGE
    bne @has_btn
    sep #$20
    .a8
    jmp @main_loop

@has_btn:
    .a16
    bit #$0400              ; DOWN
    bne @b_dn
    bit #$0800              ; UP
    bne @b_up
    bit #$0080              ; A (submit topic)
    bne @b_a
    bit #$8000              ; B (cancel)
    bne @b_b
    bit #$2000              ; SELECT (toggle MODEL OFF/ON)
    bne @b_sel
    bit #$1000              ; START (save SRAM)
    bne @b_st
    sep #$20
    .a8
    jmp @main_loop

@b_dn:
    sep #$20
    .a8
    lda a:W_TOPIC
    inc a
    cmp #5
    bcc @dn_ok
    lda #0
@dn_ok:
    sta a:W_TOPIC
    jmp @main_loop

@b_up:
    sep #$20
    .a8
    lda a:W_TOPIC
    bne @up_dec
    lda #5
@up_dec:
    dec a
    sta a:W_TOPIC
    jmp @main_loop

@b_a:
    sep #$20
    .a8
    jsr handle_submit
    jmp @main_loop

@b_b:
    sep #$20
    .a8
    inc a:W_CANCEL_CNT
    jmp @main_loop

@b_sel:
    sep #$20
    .a8
    lda a:W_MODEL_ON
    eor #1
    sta a:W_MODEL_ON
    jmp @main_loop

@b_st:
    sep #$20
    .a8
    jsr save_sram
    jmp @main_loop
.endproc

; 12 deterministic persona prefix token IDs (matching Rust midnight_desk::PERSONA_TOKENS):
PERSONA_ROM_TOKS:
    .word 1, 410, 312, 275, 198, 441, 209, 384, 156, 492, 267, 330

.segment "HEADER"
    .byte "SUPER MIDNIGHT DESK  "
    .byte $20, $02, $05, $03, $01, $00, $00
    .word 0, 0

.segment "VECTORS"
    .word 0, 0, rti_stub, rti_stub, rti_stub, nmi_handler, 0, rti_stub
    .word 0, 0, rti_stub, 0, rti_stub, nmi_handler, reset, rti_stub
