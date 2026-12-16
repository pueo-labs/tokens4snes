; Reusable Wait Companion (#97) + Relocatable Direct-Page DMA Kit (#15) harness.
; Builds in two modes from the exact same 5-layer deterministic token generator:
;   - Default (COMPANION_OFF): story_runtime.inc on relocated D=$1200, no companion OAM/BG3 DMA
;   - -D COMPANION_ON: adds wait_companion.inc 4bpp 16x32 metasprite OAM DMA + BG3 status row
;
; Proves on both Snes9x 1.63 and Mesen-S:
;   1) Identical 8-token T2 CRC across COMPANION_OFF and COMPANION_ON
;   2) Measured VBlank NMI scanline peak (W_NMI_PEAK) and frame cost (W_ELAPSED_F)
;   3) All 10 companion poses (IDLE, L1..L5, SAMPLE, COMMIT, POKE via L, CANCEL via B)
;   4) Live B-cancel during Turn 2 via NMI flag (zero stale fragment, Turn 1 intact, zero SRAM write).
; Mode-7 safe: zero writes to $211B-$2120 or $4202/$4203.

.p816
.smart
.include "hw.inc"
.include "ppu_init.inc"

RDNMI        = $4210
HVBJOY       = $4212
JOY1L        = $4218

KIT_DP       = $1200        ; Relocated direct page for story_runtime.inc + wait_companion.inc
RT_FRAGMENT_CAP = 8

WC_OAM_BUF   = $1400        ; 544 B OAM staging buffer
WC_BG3_ROW   = $1640        ; 64 B BG3 status row buffer
WC_TRACE_BUF = $1700        ; 256 B trace ring (64 x 4 B)
WC_BG3_VRAM  = $4360        ; Row 27 of BG3 tilemap at $4000
WC_BASE_X    = 216
WC_BASE_Y    = 144

; WRAM status block ($0200..$027F, verified by kit-companion-check)
W_CANARY     = $01b0        ; u16 = $AC35
W_READY      = $0200        ; u8  = 1 when booted
W_COMP_ON    = $0201        ; u8  = 0 (OFF) or 1 (ON)
W_TURN1_DONE = $0202        ; u8  = 1 after 8-token Turn 1 finishes
W_TURN2_CANC = $0203        ; u8  = 1 after Turn 2 B-cancel verified
W_IN_TURN2   = $0204        ; u8  = 1 while Turn 2 is executing (enables NMI B-cancel)
W_TOK_COUNT  = $0205        ; u8  = committed token count (8)
W_STALE_FRAG = $0206        ; u8  = bytes read from rt_get_fragment after cancel (MUST be 0!)
W_NMI_PEAK   = $0207        ; u8  = worst-case scanlines inside VBlank NMI
W_NMI_CNT    = $0208        ; u16 = hardware VBlank NMI count
W_START_F    = $020a        ; u16 = NMI frame at Turn 1 start
W_ELAPSED_F  = $020c        ; u16 = frames spent across Turn 1 (8 tokens x 5 layers)
W_TOK_CRC    = $020e        ; u16 = CRC-16 of Turn 1 8 committed tokens
W_V_START    = $0210        ; u8  = NMI entry OPVCT low byte
W_STATE      = $0212        ; u16 = deterministic 5-layer integer generator state
W_FRAG_BUF   = $0220        ; 8 B active fragment buffer
W_TOKS_OUT   = $0230        ; 16 B = 8 x u16 committed tokens
W_FRAG_DMA_OK = $0240       ; u8  = count of VBlank fragment DMAs committed
W_BG3_FRAG   = $0260        ; 16 B = 8 tile words for fragment VRAM DMA

CANARY_VAL   = $ac35

.segment "CODE"

.include "story_runtime.inc"
.ifdef COMPANION_ON
.include "wait_companion.inc"
.endif

.proc rti_stub
    rti
.endproc

; Self-contained VBlank NMI handler (< 200 B, zero JSRs for sfc::preflight NMI scan!).
.proc nmi_handler
    php
    rep #$30
    .a16
    .i16
    pha
    phx
    phy
    phb
    phd
    lda #KIT_DP
    tcd
    sep #$20
    .a8
    lda #$00
    pha
    plb

    ; Latch scanline counter at NMI entry
    lda a:SLHV
    lda a:OPVCT
    sta a:W_V_START
    lda a:OPVCT

    lda a:RDNMI
    rep #$20
    .a16
    inc a:W_NMI_CNT
    sep #$20
    .a8

.ifdef COMPANION_ON
    wc_vblank_dma
.endif

    ; Measure VBlank scanlines elapsed inside NMI
    lda a:SLHV
    lda a:OPVCT
    sec
    sbc a:W_V_START
    bcc @skip_pk
    cmp a:W_NMI_PEAK
    bcc @skip_pk
    sta a:W_NMI_PEAK
@skip_pk:
    lda a:OPVCT

    rep #$30
    .a16
    .i16
    pld
    plb
    ply
    plx
    pla
    plp
    rti
.endproc

; Wait one hardware VBlank NMI and return current JOY1L in A (16-bit).
.proc wait_frame
    .a8
    .i16
    rep #$20
    .a16
    lda a:W_NMI_CNT
@w:
    cmp a:W_NMI_CNT
    beq @w
    sep #$20
    .a8
@jb:
    lda a:HVBJOY
    and #$01
    bne @jb
    lda a:W_IN_TURN2
    beq @no_c
    lda a:JOY1L+1
    bit #$80
    beq @no_c
    rep #$20
    .a16
    lda #1
    sta z:RT_CANCEL_REQ
    sep #$20
    .a8
@no_c:
    rep #$20
    .a16
    lda a:JOY1L
    sep #$20
    .a8
    rts
.endproc

; Run bounded deterministic compute work for one layer (l = 1..5), updating W_STATE.
; Entry: A8 = layer (1..5), I16. Preserves D=$1200.
.proc run_layer_step
    .a8
    .i16
    pha
.ifdef COMPANION_ON
    jsr wc_react_step       ; real model-step hook: THINKING L1/5 .. L5/5!
.endif
    ; Wait 1 VBlank per layer so companion OAM + BG3 status line visibly animate and
    ; player L-poke / B-cancel can interrupt between real layers!
    jsr wait_frame
.ifdef COMPANION_ON
    ; Check L shoulder button ($0020) -> poke companion without disturbing W_STATE!
    lda a:JOY1L
    bit #$20
    beq @no_poke
    lda z:WC_POKE_CNT
    bne @no_poke
    jsr wc_poke
@no_poke:
.endif
    ; Deterministic Mode-7-safe 16-bit integer mixing (64 iterations per layer)
    pla
    rep #$20
    .a16
    and #$00ff
    tay
    ldx #64
@mix:
    lda a:W_STATE
    asl a
    asl a
    eor a:W_STATE
    clc
    adc #$0137
    eor z:RT_GENERATED
    sta a:W_STATE
    dex
    bne @mix
    tya
    clc
    adc a:W_STATE
    sta a:W_STATE
    sep #$20
    .a8
    rts
.endproc

; Story runtime backend hook called by rt_step (entry/exit A16/I16, D=$1200).
.proc rt_advance
    .a16
    .i16
    sep #$20
    .a8
    ; Execute layers 1..5 in order, checking RT_CANCEL_REQ between every layer!
    ldy #1
@l_lp:
    cpy #6
    bcs @sample
    rep #$20
    .a16
    lda z:RT_CANCEL_REQ
    beq @do_l
    ; Cancelled mid-layers: abort immediately!
    lda #0
    clc
    rts
@do_l:
    sep #$20
    .a8
    tya
    phy
    jsr run_layer_step
    ply
    iny
    bra @l_lp

@sample:
    rep #$20
    .a16
    lda z:RT_CANCEL_REQ
    beq @do_s
    lda #0
    clc
    rts
@do_s:
    sep #$20
    .a8
.ifdef COMPANION_ON
    lda #WC_POSE_SAMPLE
    jsr wc_react_step       ; SAMPLING pose!
.endif
    jsr wait_frame

    ; Emit 2-byte token ID (W_STATE & $01FF) into W_FRAG_BUF
    rep #$20
    .a16
    lda a:W_STATE
    and #$01ff
    sta a:W_FRAG_BUF
    lda #2                  ; 2 bytes in fragment buffer
    clc                     ; not final until RT_ACTIVE_LIMIT reached
    rts
.endproc

; DMA committed fragment tile words to BG3 VRAM cleanly during VBlank (DMA-safe #15!).
.proc dma_fragment_safe
    .a8
    .i16
@act:
    lda a:HVBJOY
    bmi @act
@blk:
    lda a:HVBJOY
    bpl @blk
    lda #$80
    sta a:VMAIN
    ldx #$4100
    stx a:VMADD
    lda #$01
    sta a:$4300
    lda #$18
    sta a:$4301
    ldx #W_BG3_FRAG
    stx a:$4302
    stz a:$4304
    ldx #16
    stx a:$4305
    lda #$01
    sta a:$420b
    inc a:W_FRAG_DMA_OK
    rts
.endproc

; CRC-16 CCITT over W_TOKS_OUT (16 B). Result in W_TOK_CRC.
.proc crc_tokens
    .a8
    .i16
    rep #$20
    .a16
    lda #$ffff
    sta a:W_TOK_CRC
    sep #$20
    .a8
    ldx #0
@b:
    cpx #16
    beq @dn
    lda a:W_TOKS_OUT,x
    eor a:W_TOK_CRC+1
    sta a:W_TOK_CRC+1
    phx
    ldx #8
@bit:
    rep #$20
    .a16
    lda a:W_TOK_CRC
    asl a
    bcc @nx
    eor #$1021
@nx:
    sta a:W_TOK_CRC
    sep #$20
    .a8
    dex
    bne @bit
    plx
    inx
    bra @b
@dn:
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
    lda #KIT_DP             ; Relocated direct page $1200!
    tcd
    sep #$20
    .a8
    lda #$00
    pha
    plb
    lda #$80
    sta a:INIDISP
    ppu_quiet
    stz a:NMITIMEN
    stz a:HDMAEN

    rep #$20
    .a16
    lda #CANARY_VAL
    sta a:W_CANARY
    ldx #0
@clr:
    stz a:$0200,x
    inx
    inx
    cpx #$0080
    bne @clr
    lda #$1993
    sta a:W_STATE

    ; Init PPU Mode 1 + BG3 + OBJ (8x8/16x16 sprites via OBJSEL=$02)
    sep #$20
    .a8
    lda #$09
    sta a:BGMODE
    lda #$14                ; OBJ ($10) + BG3 ($04)
    sta a:TM
    lda #$00                ; 8x8 and 16x16 sprites, OBJ base $0000 (non-overlapping with BG3 $4000)
    sta a:OBJSEL
    lda #$40
    sta a:BG3SC
    lda #$03
    sta a:BG34NBA
    stz a:BG3HOFS
    stz a:BG3HOFS
    stz a:BG3VOFS
    stz a:BG3VOFS

    ; Period palette: deep slate field ($24C4), cream ink ($6F7B), brass highlight ($1EFE)
    stz a:CGADD
    ldx #0
@pal:
    lda f:comp_pal,x
    sta a:CGDATA
    inx
    cpx #16
    bne @pal

.ifdef COMPANION_ON
    lda #1
    sta a:W_COMP_ON
    jsr wc_init
.else
    stz a:W_COMP_ON
.endif

    ; Init story_runtime.inc on relocated direct page D=$1200
    rep #$20
    .a16
    lda #1
    jsr rt_init
    sep #$20
    .a8

    lda #1
    sta a:W_READY
    lda #$0f
    sta a:INIDISP
    lda #$81                ; VBlank NMI + auto-joypad
    sta a:NMITIMEN

    jsr wait_frame

    ; --- TURN 1: Generate 8 tokens through story_runtime.inc + wait_companion.inc ---
    rep #$20
    .a16
    lda a:W_NMI_CNT
    sta a:W_START_F
    lda #4
    sta z:RT_PROMPT_LEN
    lda #8
    sta z:RT_OUTPUT_LIMIT
    lda #W_FRAG_BUF
    sta z:RT_PROMPT_ADDR
    stz z:RT_PROMPT_BANK
    jsr rt_begin_job

@t1_lp:
    jsr rt_step
    cmp #RT_ERROR
    beq @t1_end
    lda z:RT_EPOCH
    jsr rt_get_fragment
    beq @t1_chk
    ; Commit token from W_FRAG_BUF into W_TOKS_OUT[W_TOK_COUNT]
    lda a:W_TOK_COUNT
    and #$0007
    asl a
    tax
    lda a:W_FRAG_BUF
    sta a:W_TOKS_OUT,x
    ora #$2000
    sta a:W_BG3_FRAG,x
    sep #$20
    .a8
    inc a:W_TOK_COUNT
.ifdef COMPANION_ON
    lda #WC_POSE_COMMIT
    jsr wc_react_step       ; COMMIT pose!
.endif
    jsr dma_fragment_safe
    rep #$20
    .a16
@t1_chk:
    lda z:RT_STATE
    cmp #RT_DONE
    bne @t1_lp

@t1_end:
    lda a:W_NMI_CNT
    sec
    sbc a:W_START_F
    sta a:W_ELAPSED_F
    sep #$20
    .a8
    jsr crc_tokens
    lda #1
    sta a:W_TURN1_DONE

    ; --- TURN 2: Start another 8-token turn and expect live B-cancel via NMI! ---
    lda #1
    sta a:W_IN_TURN2
    rep #$20
    .a16
    lda #4
    sta z:RT_PROMPT_LEN
    lda #8
    sta z:RT_OUTPUT_LIMIT
    lda #W_FRAG_BUF
    sta z:RT_PROMPT_ADDR
    stz z:RT_PROMPT_BANK
    jsr rt_begin_job
@t2_lp:
    jsr rt_step
    cmp #RT_CANCELLED
    beq @t2_cancelled
    cmp #RT_DONE
    beq @t2_done
    bra @t2_lp

@t2_cancelled:
    ; Verify rt_get_fragment returns 0 after cancel (zero stale fragment!)
    lda z:RT_EPOCH
    jsr rt_get_fragment
    sep #$20
    .a8
    sta a:W_STALE_FRAG
    stz a:W_IN_TURN2
.ifdef COMPANION_ON
    lda #WC_POSE_CANCEL
    ldy #0
    jsr wc_set_pose         ; CANCELLED pose!
.endif
    jsr wait_frame
    lda #1
    sta a:W_TURN2_CANC
    bra @halt

@t2_done:
    sep #$20
    .a8
    stz a:W_IN_TURN2

@halt:
    jsr wait_frame
    bra @halt
.endproc

marker_str:
    .byte "TOKENS4SNES-WAIT-COMPANION",0

comp_pal:
    .word $24c4, $6f7b, $1462, $6f7b
    .word $24c4, $1efe, $1462, $1efe

.segment "HEADER"
    .byte "WAIT COMPANION KIT   "
    .byte $20, $00, $05, $00, $01, $00, $00
    .word $0000, $0000

.segment "VECTORS"
    .word $0000, $0000
    .word rti_stub, rti_stub, rti_stub, nmi_handler
    .word $0000, rti_stub
    .word $0000, $0000
    .word rti_stub, $0000, rti_stub, rti_stub
    .word reset, rti_stub
