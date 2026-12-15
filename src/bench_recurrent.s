; Native ternary recurrent token and kernel suite (#87 go/no-go).
; Original 65816 assembly on 4 MiB FastROM HiROM (cfg/hirom4m.cfg, map $31).
; Mode-7 safe throughout: zero writes to $211B-$2120 or $210D/$210E.
;
; Build variants (-D):
;   REC_MODE=1 : Complete 2-layer Harbor-2-class recurrent token (154,368 weights), FastROM clean
;   REC_MODE=2 : Same 2-layer token under live Mode 1 display + VBlank NMI + 256 B DMA + joypad + SPC700 port + B cancel
;   REC_MODE=3 : Same 2-layer token with FastROM code + SlowROM weights ($01-$0B) + long WRAM ($7E:2000) row stores
;   REC_MODE=4 : Page-alignment comparison (aligned vs +1 unaligned 128x96 T3 projection)
;   REC_MODE=5 : Held-out full projections (64x96, 128x96, 192x192) on independent traces for H1 residual validation
;   REC_MODE=6 : Held-out complete 3-layer recurrent token (219,264 weights) for H1 whole-token residual validation
;   REC_MODE=7 : Optional static-scale int8 attention head (64 keys x 16 lanes, Mode-7 safe 5A22 multiply)

.p816
.smart
.include "hw.inc"
.include "ppu_init.inc"

.ifndef REC_MODE
REC_MODE = 1
.endif

; Low 8 KiB WRAM mirror map ($0000..$1FFF):
;   $0000..$00FF (  256 B) Direct page, mailboxes, atomic 7-byte H/V+NMI stamps ($0030..$00F3)
;   $0100..$01FF (  256 B) Hardware stack (SP=$01FF, canary $AC35 at $01B0)
;   $0200..$02FF (  256 B) VBlank DMA shadow buffer (256 B uploaded to VRAM in REC_MODE=2)
;   $0300..$03FF (  256 B) Quantized int8 activation input vector (up to 192 B + guard) & token history
;   $0400..$06FF (  768 B) Residual X (192 B), scratch T1 (192 B), scratch T2 (192 B), attn scratch (192 B)
;   $0700..$09FF (  768 B) Persistent recurrent state: 2 layers x (h[96] 192 B + x_prev[96] 192 B)
;   $0A00..$0BFF (  512 B) Projection output / 256-entry signed i16 logits (512 B)
;   $0C00..$0FFF (1,024 B) Unallocated mirror headroom
;   $1000..$1FFF (4,096 B) Page-safe T3 lookup tables (up to 64 groups x 64 B = 4,096 B)
; Long WRAM ($7E:2000..$7E:2FFF): layer-2 recurrent state (REC_MODE=6), long-store target (REC_MODE=3), 64-key KV (REC_MODE=7).

DP_MARK_L     = $00
DP_MARK_H     = $01
LANES         = $02     ; $02..$07: 3 signed 16-bit lanes for Gray build
PART          = $08     ; |x0|+|x1|+|x2|
BIAS          = $0a     ; total vector L1 bias (< $8000 guard)
LIMIT         = $0c     ; loop bound
TMP0          = $0e     ; general 16-bit scratch
DONE          = $10     ; 1 = complete, 2 = cancelled cleanly
FAULT         = $11     ; 0 = ok, 1 = bias overflow, 2 = stack canary
PBR_SEEN      = $12     ; FastROM bank witness ($80)
MODE_ID       = $13     ; REC_MODE witness
NMI_COUNT     = $14     ; 16-bit VBlank counter
LIVE_DMA_CNT  = $16     ; 16-bit live NMI DMA/audio tick count
NEXT_TOKEN    = $18     ; 16-bit argmax winner (0..255)
BEST_LOGIT    = $1a     ; 16-bit winning logit
ROUTE_L0      = $1c     ; selected expert (0..3) layer 0
ROUTE_L1      = $1d     ; selected expert (0..3) layer 1
CANCEL_REQ    = $1e     ; latched B button from live NMI
CANCELLED_AT  = $1f     ; sub-step ID where cancel took effect
ROUTE_L2      = $20     ; selected expert (0..3) layer 2 (REC_MODE=6)
SHIFT_CNT     = $21     ; static right shift count
SUM_LO        = $22     ; 24-bit RMSNorm accumulator
SUM_HI        = $24
NORM_INV      = $26     ; inv_rms LUT u8
AUDIO_ECHO    = $27     ; live SPC700 port readback
TMP1          = $28     ; extra 16-bit scratch
TMP2          = $2a     ; extra 16-bit scratch
TMP3          = $2c     ; extra 16-bit scratch
CUR_LAYER     = $2e     ; layer index (0..2)
STAMP_BASE    = $30     ; up to 28 atomic 7-byte stamps ($0030..$00F3)

STACK_TOP     = $01ff
STACK_CANARY  = $01b0
DMA_BUF       = $0200
VECTOR        = $0300   ; quantized i8 input (192 B max) + guard at $03C0
TOK_HIST      = $03d0   ; [0]=prev2, [1]=prev1, [2]=cur (u8 each)
VEC_X         = $0400   ; 96 x i16 = 192 B ($0400..$04BF)
VEC_T1        = $04c0   ; 96 x i16 = 192 B ($04C0..$057F)
VEC_T2        = $0580   ; 96 x i16 = 192 B ($0580..$063F)
ATTN_SCR      = $0640   ; 192 B scratch ($0640..$06FF)
STATE_H0      = $0700   ; 192 B ($0700..$07BF)
STATE_P0      = $07c0   ; 192 B ($07C0..$087F)
STATE_H1      = $0880   ; 192 B ($0880..$093F)
STATE_P1      = $0940   ; 192 B ($0940..$09FF)
OUT_BUF       = $0a00   ; 512 B ($0A00..$0BFF): 256 logits or 192 FFN hidden
TABLES        = $1000   ; 4,096 B ($1000..$1FFF): up to 64 T3 groups x 64 B

; ROM static tables in lower 32 KiB of FastROM HiROM banks $C1..$C3 (file 0x010000..0x035FFF):
ROM_EMB       = $c10000 ; 256 x 96 i8 (24,576 B)
ROM_LUT_SQ    = $c16000 ; 128 x u16 (256 B): i*i for i=0..127
ROM_LUT_IRMS  = $c16100 ; 256 x u8  (256 B): inv_rms(idx)
ROM_LUT_SIG   = $c16200 ; 256 x u8  (256 B): sigmoid(idx - 128) in 1..254
ROM_LUT_RELU2 = $c16300 ; 128 x u8  (128 B): min(127, (m*m)>>7)
ROM_LUT_EXP   = $c16400 ; 256 x u8  (256 B): static-scale attention exp LUT
ROM_INIT_META = $c16500 ; initial token history + initial h/x_prev + held-out activations
ROM_BIGRAM    = $c20000 ; 256 x 96 i8 (24,576 B)
ROM_TRIGRAM   = $c30000 ; 256 x 96 i8 (24,576 B)

; Weight bank base: $80 for FastROM weights, $00 for SlowROM weights (REC_MODE=3).
WB_BASE = $80 * (REC_MODE <> 3)

; Layer 0: bank +$01 (Wz=$8000, Wv=$A000, Wo=$C000, Wrouter=$E000), experts +$02..+$05 (Wup=$8000, Wdown=$A000)
; Layer 1: bank +$06 (Wz..Wrouter), experts +$07..+$0A
; Head   : bank +$0B (Whead 256x96 at $8000)
; Layer 2: bank +$0C (Wz..Wrouter), experts +$0D..+$10 (REC_MODE=6)
; Held-out / Unaligned: bank +$11 (64x96 at $8000, 128x96 at $A000, 128x96 unaligned at $C001), bank +$12 (192x192 at $8000)

.segment "CODE"

.proc rti_stub
    rti
.endproc

; Interrupt-safe VBlank handler. Preserves 16-bit A/X/Y, D, DBR and P.
; Never touches $210D, $210E or $211B-$2120 (Mode 7 and PPU-multiplier safe).
.proc nmi_handler
    rep #$30
    .a16
    .i16
    pha
    phx
    phy
    phd
    phb
    lda #$0000
    tcd
    sep #$20
    .a8
    lda #$80
    pha
    plb
    lda a:$4210
    rep #$20
    .a16
    inc a:NMI_COUNT
.if ::REC_MODE = 2
    sep #$20
    .a8
    ; 256-byte VRAM DMA upload from $0200..$02FF to VRAM word $0400.
    lda #$80
    sta a:$2115
    rep #$20
    .a16
    lda #$0400
    sta a:$2116
    lda #$1801
    sta a:$4300
    lda #DMA_BUF
    sta a:$4302
    lda #$0100
    sta a:$4305
    sep #$20
    .a8
    lda #$00
    sta a:$4304
    lda #$01
    sta a:$420b
    ; Live SPC700 I/O port tick handshake (zero stall).
    lda a:NMI_COUNT
    sta a:$2140
    lda a:$2140
    sta a:AUDIO_ECHO
    ; Wait for auto-joypad ready and latch B button (JOY1H bit 7 = $80).
@joy_busy:
    lda a:$4212
    lsr a
    bcs @joy_busy
    lda a:$4219
    and #$80
    beq @no_b
    lda #$01
    sta a:CANCEL_REQ
@no_b:
    rep #$20
    .a16
    inc a:LIVE_DMA_CNT
.endif
    rep #$30
    .a16
    .i16
    plb
    pld
    ply
    plx
    pla
    rti
.endproc

.proc reset
    .a8
    .i8
    sei
    clc
    xce
    cld
    lda #$01
    sta $420d
    jml f:fast_entry + $800000
.endproc

; Atomic NMI-counter + H/V + STAT78 stamp stored at STAMP_BASE + A*7.
; Caller holds D=$0000, DBR=$80, A8, X16. Clobbers A, X.
.macro rec_stamp idx
    ldx #(idx * 7)
    jsr record_mark
.endmacro

.proc record_mark
    .a8
    .i16
@retry:
    lda a:NMI_COUNT
    sta z:DP_MARK_L
    lda a:NMI_COUNT+1
    sta z:DP_MARK_H
    lda a:$213f
    lda a:$2137
    lda a:$213c
    sta a:STAMP_BASE+2,x
    lda a:$213c
    sta a:STAMP_BASE+3,x
    lda a:$213d
    sta a:STAMP_BASE+4,x
    lda a:$213d
    sta a:STAMP_BASE+5,x
    lda a:$213f
    sta a:STAMP_BASE+6,x
    lda a:NMI_COUNT
    cmp z:DP_MARK_L
    bne @retry
    lda a:NMI_COUNT+1
    cmp z:DP_MARK_H
    bne @retry
    lda z:DP_MARK_L
    sta a:STAMP_BASE+0,x
    lda z:DP_MARK_H
    sta a:STAMP_BASE+1,x
    rts
.endproc

; ============================================================================
; Native T3 Gray-walk table builder (width in LIMIT: 96 or 192).
; Builds 64-byte-strided 27-entry biased unsigned 16-bit tables at TABLES ($1000).
; Verifies total vector L1 bias < $8000 (sets C on overflow).
; Caller holds D=$0000, DBR=$80, A16, X16.
; ============================================================================
.macro t3_read_lane lane
    .local pos, acc
    lda a:VECTOR+lane,y
    and #$00ff
    cmp #$0080
    bcc pos
    ora #$ff00
    sta z:LANES+lane*2
    eor #$ffff
    inc a
    bra acc
pos:
    sta z:LANES+lane*2
acc:
    clc
    adc z:PART
    sta z:PART
.endmacro

.proc build_t3_tables
    .a16
    .i16
    stz z:BIAS
    ldx #$0000
    ldy #$0000
t3_group:
    stz z:PART
    t3_read_lane 0
    t3_read_lane 1
    t3_read_lane 2
    lda z:PART
    clc
    adc z:BIAS
    cmp #$8000
    bcc t3_ok
    sec
    rts
t3_ok:
    sta z:BIAS
    ; Rank 0 = (-1, -1, -1) -> PART - lane0 - lane1 - lane2.
    lda z:PART
    sec
    sbc z:LANES+0
    sec
    sbc z:LANES+2
    sec
    sbc z:LANES+4
    sta a:TABLES+0,x
    ; 26 Gray steps matching ternarybench::patterns(3) exactly.
    clc
    adc z:LANES+0
    sta a:TABLES+2,x
    clc
    adc z:LANES+0
    sta a:TABLES+4,x
    clc
    adc z:LANES+2
    sta a:TABLES+6,x
    sec
    sbc z:LANES+0
    sta a:TABLES+8,x
    sec
    sbc z:LANES+0
    sta a:TABLES+10,x
    clc
    adc z:LANES+2
    sta a:TABLES+12,x
    clc
    adc z:LANES+0
    sta a:TABLES+14,x
    clc
    adc z:LANES+0
    sta a:TABLES+16,x
    ; lane2 = 0 (reversed)
    clc
    adc z:LANES+4
    sta a:TABLES+18,x
    sec
    sbc z:LANES+0
    sta a:TABLES+20,x
    sec
    sbc z:LANES+0
    sta a:TABLES+22,x
    sec
    sbc z:LANES+2
    sta a:TABLES+24,x
    clc
    adc z:LANES+0
    sta a:TABLES+26,x
    clc
    adc z:LANES+0
    sta a:TABLES+28,x
    sec
    sbc z:LANES+2
    sta a:TABLES+30,x
    sec
    sbc z:LANES+0
    sta a:TABLES+32,x
    sec
    sbc z:LANES+0
    sta a:TABLES+34,x
    ; lane2 = +1 (forward)
    clc
    adc z:LANES+4
    sta a:TABLES+36,x
    clc
    adc z:LANES+0
    sta a:TABLES+38,x
    clc
    adc z:LANES+0
    sta a:TABLES+40,x
    clc
    adc z:LANES+2
    sta a:TABLES+42,x
    sec
    sbc z:LANES+0
    sta a:TABLES+44,x
    sec
    sbc z:LANES+0
    sta a:TABLES+46,x
    clc
    adc z:LANES+2
    sta a:TABLES+48,x
    clc
    adc z:LANES+0
    sta a:TABLES+50,x
    clc
    adc z:LANES+0
    sta a:TABLES+52,x

    txa
    clc
    adc #$0040          ; 64-byte page-safe stride
    tax
    iny
    iny
    iny
    cpy z:LIMIT
    beq t3_done
    jmp t3_group
t3_done:
    clc
    rts
.endproc

; ============================================================================
; T3 inner projection macro: groups (32 or 64), base_page (128=$8000, 160=$A000,
; 192=$C000, 224=$E000), addr_off (0 aligned, 1 unaligned), rows (4..256),
; shift (0, 3, or 4), dst_addr, use_long_wram (0 or 1).
; Caller sets DBR = weight bank before calling; restores DBR = $80 after.
; Uses A16, X8/Y8 (SEP #$10) for zero page crossings and exact 4-cycle abs,Y.
; ============================================================================
.macro t3_project_rows groups, base_page, addr_off, rows, shift, dst_addr, use_long_wram
    .local row_lo, done_lo, row_hi, done_hi
    rep #$20
    sep #$10
    .a16
    .i8
    ldy #$00
    stz z:TMP0          ; output byte offset (0, 2, ..., 254)
row_lo:
    lda #$0000
    clc
    .repeat groups, g
        ldx a:$0100 * (base_page + g) + addr_off,y
        adc a:$0040 * (64 + g),x
    .endrepeat
    sec
    sbc z:BIAS
    .repeat shift
        cmp #$8000
        ror a
    .endrepeat
    ldx z:TMP0
    .if use_long_wram
        sta f:$7e0000 + dst_addr,x
    .else
        sta a:dst_addr,x
    .endif
    inx
    inx
    stx z:TMP0
    iny
    .if rows <= 128
        cpy #(rows & $ff)
    .else
        cpy #$80
    .endif
    beq done_lo
    jmp row_lo
done_lo:
    .if rows > 128
    stz z:TMP0
row_hi:
    lda #$0000
    clc
    .repeat groups, g
        ldx a:$0100 * (base_page + g) + addr_off,y
        adc a:$0040 * (64 + g),x
    .endrepeat
    sec
    sbc z:BIAS
    .repeat shift
        cmp #$8000
        ror a
    .endrepeat
    ldx z:TMP0
    .if use_long_wram
        sta f:$7e0000 + dst_addr + $0100,x
    .else
        sta a:dst_addr + $0100,x
    .endif
    inx
    inx
    stx z:TMP0
    iny
    cpy #(rows & $ff)
    beq done_hi
    jmp row_hi
done_hi:
    .endif
    rep #$10
    .i16
.endmacro

; ============================================================================
; Element-wise kernels (D=$0000, DBR=$80, 100% Mode-7 safe).
; ============================================================================

; Hashed bigram + trigram ROM n-gram + token embedding -> VEC_X (96 x i16).
; Formula: x[c] = (emb[cur][c] << 2) + bi[b2][c] + tri[b3][c].
.proc embed_and_ngram
    .a8
    .i16
    ; Compute bigram bucket b2 = ((prev1 * 73) ^ (cur * 131) ^ $5A) & $FF via 5A22 mul.
    lda a:TOK_HIST+1
    sta a:$4202
    lda #73
    sta a:$4203
    nop
    nop
    nop
    nop
    lda a:$4216
    sta z:TMP0
    lda a:TOK_HIST+2
    sta a:$4202
    lda #131
    sta a:$4203
    nop
    nop
    nop
    nop
    lda a:$4216
    eor z:TMP0
    eor #$5a
    sta z:TMP1          ; b2

    ; Trigram bucket b3 = ((prev2 * 37) ^ b2 ^ $FF) & $FF -> wait: match exact formula:
    ; b3 = ((prev2 * 37) ^ (prev1 * 73) ^ (cur * 131) ^ $A5) & $FF = (prev2*37) ^ b2 ^ $FF.
    lda a:TOK_HIST+0
    sta a:$4202
    lda #37
    sta a:$4203
    nop
    nop
    nop
    nop
    lda a:$4216
    eor z:TMP1
    eor #$ff
    sta z:TMP2          ; b3

    ; Offsets in ROM tables: bucket * 96 = (bucket << 6) + (bucket << 5).
    ; Compute cur*96 -> TMP0, b2*96 -> TMP1, b3*96 -> TMP2 (16-bit).
    rep #$20
    .a16
    lda a:TOK_HIST+2
    and #$00ff
    asl a
    asl a
    asl a
    asl a
    asl a               ; * 32
    sta z:TMP3
    asl a               ; * 64
    clc
    adc z:TMP3          ; * 96
    sta z:TMP0

    lda z:TMP1
    and #$00ff
    asl a
    asl a
    asl a
    asl a
    asl a
    sta z:TMP3
    asl a
    clc
    adc z:TMP3
    sta z:TMP1

    lda z:TMP2
    and #$00ff
    asl a
    asl a
    asl a
    asl a
    asl a
    sta z:TMP3
    asl a
    clc
    adc z:TMP3
    sta z:TMP2

    ; Accumulate 96 channels into VEC_X.
    ldy #$0000          ; channel byte index 0..95
    stz z:TMP3          ; output word offset 0..190
@ch:
    tya
    clc
    adc z:TMP0
    tax
    lda f:ROM_EMB,x
    and #$00ff
    cmp #$0080
    bcc :+
    ora #$ff00
:
    asl a
    asl a
    sta z:LIMIT

    tya
    clc
    adc z:TMP1
    tax
    lda f:ROM_BIGRAM,x
    and #$00ff
    cmp #$0080
    bcc :+
    ora #$ff00
:
    clc
    adc z:LIMIT
    sta z:LIMIT

    tya
    clc
    adc z:TMP2
    tax
    lda f:ROM_TRIGRAM,x
    and #$00ff
    cmp #$0080
    bcc :+
    ora #$ff00
:
    clc
    adc z:LIMIT
    ldx z:TMP3
    sta a:VEC_X,x
    inx
    inx
    stx z:TMP3
    iny
    cpy #96
    bne @ch
    rts
.endproc

; Static-scale RMSNorm + int8 quantize on 96-element i16 vector at (z:TMP0) -> VECTOR ($0300..$035F).
; Uses 128-entry ROM square LUT + 256-entry ROM inv_rms LUT + Mode-7-safe 5A22 $4202/$4203 multiply.
; Caller sets z:TMP0 = source base address (VEC_X, VEC_T1, etc.), D=$0000, DBR=$80, A16, X16.
.proc rmsnorm_quant_96
    .a16
    .i16
    stz z:SUM_LO
    stz z:SUM_HI
    ldy #$0000
@sq_loop:
    lda (TMP0),y
    bpl @pos_sq
    eor #$ffff
    inc a
@pos_sq:
    lsr a
    lsr a
    lsr a               ; |x| >> 3
    cmp #128
    bcc @sq_cap
    lda #127
@sq_cap:
    asl a
    tax
    lda f:ROM_LUT_SQ,x
    clc
    adc z:SUM_LO
    sta z:SUM_LO
    bcc @no_cry
    inc z:SUM_HI
@no_cry:
    iny
    iny
    cpy #192
    bne @sq_loop

    ; idx = min(255, sum_sq >> 13) = ((SUM_HI << 3) | (SUM_LO >> 13)) clamped to 255.
    lda z:SUM_LO
    xba
    and #$00ff
    lsr a
    lsr a
    lsr a
    lsr a
    lsr a               ; SUM_LO >> 13 (0..7)
    sta z:TMP1
    lda z:SUM_HI
    asl a
    asl a
    asl a
    ora z:TMP1
    cmp #256
    bcc @idx_ok
    lda #255
@idx_ok:
    tax
    sep #$20
    .a8
    lda f:ROM_LUT_IRMS,x
    sta z:NORM_INV

    ; Quantize each lane: a = min(255, |x| >> 2), q = (a * inv_rms) >> 8, apply sign, clamp [-127, 127].
    ; Fill the 8-cycle 5A22 wait with loop index advancement (zero wasted NOPs).
    ldy #$0000          ; word byte offset 0..190
    ldx #$0000          ; output byte offset 0..95
@q_loop:
    rep #$20
    .a16
    lda (TMP0),y
    bmi @q_neg
    lsr a
    lsr a
    cmp #256
    bcc @a_pos_ok
    lda #255
@a_pos_ok:
    sep #$20
    .a8
    sta a:$4202
    lda z:NORM_INV
    sta a:$4203
    iny                 ; 2 cyc
    iny                 ; 2 cyc
    nop                 ; 2 cyc
    nop                 ; 2 cyc -> 8 CPU cycles elapsed!
    lda a:$4217         ; (a * inv_rms) >> 8
    cmp #128
    bcc @p_store
    lda #127
@p_store:
    sta a:VECTOR,x
    inx
    cpy #192
    bne @q_loop
    bra @q_done
@q_neg:
    .a16
    eor #$ffff
    inc a
    lsr a
    lsr a
    cmp #256
    bcc @a_neg_ok
    lda #255
@a_neg_ok:
    sep #$20
    .a8
    sta a:$4202
    lda z:NORM_INV
    sta a:$4203
    iny                 ; 2 cyc
    iny                 ; 2 cyc
    nop                 ; 2 cyc
    nop                 ; 2 cyc -> 8 CPU cycles elapsed!
    lda a:$4217
    cmp #128
    bcc @n_mag_ok
    lda #127
@n_mag_ok:
    eor #$ff
    inc a
    sta a:VECTOR,x
    inx
    cpy #192
    bne @q_loop
@q_done:
    stz a:VECTOR+96     ; zero guard byte for T3 builder
    rep #$20
    .a16
    rts
.endproc

; Token shift: VEC_T1[c] = x_prev[c] + mu_c * (VEC_X[c] - x_prev[c]), x_prev[c] = VEC_X[c].
; Even channels: mu = 1/2 (diff >> 1). Odd channels: mu = 3/4 ((diff >> 1) + (diff >> 2)).
; Caller passes x_prev base address in z:TMP0.
.proc token_shift_96
    .a16
    .i16
    ldy #$0000          ; byte offset 0..190 (48 pairs)
@pair:
    ; Even channel (mu = 1/2):
    lda a:VEC_X,y
    sec
    sbc (TMP0),y
    cmp #$8000
    ror a               ; diff >> 1
    clc
    adc (TMP0),y
    sta a:VEC_T1,y
    lda a:VEC_X,y
    sta (TMP0),y

    iny
    iny

    ; Odd channel (mu = 3/4):
    lda a:VEC_X,y
    sec
    sbc (TMP0),y
    cmp #$8000
    ror a               ; diff >> 1
    sta z:TMP1
    cmp #$8000
    ror a               ; diff >> 2
    clc
    adc z:TMP1
    clc
    adc (TMP0),y
    sta a:VEC_T1,y
    lda a:VEC_X,y
    sta (TMP0),y

    iny
    iny
    cpy #192
    bne @pair
    rts
.endproc

; Mode-7-safe signed i16 * u8 >> 8 macro using 5A22 hardware multiplier ($4202/$4203).
; Input: A16 = signed i16 val, w_dp = zero-page u8 weight w (0..255).
; Output: A16 = signed floor(|val| * w / 256) with original sign.
.macro smul_inline w_dp
    .local pos, done, neg_hi
    stz z:TMP2
    bpl pos
    inc z:TMP2
    eor #$ffff
    inc a
pos:
    sta z:TMP1          ; mag_lo in TMP1, mag_hi in TMP1+1
    sep #$20
    .a8
    sta a:$4202         ; low byte already in A8!
    lda z:w_dp
    sta a:$4203
    lda z:TMP1+1        ; 3 cyc (overlaps 5A22 wait!)
    tax                 ; 2 cyc (save mag_hi in X low byte)
    stz z:TMP3+1        ; 3 cyc -> 8 CPU cycles elapsed!
    lda a:$4217         ; (mag_lo * w) >> 8
    sta z:TMP3
    txa
    beq neg_hi          ; fast path when mag_hi == 0 (skips 2nd multiply!)
    sta a:$4202
    lda z:w_dp
    sta a:$4203
    nop
    nop
    nop
    nop
    rep #$20
    .a16
    lda a:$4216
    clc
    adc z:TMP3
    bra done
neg_hi:
    rep #$20
    .a16
    lda z:TMP3
done:
    ldx z:TMP2
    beq :+
    eor #$ffff
    inc a
:
.endmacro

; Saturating signed 16-bit addition: A16 + mem -> A16 clamped to [-32768, 32767].
.macro sat_add16 mem
    .local done, neg_ovf
    clc
    adc mem
    bvc done
    bmi neg_ovf
    lda #$8000
    bra done
neg_ovf:
    lda #$7fff
done:
.endmacro

; minGRU-style gated recurrent channel update (96 channels):
;   z = sigmoid_lut[clamp(VEC_T1[c] >> 2, -128..127) + 128] (u8 in 1..254)
;   h[c] = sat16(smul(h[c], 255 - z) + smul(VEC_T2[c], z))
; Caller passes STATE_H base in z:TMP0. Writes updated h back to STATE_H AND copies to VEC_T1.
.proc mingru_update_96
    .a16
    .i16
    ldy #$0000          ; byte offset 0..190
mg_ch:
    ; Gate lookup: clamp(VEC_T1[c] >> 2, -128..127) + 128 -> 0..255.
    lda a:VEC_T1,y
    cmp #$8000
    ror a
    cmp #$8000
    ror a
    clc
    adc #128
    bpl mg_lo_ok
    lda #$0000
    bra mg_idx_ready
mg_lo_ok:
    cmp #256
    bcc mg_idx_ready
    lda #255
mg_idx_ready:
    tax
    sep #$20
    .a8
    lda f:ROM_LUT_SIG,x
    sta z:SHIFT_CNT     ; z (u8)
    eor #$ff            ; 255 - z
    sta z:NORM_INV
    rep #$20
    .a16
    lda (TMP0),y        ; h_prev[c]
    smul_inline NORM_INV
    sta z:LIMIT         ; term1 = smul(h_prev, 255 - z)

    lda a:VEC_T2,y      ; v[c]
    smul_inline SHIFT_CNT
    sat_add16 z:LIMIT
    sta a:VEC_T1,y
    sta (TMP0),y
    iny
    iny
    cpy #192
    beq mg_done
    jmp mg_ch
mg_done:
    rts
.endproc

; Saturating residual add: VEC_X[c] = sat16(VEC_X[c] + src[c]) for 96 channels.
; Caller passes src base in z:TMP0.
.proc residual_add_96
    .a16
    .i16
    ldy #$0000
    ldx z:TMP0
res_ch:
    lda a:VEC_X,y
    sat_add16 {a:$0000,x}
    sta a:VEC_X,y
    inx
    inx
    iny
    iny
    cpy #192
    bne res_ch
    rts
.endproc

; ReLU^2 + int8 quantize over 192 FFN channels: OUT_BUF[0..191] (i16) -> VECTOR[0..191] (i8).
; For u <= 0 -> 0; else m = min(u >> 2, 127) -> ROM_LUT_RELU2[m].
.proc relu2_quant_192
    .a16
    .i16
    ldx #$0000
    ldy #$0000
@ch:
    lda a:OUT_BUF,x
    bmi @zero
    beq @zero
    lsr a
    lsr a
    cmp #128
    bcc @cap
    lda #127
@cap:
    phx
    tax
    sep #$20
    .a8
    lda f:ROM_LUT_RELU2,x
    sta a:VECTOR,y
    rep #$20
    .a16
    plx
    bra @next
@zero:
    sep #$20
    .a8
    lda #$00
    sta a:VECTOR,y
    rep #$20
    .a16
@next:
    inx
    inx
    iny
    cpy #192
    bne @ch
    sep #$20
    .a8
    stz a:VECTOR+192
    rep #$20
    .a16
    rts
.endproc

; Signed 16-bit argmax over N entries at OUT_BUF (N in z:LIMIT: 4 or 256).
; Returns winner index in z:NEXT_TOKEN and value in z:BEST_LOGIT. Ties broken by lowest index.
.proc argmax_out
    .a16
    .i16
    lda a:OUT_BUF
    sta z:BEST_LOGIT
    stz z:NEXT_TOKEN
    ldx #$0002
    ldy #$0001
@scan:
    lda a:OUT_BUF,x
    ; Signed compare: A > BEST_LOGIT iff (BEST_LOGIT - A) has N != V (strictly negative signed diff).
    lda z:BEST_LOGIT
    sec
    sbc a:OUT_BUF,x
    bvc @no_ovf
    eor #$8000
@no_ovf:
    bpl @keep
    lda a:OUT_BUF,x
    sta z:BEST_LOGIT
    sty z:NEXT_TOKEN
@keep:
    inx
    inx
    iny
    cpy z:LIMIT
    bne @scan
    rts
.endproc

; ============================================================================
; One complete ternary recurrent layer (d=96, ff=192, E=4 routed experts).
; ============================================================================
.macro run_recurrent_layer layer_id, base_bank, state_h, state_p, route_slot, long_wram, stamp_en
    .local skip_cancel1, skip_cancel2, e0, e1, e2, e3, expert_done
    ; 1. Pre-mixer RMSNorm + quantize on VEC_X -> VECTOR (no! token-shift runs on VEC_X, then RMSNorm -> VECTOR)
    ;    Follow arch-experiments.md: token shift on X -> T1, then RMSNorm+quant on T1 -> VECTOR.
    rep #$20
    .a16
    lda #state_p
    sta z:TMP0
    .if stamp_en
        sep #$20
        .a8
        rec_stamp 1
        rep #$20
        .a16
    .endif
    jsr token_shift_96
    .if stamp_en
        sep #$20
        .a8
        rec_stamp 2
        rep #$20
        .a16
    .endif

    lda #VEC_T1
    sta z:TMP0
    jsr rmsnorm_quant_96
    .if stamp_en
        sep #$20
        .a8
        rec_stamp 3
        rep #$20
        .a16
    .endif

    ; 2. Build T3 table once for width 96, reuse across Wz (96x96) and Wv (96x96).
    lda #96
    sta z:LIMIT
    jsr build_t3_tables
    bcc :+
    jmp fail_bias
:
    .if stamp_en
        sep #$20
        .a8
        rec_stamp 4
        rep #$20
        .a16
    .endif

    sep #$20
    .a8
    lda #(WB_BASE + base_bank)
    pha
    plb
    t3_project_rows 32, 128, 0, 96, 3, VEC_T1, long_wram
    .if stamp_en
        sep #$20
        .a8
        lda #$80
        pha
        plb
        rec_stamp 5
        lda #(WB_BASE + base_bank)
        pha
        plb
    .endif
    t3_project_rows 32, 160, 0, 96, 3, VEC_T2, long_wram
    sep #$20
    .a8
    lda #$80
    pha
    plb
    .if stamp_en
        rec_stamp 6
    .endif

    ; In long_wram mode, mirror $7E:VEC_T1/T2 back to low WRAM for downstream elementwise ops.
    .if long_wram
        rep #$20
        .a16
        ldx #$0000
    :
        lda f:$7e0000 + VEC_T1,x
        sta a:VEC_T1,x
        lda f:$7e0000 + VEC_T2,x
        sta a:VEC_T2,x
        inx
        inx
        cpx #192
        bne :-
    .endif

    ; 3. minGRU-style gated recurrent update on 96 channels.
    rep #$20
    .a16
    lda #state_h
    sta z:TMP0
    jsr mingru_update_96
    .if stamp_en
        sep #$20
        .a8
        rec_stamp 7
        rep #$20
        .a16
    .endif

    ; 4. Quantize h_new (VEC_T1) -> build T3 table -> Wo (96x96) -> residual add.
    lda #VEC_T1
    sta z:TMP0
    jsr rmsnorm_quant_96
    lda #96
    sta z:LIMIT
    jsr build_t3_tables
    bcc :+
    jmp fail_bias
:
    sep #$20
    .a8
    lda #(WB_BASE + base_bank)
    pha
    plb
    t3_project_rows 32, 192, 0, 96, 3, VEC_T2, long_wram
    sep #$20
    .a8
    lda #$80
    pha
    plb
    .if long_wram
        rep #$20
        .a16
        ldx #$0000
    :
        lda f:$7e0000 + VEC_T2,x
        sta a:VEC_T2,x
        inx
        inx
        cpx #192
        bne :-
    .endif
    rep #$20
    .a16
    lda #VEC_T2
    sta z:TMP0
    jsr residual_add_96

    ; Cooperative cancel check between mixer and FFN (REC_MODE=2).
    .if ::REC_MODE = 2
        sep #$20
        .a8
        lda a:CANCEL_REQ
        beq skip_cancel1
        lda #(layer_id * 2 + 1)
        sta a:CANCELLED_AT
        jmp cancelled_exit
    skip_cancel1:
        rep #$20
        .a16
    .endif

    ; 5. Pre-FFN RMSNorm + quantize on VEC_X -> build T3 table (width 96) -> 4-expert router.
    lda #VEC_X
    sta z:TMP0
    jsr rmsnorm_quant_96
    lda #96
    sta z:LIMIT
    jsr build_t3_tables
    bcc :+
    jmp fail_bias
:
    .if stamp_en
        sep #$20
        .a8
        rec_stamp 8
    .endif
    sep #$20
    .a8
    lda #(WB_BASE + base_bank)
    pha
    plb
    t3_project_rows 32, 224, 0, 4, 0, OUT_BUF, 0
    sep #$20
    .a8
    lda #$80
    pha
    plb
    rep #$20
    .a16
    lda #4
    sta z:LIMIT
    jsr argmax_out
    sep #$20
    .a8
    lda z:NEXT_TOKEN
    sta a:route_slot
    .if stamp_en
        rec_stamp 9
    .endif

    ; 6. Select active expert bank (base_bank + 1 + route) -> W_up (192x96) reusing width-96 T3 table!
    lda a:route_slot
    clc
    adc #(WB_BASE + base_bank + 1)
    pha
    plb
    t3_project_rows 32, 128, 0, 192, 3, OUT_BUF, long_wram
    sep #$20
    .a8
    lda #$80
    pha
    plb
    .if stamp_en
        rec_stamp 10
    .endif
    .if long_wram
        rep #$20
        .a16
        ldx #$0000
    :
        lda f:$7e0000 + OUT_BUF,x
        sta a:OUT_BUF,x
        inx
        inx
        cpx #384
        bne :-
    .endif

    ; 7. ReLU^2 + quantize (192 channels) -> build width-192 T3 table (4,096 B at $1000..$1FFF).
    rep #$20
    .a16
    jsr relu2_quant_192
    .if stamp_en
        sep #$20
        .a8
        rec_stamp 11
        rep #$20
        .a16
    .endif
    lda #192
    sta z:LIMIT
    jsr build_t3_tables
    bcc :+
    jmp fail_bias
:
    .if stamp_en
        sep #$20
        .a8
        rec_stamp 12
    .endif

    ; 8. Active expert W_down (96x192) -> residual add into VEC_X.
    sep #$20
    .a8
    lda a:route_slot
    clc
    adc #(WB_BASE + base_bank + 1)
    pha
    plb
    t3_project_rows 64, 160, 0, 96, 4, VEC_T2, long_wram
    sep #$20
    .a8
    lda #$80
    pha
    plb
    .if stamp_en
        rec_stamp 13
    .endif
    .if long_wram
        rep #$20
        .a16
        ldx #$0000
    :
        lda f:$7e0000 + VEC_T2,x
        sta a:VEC_T2,x
        inx
        inx
        cpx #192
        bne :-
    .endif
    rep #$20
    .a16
    lda #VEC_T2
    sta z:TMP0
    jsr residual_add_96

    .if ::REC_MODE = 2
        sep #$20
        .a8
        lda a:CANCEL_REQ
        beq skip_cancel2
        lda #(layer_id * 2 + 2)
        sta a:CANCELLED_AT
        jmp cancelled_exit
    skip_cancel2:
        rep #$20
        .a16
    .endif
.endmacro

; ============================================================================
; Optional static-scale int8 attention head (REC_MODE=7):
; 64 keys x 16 lanes = 1,024 lane products, Mode-7-safe 5A22 signed 8x8 multiply,
; static shift (no block-float per-key exponent alignment), 256-entry ROM exp LUT.
; Layout in long WRAM ($7E:2000):
;   $7E:2000..$7E:23FF (1,024 B): K[64][16] (i8)
;   $7E:2400..$7E:27FF (1,024 B): V[64][16] (i8)
;   ATTN_SCR ($0640..$064F, 16 B): Q[16] (i8)
;   ATTN_SCR+$20 ($0660..$069F, 64 B): weights w[64] (u8 from exp LUT)
;   OUT_BUF ($0A00..$0A1F, 32 B): output O[16] (i16)
; ============================================================================
.if ::REC_MODE = 7
; Signed 8x8 multiply using 5A22 ($4202/$4203): A8 = a (i8), z:NORM_INV = b (i8) -> A16 = a*b (i16).
.proc smul_i8_i8
    .a8
    .i16
    stz z:TMP2
    cmp #$80
    bcc @a_pos
    eor #$ff
    inc a
    inc z:TMP2
@a_pos:
    sta a:$4202
    lda z:NORM_INV
    cmp #$80
    bcc @b_pos
    eor #$ff
    inc a
    inc z:TMP2
@b_pos:
    sta a:$4203
    nop
    nop
    nop
    nop
    rep #$20
    .a16
    lda a:$4216
    lsr z:TMP2          ; bit 0 set iff signs differed
    bcc @done
    eor #$ffff
    inc a
@done:
    rts
.endproc

.proc run_static_attention_64x16
    .a16
    .i16
    ; Pass 1: score each of 64 keys -> max score, store score_idx = clamp(dot>>6, -128..127)+128.
    lda #$8000
    sta z:BEST_LOGIT    ; max_score
    ldx #$0000          ; key index 0..63
@key_score:
    stx z:TMP0          ; save key index
    txa
    asl a
    asl a
    asl a
    asl a
    sta z:TMP1          ; key * 16 byte offset
    stz z:LIMIT         ; dot accumulator (i16, |dot| <= 16*127*127? Wait: clamp Q,K in [-64,63] -> |dot| <= 65536, shift >>1 inside? Keep |Q|,|K|<=45 -> |dot|<=32400 fits i16!)
    ldy #$0000          ; lane 0..15
@lane_qk:
    tya
    clc
    adc z:TMP1
    tax
    sep #$20
    .a8
    lda f:$7e2000,x     ; K[key][lane]
    sta z:NORM_INV
    lda a:ATTN_SCR,y    ; Q[lane]
    jsr smul_i8_i8
    .a16
    clc
    adc z:LIMIT
    sta z:LIMIT
    iny
    cpy #16
    bne @lane_qk
    ; Store raw i16 score at OUT_BUF + 2*key.
    ldx z:TMP0
    txa
    asl a
    tax
    lda z:LIMIT
    sta a:OUT_BUF+$40,x
    ; Update max_score.
    lda z:BEST_LOGIT
    sec
    sbc z:LIMIT
    bvc :+
    eor #$8000
:
    bpl @not_max
    lda z:LIMIT
    sta z:BEST_LOGIT
@not_max:
    ldx z:TMP0
    inx
    cpx #64
    bne @key_score

    ; Pass 2: exp_lut[clamp((score - max) >> 4, -255..0) + 255] -> u8 weight w[k], sum_w -> u16.
    stz z:SUM_LO
    ldx #$0000
    ldy #$0000
@exp_loop:
    lda a:OUT_BUF+$40,x
    sec
    sbc z:BEST_LOGIT    ; <= 0
    cmp #$8000
    ror a
    cmp #$8000
    ror a
    cmp #$8000
    ror a
    cmp #$8000
    ror a               ; diff >> 4 (<= 0)
    clc
    adc #255
    bpl @e_ok
    lda #$0000
@e_ok:
    phx
    tax
    sep #$20
    .a8
    lda f:ROM_LUT_EXP,x
    sta a:ATTN_SCR+$20,y
    rep #$20
    .a16
    and #$00ff
    clc
    adc z:SUM_LO
    sta z:SUM_LO
    plx
    inx
    inx
    iny
    cpy #64
    bne @exp_loop

    ; Pass 3: value mix O[lane] = sum_k (w[k] * V[k][lane]) >> 8 (16 lanes x 64 keys).
    ldy #$0000          ; lane 0..15
@lane_v:
    stz z:LIMIT         ; 16-bit lane accumulator (|acc| <= 64*255*45/256? Accumulate full sum>>4!)
    stz z:SUM_HI
    ldx #$0000          ; key 0..63
@key_v:
    stx z:TMP0
    sep #$20
    .a8
    lda a:ATTN_SCR+$20,x ; w[k] (u8)
    beq @skip_k
    sta z:NORM_INV
    rep #$20
    .a16
    txa
    asl a
    asl a
    asl a
    asl a
    clc
    adc z:TMP3          ; lane
    tax
    sep #$20
    .a8
    lda f:$7e2400,x     ; V[k][lane] (i8)
    stz z:TMP2
    cmp #$80
    bcc @v_pos
    eor #$ff
    inc a
    inc z:TMP2
@v_pos:
    sta a:$4202
    lda z:NORM_INV
    sta a:$4203
    nop
    nop
    nop
    nop
    rep #$20
    .a16
    lda a:$4216         ; |V| * w (u16)
    lsr a
    lsr a
    lsr a
    lsr a               ; >> 4 so 64 keys never overflow i16
    lsr z:TMP2
    bcc @v_add
    eor #$ffff
    inc a
@v_add:
    clc
    adc z:LIMIT
    sta z:LIMIT
@skip_k:
    rep #$20
    .a16
    ldx z:TMP0
    inx
    cpx #64
    bne @key_v
    tya
    asl a
    tax
    lda z:LIMIT
    sta a:OUT_BUF,x
    iny
    sty z:TMP3
    cpy #16
    bne @lane_v
    rts
.endproc
.endif

; ============================================================================
; Main entry (runs in FastROM bank $80).
; ============================================================================
.proc fast_entry
    rep #$30
    .a16
    .i16
    ldx #STACK_TOP
    txs
    lda #$0000
    tcd
    sep #$20
    .a8
    phk
    plb                 ; DBR = $80
    stz NMITIMEN
    stz HDMAEN
    lda #$80
    sta INIDISP
    ppu_quiet

    ; Zero DP mailboxes ($0010..$00FF) and plant stack canary.
    rep #$20
    .a16
    ldx #$0010
@clr_dp:
    stz a:$0000,x
    inx
    inx
    cpx #$0100
    bne @clr_dp
    lda #$ac35
    sta a:STACK_CANARY

    sep #$20
    .a8
    phk
    pla
    sta a:PBR_SEEN
    lda #::REC_MODE
    sta a:MODE_ID

    ; In REC_MODE=2, set up period Mode 1 display (blue field + cream bar) and enable screen + auto-joypad.
.if ::REC_MODE = 2
    stz BGMODE
    stz BG1SC
    lda #$01
    sta BG12NBA
    stz CGADD
    lda #$c2
    sta CGDATA
    lda #$38
    sta CGDATA
    lda #$3d
    sta CGDATA
    lda #$43
    sta CGDATA
    ; Seed 256-byte DMA shadow buffer at $0200..$02FF.
    ldx #$0000
@seed_dma:
    txa
    sta a:DMA_BUF,x
    inx
    cpx #$0100
    bne @seed_dma
    lda #$01
    sta TM
    stz TS
    lda #$0f
    sta INIDISP
    lda a:$4210
    lda #$81            ; VBlank NMI + auto-joypad
    sta NMITIMEN
.else
    lda a:$4210
    lda #$80            ; VBlank NMI counter only (forced blank)
    sta NMITIMEN
.endif

    ; Wait for first VBlank NMI and settle cleanly into active scan.
@wait_nmi:
    lda a:NMI_COUNT
    beq @wait_nmi
@wait_act:
    lda a:$4212
    bmi @wait_act
    ldx #$0300
@settle:
    dex
    bne @settle

    ; ------------------------------------------------------------------------
    ; Variants 1, 2, 3, 6: Complete ternary recurrent token (2 or 3 layers).
    ; ------------------------------------------------------------------------
.if ::REC_MODE = 1 .or ::REC_MODE = 2 .or ::REC_MODE = 3 .or ::REC_MODE = 6
    ; Load initial token history (3 B) and initial recurrent state h/x_prev from ROM_INIT_META.
    ldx #$0000
@ld_hist:
    lda f:ROM_INIT_META,x
    sta a:TOK_HIST,x
    inx
    cpx #3
    bne @ld_hist

    rep #$20
    .a16
    ldx #$0000
@ld_state:
    lda f:ROM_INIT_META+$10,x
    sta a:STATE_H0,x
    inx
    inx
    cpx #768            ; 2 layers x (192 B h + 192 B x_prev)
    bne @ld_state
    .if ::REC_MODE = 6
        ; Layer 2 state lives in long WRAM ($7E:2800..$7E:297F), staged into $0700/$07C0 when layer 2 runs
        ; or copied cleanly after saving layer 0 state! Even simpler: keep L2 state at $7E:2800.
        ldx #$0000
    @ld_state2:
        lda f:ROM_INIT_META+$310,x
        sta f:$7e2800,x
        inx
        inx
        cpx #384
        bne @ld_state2
    .endif

    ; Stamp 0: start of complete token (before embed + n-gram).
    sep #$20
    .a8
    rec_stamp 0

    jsr embed_and_ngram

    ; Layer 0 (stamps 1..13 captured in REC_MODE=1!).
    .if ::REC_MODE = 1
        run_recurrent_layer 0, 1, STATE_H0, STATE_P0, ROUTE_L0, 0, 1
    .elseif ::REC_MODE = 3
        run_recurrent_layer 0, 1, STATE_H0, STATE_P0, ROUTE_L0, 1, 0
    .else
        run_recurrent_layer 0, 1, STATE_H0, STATE_P0, ROUTE_L0, 0, 0
    .endif

    ; Layer 1 (banks +$06..+$0A).
    .if ::REC_MODE = 3
        run_recurrent_layer 1, 6, STATE_H1, STATE_P1, ROUTE_L1, 1, 0
    .else
        run_recurrent_layer 1, 6, STATE_H1, STATE_P1, ROUTE_L1, 0, 0
    .endif

    ; Held-out Layer 2 (REC_MODE=6, banks +$0C..+$10): swap L0 state out to $7E:2A00, stage L2 into STATE_H0/P0, run, swap back!
    .if ::REC_MODE = 6
        rep #$20
        .a16
        ldx #$0000
    @swap_in2:
        lda a:STATE_H0,x
        sta f:$7e2a00,x
        lda f:$7e2800,x
        sta a:STATE_H0,x
        inx
        inx
        cpx #384
        bne @swap_in2

        run_recurrent_layer 2, 12, STATE_H0, STATE_P0, ROUTE_L2, 0, 0

        rep #$20
        .a16
        ldx #$0000
    @swap_out2:
        lda a:STATE_H0,x
        sta f:$7e2800,x
        lda f:$7e2a00,x
        sta a:STATE_H0,x
        inx
        inx
        cpx #384
        bne @swap_out2
    .endif

    ; Final RMSNorm + quantize -> build width-96 T3 table -> untied 256x96 head (bank +$0B) -> argmax!
    rep #$20
    .a16
    lda #VEC_X
    sta z:TMP0
    jsr rmsnorm_quant_96
    lda #96
    sta z:LIMIT
    jsr build_t3_tables
    bcc :+
    jmp fail_bias
:
    .if ::REC_MODE = 1
        sep #$20
        .a8
        rec_stamp 14
    .endif
    sep #$20
    .a8
    lda #(WB_BASE + 11)
    pha
    plb
    .if ::REC_MODE = 3
        t3_project_rows 32, 128, 0, 256, 3, OUT_BUF, 1
    .else
        t3_project_rows 32, 128, 0, 256, 3, OUT_BUF, 0
    .endif
    sep #$20
    .a8
    lda #$80
    pha
    plb
    .if ::REC_MODE = 3
        rep #$20
        .a16
        ldx #$0000
    :
        lda f:$7e0000 + OUT_BUF,x
        sta a:OUT_BUF,x
        inx
        inx
        cpx #512
        bne :-
    .endif
    .if ::REC_MODE = 1
        sep #$20
        .a8
        rec_stamp 15
    .endif
    rep #$20
    .a16
    lda #256
    sta z:LIMIT
    jsr argmax_out

    ; Final stamp (stamp 16 in REC_MODE=1, stamp 1 in REC_MODE=2/3/6).
    sep #$20
    .a8
    .if ::REC_MODE = 1
        rec_stamp 16
    .else
        rec_stamp 1
    .endif
.endif

    ; ------------------------------------------------------------------------
    ; Variant 4: Page-alignment comparison (128x96 aligned vs +1 unaligned).
    ; ------------------------------------------------------------------------
.if ::REC_MODE = 4
    ldx #$0000
@ld_v4:
    lda f:ROM_INIT_META,x
    sta a:VECTOR,x
    inx
    cpx #96
    bne @ld_v4
    stz a:VECTOR+96
    rep #$20
    .a16
    lda #96
    sta z:LIMIT
    jsr build_t3_tables
    bcc :+
    jmp fail_bias
:
    sep #$20
    .a8
    rec_stamp 0
    lda #(WB_BASE + 17)
    pha
    plb
    t3_project_rows 32, 160, 0, 128, 0, OUT_BUF, 0
    sep #$20
    .a8
    lda #$80
    pha
    plb
    rec_stamp 1
    lda #(WB_BASE + 17)
    pha
    plb
    t3_project_rows 32, 192, $ff, 128, 0, OUT_BUF+$100, 0
    sep #$20
    .a8
    lda #$80
    pha
    plb
    rec_stamp 2
.endif

    ; ------------------------------------------------------------------------
    ; Variant 5: 3 held-out full projections on independent activation/code traces
    ;   P0: 64x96  (bank +$11 $8000, trace 0 at ROM_INIT_META+$000) -> OUT_BUF+$000 (128 B)
    ;   P1: 128x96 (bank +$11 $A000, trace 1 at ROM_INIT_META+$100) -> $7E:2000 (256 B)
    ;   P2: 192x192(bank +$12 $8000, trace 2 at ROM_INIT_META+$200) -> $7E:2200 (384 B)
    ; ------------------------------------------------------------------------
.if ::REC_MODE = 5
    ; Held-out P0 (64x96):
    ldx #$0000
@ld_p0:
    lda f:ROM_INIT_META,x
    sta a:VECTOR,x
    inx
    cpx #96
    bne @ld_p0
    stz a:VECTOR+96
    rec_stamp 0
    rep #$20
    .a16
    lda #96
    sta z:LIMIT
    jsr build_t3_tables
    bcc :+
    jmp fail_bias
:
    sep #$20
    .a8
    lda #(WB_BASE + 17)
    pha
    plb
    t3_project_rows 32, 128, 0, 64, 0, OUT_BUF, 0
    sep #$20
    .a8
    lda #$80
    pha
    plb
    rec_stamp 1

    ; Held-out P1 (128x96):
    ldx #$0000
@ld_p1:
    lda f:ROM_INIT_META+$100,x
    sta a:VECTOR,x
    inx
    cpx #96
    bne @ld_p1
    stz a:VECTOR+96
    rec_stamp 2
    rep #$20
    .a16
    lda #96
    sta z:LIMIT
    jsr build_t3_tables
    bcc :+
    jmp fail_bias
:
    sep #$20
    .a8
    lda #(WB_BASE + 17)
    pha
    plb
    t3_project_rows 32, 160, 0, 128, 0, $2000, 1
    sep #$20
    .a8
    lda #$80
    pha
    plb
    rec_stamp 3

    ; Held-out P2 (192x192):
    ldx #$0000
@ld_p2:
    lda f:ROM_INIT_META+$200,x
    sta a:VECTOR,x
    inx
    cpx #192
    bne @ld_p2
    stz a:VECTOR+192
    rec_stamp 4
    rep #$20
    .a16
    lda #192
    sta z:LIMIT
    jsr build_t3_tables
    bcc :+
    jmp fail_bias
:
    sep #$20
    .a8
    lda #(WB_BASE + 18)
    pha
    plb
    t3_project_rows 64, 128, 0, 192, 0, $2400, 1
    sep #$20
    .a8
    lda #$80
    pha
    plb
    rec_stamp 5
.endif

    ; ------------------------------------------------------------------------
    ; Variant 7: Optional static-scale int8 attention head (64 keys x 16 lanes).
    ; ------------------------------------------------------------------------
.if ::REC_MODE = 7
    ldx #$0000
@ld_q:
    lda f:ROM_INIT_META,x
    sta a:ATTN_SCR,x
    inx
    cpx #16
    bne @ld_q
    ldx #$0000
@ld_kv:
    lda f:ROM_INIT_META+$20,x
    sta f:$7e2000,x
    inx
    cpx #2048
    bne @ld_kv
    rec_stamp 0
    rep #$20
    .a16
    stz z:TMP3
    jsr run_static_attention_64x16
    sep #$20
    .a8
    rec_stamp 1
.endif

    ; Verify stack canary intact before marking done.
    rep #$20
    .a16
    lda a:STACK_CANARY
    cmp #$ac35
    beq @canary_ok
    sep #$20
    .a8
    lda #$02
    sta a:FAULT
    bra @mark_done
@canary_ok:
    sep #$20
    .a8
@mark_done:
    lda #$01
    sta a:DONE
@halt:
    bra @halt

fail_bias:
    sep #$20
    .a8
    lda #$01
    sta a:FAULT
    lda #$01
    sta a:DONE
@halt_f:
    bra @halt_f

cancelled_exit:
    sep #$20
    .a8
    lda #$02
    sta a:DONE
@halt_c:
    bra @halt_c
.endproc

marker:
    .byte "TOKENS4SNES-RECURRENT", 0

.segment "HEADER"
    .byte "T4S RECURRENT BENCH  "
    .byte $31, $02, $0c, $05, $01, $00, $00
    .word $0000, $0000

.segment "VECTORS"
    .word $0000, $0000
    .word rti_stub, rti_stub, rti_stub, nmi_handler
    .word $0000, rti_stub
    .word $0000, $0000
    .word rti_stub, $0000, rti_stub, rti_stub
    .word reset, rti_stub
