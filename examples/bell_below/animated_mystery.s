; Animated SNES Mystery Scene (#286): rain parallax, 6-cel small-region bell rope,
; and 16-field layered transition running concurrently with sliced native 65816
; witness-juxtaposition inference (#222), #147 epoch-gated cancel/staging isolation,
; and unbroken SPC700 bell_motif.spcasm continuity.
;
; Original 65816 assembly. Plain 32 KiB SlowROM LoROM ($20) + 8 KiB battery SRAM ($70:0000).
; Mode-7 / D3 safe: zero writes to $210D-$210E or $211B-$2120 during animation/NMI.
;
; Controls (pad only):
;   A      : Inspect active site (0=Bram/Tower->KEY, 1=Ines/Registry->LEDGER, 2=Plaque->BELL)
;   UP/DN  : Switch site + trigger 16-field layered transition (when motion ON) + #147 cancel
;   X      : Toggle W_MOTION_OFF (0=animated rain/rope/transition, 1=static baseline)
;   SELECT : Toggle W_MODEL_OFF (0=sliced 65816 JuxtModel ON, 1=instant authored fallback)
;   START  : Start sliced 4-field witness juxtaposition inference (requires KEY+LEDGER)
;   L      : Trigger SPC700 bell motif ($01) for continuity check
;   B      : Immediate #147 cancel pending inference (0 stale leaks) + mute SPC700 bell ($00)
;   R      : Commit verified "AM01" CRC-16 battery SRAM save ($70:0000..$70:000F)

.p816
.smart
.include "hw.inc"
.include "ppu_init.inc"

RDNMI        = $4210
HVBJOY       = $4212
JOY1L        = $4218
STAT78       = $213f
SRAM_ANIM    = $700000

; Direct page ($20..$5F, D=$0000)
DP_LAST_PAD  = $20          ; u16
DP_EDGE      = $22          ; u16
DP_EPOCH_APU = $24          ; u8  SPC700 port 0 handshake counter
DP_TMP0      = $26          ; u16
DP_TMP1      = $28          ; u16
DP_TMP2      = $2a          ; u16
DP_PAL_ATTR  = $2c          ; u16
DP_CRC       = $2e          ; u16
DP_MUL_A     = $30          ; i8
DP_MUL_B     = $31          ; i8
DP_ACC       = $32          ; i16
DP_BEST      = $34          ; i16
DP_SECOND    = $36          ; i16
DP_BEST_CLS  = $38          ; u8
DP_CLS       = $39          ; u8
DP_LOOP_I    = $3a          ; u16

; WRAM diagnostic & runtime state ($0010, $01B0, $0200..$03FF)
W_DONE_CPU       = $0010    ; u8  = 1 when cpu.rs headless bench finishes
W_CPU_FAST_FLAG  = $000e    ; u8  = 1 set by cpu::Cpu RunOptions{fast: true}
W_CANARY         = $01b0    ; u16 = $AC35
W_NMI_CNT        = $01b2    ; u16 NMI counter
W_Y_SAVE         = $01b4    ; u16 saved Y inside crc16_fold
W_X_SAVE         = $01b6    ; u16 saved X inside score_one_class
W_Y2_SAVE        = $01b8    ; u16 saved Y inside score_one_class
W_CNT_SAVE       = $01ba    ; u16 saved X loop counter in run_cpu_bench

W_READY          = $0200    ; u8  = 1 when booted
W_LOCATION       = $0201    ; u8  = 0=Bram/Tower, 1=Ines/Registry, 2=Plaque
W_MOTION_OFF     = $0202    ; u8  = 0=animated ON, 1=static baseline OFF
W_MODEL_OFF      = $0203    ; u8  = 0=65816 JuxtModel ON, 1=authored fallback
W_CLUES          = $0204    ; u8  = bit0=KEY, bit1=LEDGER, bit2=BELL, bit3=JUXT_COMMITTED
W_ANIM_TICK      = $0205    ; u8  = 0..239 (4.0 s loop at 60 Hz)
W_RAIN_X         = $0206    ; u8  = BG2HOFS rain horizontal scroll
W_RAIN_Y         = $0207    ; u8  = BG2VOFS rain vertical scroll
W_ROPE_CEL       = $0208    ; u8  = 0..5 bell rope sway cel
W_PAL_PHASE      = $0209    ; u8  = 0..3 rain/lantern CGRAM shimmer step
W_TRANS_REM      = $020a    ; u8  = 0..16 layered transition remaining fields
W_ROPE_DIRTY     = $020b    ; u8  = 1 when 8-byte BG1 rope delta pending
W_PAL_DIRTY      = $020c    ; u8  = 1=shimmer(4B), 2=transition(16B)
W_HUD_DIRTY      = $020d    ; u8  = 1 when BG3 text DMA pending
W_BELL_MOTIF     = $020e    ; u8  = last bell motif sent (0..3)
W_SRAM_OK        = $020f    ; u8  = 1 if valid AM01 SRAM loaded

; #147 Epoch-gated sliced inference & cancel isolation state
W_INF_PENDING    = $0210    ; u8  = 1 while 4-field sliced inference active
W_INF_STEP       = $0211    ; u8  = 0..3 current class row
W_INF_EPOCH      = $0212    ; u8  = monotonic turn epoch (incremented on start/cancel/switch)
W_STAGED_EPOCH   = $0213    ; u8  = epoch captured when inference started
W_STAGED_VALID   = $0214    ; u8  = 1 only while staging matches W_INF_EPOCH
W_COMMIT_LOG_LEN = $0215    ; u8  = count of committed witness replies
W_CANCEL_CNT     = $0216    ; u8  = count of #147 mid-inference cancels / scene switches
W_STALE_LEAKS    = $0217    ; u8  = MUST stay 0 (incremented only if stale commit attempted)
W_JUXT_CLASS     = $0218    ; u8  = committed class (0..3)
W_USED_MODEL     = $0219    ; u8  = 1 if committed reply came from 65816 model
W_JUXT_SCORE     = $021a    ; i16 = committed top score
W_JUXT_MARG      = $021c    ; i16 = committed top1 - top2 margin
W_INF_LATENCY    = $021e    ; u8  = fields elapsed from submit to commit (expect 4)
W_ENDING         = $021f    ; u8  = 0=open, 1=RESTORE MARTA

; Accounting & telemetry counters
W_DMA_BYTES_CUR  = $0220    ; u16 = bytes scheduled in current VBlank
W_DMA_BYTES_MAX  = $0222    ; u16 = peak bytes scheduled in any VBlank
W_VBLANK_OVR     = $0224    ; u16 = count of VBlank DMA cap overruns (expect 0)
W_ANIM_UPDATES   = $0226    ; u16 = count of animated VBlank update fields
W_ROPE_UPDATES   = $0228    ; u16 = count of 8-byte bell-rope cel swaps
W_APU_CMDS       = $022a    ; u16 = SPC700 commands sent
W_APU_ACKS       = $022c    ; u16 = SPC700 handshakes acknowledged
W_APU_MAX_WAIT   = $022e    ; u16 = worst-case poll loops waiting for SPC700 ack
W_HV_START       = $0230    ; u16 = OPVCT before VBlank PPU write
W_HV_END         = $0232    ; u16 = OPVCT after VBlank PPU write
W_HV_MAX_LINES   = $0234    ; u16 = worst observed VBlank scanline span
W_ANIM_TRACE_CRC = $0236    ; u16 = CRC-16 over 240-field animation trace (4 B/field)
W_ROPE_CEL_MASK  = $0238    ; u8  = bitmask of visited bell-rope cels 0..5 (expect $3F)
W_BENCH_RAN      = $0239    ; u8  = 1 when cpu.rs headless self-test ran

; Working feature vector, private staged scores, mirrors, and SRAM buffer
W_FEATURES       = $0240    ; 8 B i8 feature vector
W_STAGED_SCORES  = $0248    ; 4 x i16 = 8 B private staged scores (never visible until commit)
W_BG1_ROPE_MIR   = $0250    ; 8 B mirror of the 4 BG1 bell-rope tilemap words (col 15, rows 7..10)
W_SRAM_BUF       = $0258    ; 16 B AM01 battery SRAM record buffer
W_REPLY_BUF      = $0268    ; 24 B active committed witness reply string

; Static vs Animated parity receipt blocks (written by run_cpu_bench for T0/T2 verification)
; Layout of each 16-byte block:
;   +0: bram_cls (u8), +1: ines_cls (u8),
;   +2..3: bram_score (i16), +4..5: bram_marg (i16),
;   +6..7: ines_score (i16), +8..9: ines_marg (i16),
;   +10..11: dma_max (u16), +12..13: anim_updates (u16), +14..15: commit_log_len/latency (2 B)
W_STATIC_REC     = $0280    ; 16 B static (W_MOTION_OFF=1) receipt
W_ANIM_REC       = $0290    ; 16 B animated (W_MOTION_OFF=0) receipt
W_REOPEN_REC     = $02a0    ; 8 B post-power-cycle SRAM reopen check (ok, clues, ending, pending, leaks, pad)

W_BG3_MAP        = $1000    ; 2 KiB BG3 tilemap mirror

CANARY_VAL       = $ac35
MARGIN_MIN       = 8
DMA_BUDGET_CAP   = 2048     ; Strict per-field VBlank byte cap (16,384 mc << 49,104 mc safe VBlank)
ANIM_LOOP_LEN    = 240      ; 4.0 s loop at 60 Hz NTSC

.segment "CODE"

.proc rti_stub
    rti
.endproc

.proc nmi_handler
    php
    rep #$20
    .a16
    pha
    phb
    sep #$20
    .a8
    lda #$00
    pha
    plb
    lda a:RDNMI
    rep #$20
    .a16
    inc a:W_NMI_CNT
    plb
    pla
    plp
    rti
.endproc

; CRC-16/CCITT-FALSE fold one byte in A (A8/I16) into DP_CRC. Preserves X and Y.
.proc crc16_fold
    .a8
    .i16
    eor z:DP_CRC+1
    sta z:DP_CRC+1
    sty a:W_Y_SAVE
    ldy #8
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
    dey
    bne @bit
    ldy a:W_Y_SAVE
    rts
.endproc

; CRC-16/CCITT-FALSE over WRAM [X .. X+Y) -> DP_CRC.
.proc crc16_wram
    .a8
    .i16
    rep #$20
    .a16
    lda #$ffff
    sta z:DP_CRC
    sep #$20
    .a8
@lp:
    cpy #0
    beq @dn
    lda a:0,x
    jsr crc16_fold
    inx
    dey
    bra @lp
@dn:
    rts
.endproc

; Latch vertical scanline counter OPVCT into DP_TMP0 (A8/I16).
.proc latch_vct
    .a8
    .i16
    lda a:STAT78
    lda a:SLHV
    lda a:OPVCT
    sta z:DP_TMP0
    lda a:OPVCT
    and #$01
    sta z:DP_TMP0+1
    rts
.endproc

; Wait for SPC700 IPL ($2140=$AA, $2141=$BB) with bounded timeout.
; Returns Carry SET if real SPC700 IPL responded, Carry CLEAR on timeout (cpu.rs).
.proc probe_spc_ipl
    .a8
    .i16
    ldx #$2000
@lp:
    lda a:$2140
    cmp #$aa
    bne @dec
    lda a:$2141
    cmp #$bb
    beq @found
@dec:
    dex
    bne @lp
    clc
    rts
@found:
    sec
    rts
.endproc

; Upload 281-byte bell_motif.spcasm driver + DIR $0300 + bronze bell BRR $0310 -> ARAM $0200.
.proc upload_spc
    .a8
    .i16
    lda #$00
    sta a:$2142
    lda #$02
    sta a:$2143
    lda #$01
    sta a:$2141
    lda #$cc
    sta a:$2140
@wait_k:
    cmp a:$2140
    bne @wait_k

    ldx #0
    stz z:DP_TMP0
@tx:
    cpx #281
    bcs @tx_done
    lda f:apu_data,x
    sta a:$2141
    lda z:DP_TMP0
    sta a:$2140
@wb:
    cmp a:$2140
    bne @wb
    inc z:DP_TMP0
    inx
    bra @tx

@tx_done:
    lda #$00
    sta a:$2142
    lda #$02
    sta a:$2143
    stz a:$2141
    lda z:DP_TMP0
    clc
    adc #$02
    bne @nz
    inc a
@nz:
    sta a:$2140
@wboot:
    lda a:$2143
    cmp #$a5
    bne @wboot
    lda a:$2140
    sta z:DP_EPOCH_APU
    rts
.endproc

; Send bell motif event A (0=mute, 1=open, 2=dawn, 3=seal) to SPC700 and record ack latency.
.proc send_bell
    .a8
    .i16
    sta a:W_BELL_MOTIF
    sta a:$2141
    rep #$20
    .a16
    inc a:W_APU_CMDS
    sep #$20
    .a8
    lda z:DP_EPOCH_APU
    inc a
    bne @nz
    inc a
@nz:
    sta z:DP_EPOCH_APU
    sta a:$2140
    ldy #0
@wack:
    iny
    cpy #$1000
    bcs @out
    cmp a:$2140
    bne @wack
    rep #$20
    .a16
    inc a:W_APU_ACKS
    tya
    cmp a:W_APU_MAX_WAIT
    bcc @no_max
    sta a:W_APU_MAX_WAIT
@no_max:
    sep #$20
    .a8
@out:
    rts
.endproc

; Wait for next VBlank and edge-detect Port 1 joypad.
.proc poll_frame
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
    rep #$20
    .a16
    lda z:DP_LAST_PAD
    eor #$ffff
    and a:JOY1L
    sta z:DP_EDGE
    lda a:JOY1L
    sta z:DP_LAST_PAD
    sep #$20
    .a8
    rts
.endproc

; Mode-7-safe signed 8x8 -> signed 16-bit multiply: DP_MUL_A * DP_MUL_B -> DP_TMP0 (i16).
.proc mul_s8_s8
    .a8
    .i16
    stz z:DP_TMP1
    lda z:DP_MUL_A
    bpl @pa
    eor #$ff
    inc a
    sta z:DP_MUL_A
    inc z:DP_TMP1
@pa:
    lda z:DP_MUL_B
    bpl @pb
    eor #$ff
    inc a
    sta z:DP_MUL_B
    inc z:DP_TMP1
@pb:
    rep #$20
    .a16
    stz z:DP_TMP0
    lda z:DP_MUL_B
    and #$00ff
    sta z:DP_TMP2
    sep #$20
    .a8
    ldx #8
@lp:
    lda z:DP_MUL_A
    lsr a
    sta z:DP_MUL_A
    bcc @skip
    rep #$20
    .a16
    lda z:DP_TMP0
    clc
    adc z:DP_TMP2
    sta z:DP_TMP0
    sep #$20
    .a8
@skip:
    rep #$20
    .a16
    lda z:DP_TMP2
    asl a
    sta z:DP_TMP2
    sep #$20
    .a8
    dex
    bne @lp
    lda z:DP_TMP1
    and #$01
    beq @done
    rep #$20
    .a16
    lda #0
    sec
    sbc z:DP_TMP0
    sta z:DP_TMP0
    sep #$20
    .a8
@done:
    rts
.endproc

; Compute one class row C (0..3 in DP_CLS) of the 4x8 JuxtModel into W_STAGED_SCORES[C].
; Mode-7 safe: zero writes to $211B-$2120 or $4202-$4206.
.proc score_one_class
    .a8
    .i16
    ; base = DP_CLS * 10
    lda z:DP_CLS
    asl a                   ; *2
    sta z:DP_TMP1
    asl a                   ; *4
    asl a                   ; *8
    clc
    adc z:DP_TMP1           ; *10
    rep #$20
    .a16
    and #$00ff
    tax                     ; X = offset into model_tbl
    lda a:model_tbl+8,x     ; i16 bias
    sta z:DP_ACC
    sep #$20
    .a8
    ldy #0
@flp:
    lda a:model_tbl,x
    sta z:DP_MUL_A
    lda a:W_FEATURES,y
    sta z:DP_MUL_B
    stx a:W_X_SAVE
    sty a:W_Y2_SAVE
    jsr mul_s8_s8
    ldy a:W_Y2_SAVE
    ldx a:W_X_SAVE
    rep #$20
    .a16
    lda z:DP_ACC
    clc
    adc z:DP_TMP0
    sta z:DP_ACC
    sep #$20
    .a8
    inx
    iny
    cpy #8
    bne @flp

    ; Store staged score into W_STAGED_SCORES[DP_CLS * 2]
    lda z:DP_CLS
    asl a
    rep #$20
    .a16
    and #$0006
    tax
    lda z:DP_ACC
    sta a:W_STAGED_SCORES,x
    sep #$20
    .a8
    rts
.endproc

; Finalize 4 staged class scores into W_JUXT_CLASS, W_JUXT_SCORE, W_JUXT_MARG.
.proc finalize_staged_scores
    .a8
    .i16
    rep #$20
    .a16
    lda #$8000
    sta z:DP_BEST
    sta z:DP_SECOND
    sep #$20
    .a8
    stz z:DP_BEST_CLS
    ldx #0
    stz z:DP_CLS
@lp:
    rep #$20
    .a16
    lda a:W_STAGED_SCORES,x
    sec
    sbc z:DP_BEST
    bvc @nv1
    eor #$8000
@nv1:
    bmi @not_best
    beq @not_best
    lda z:DP_BEST
    sta z:DP_SECOND
    lda a:W_STAGED_SCORES,x
    sta z:DP_BEST
    sep #$20
    .a8
    lda z:DP_CLS
    sta z:DP_BEST_CLS
    bra @next
@not_best:
    .a16
    lda a:W_STAGED_SCORES,x
    sec
    sbc z:DP_SECOND
    bvc @nv2
    eor #$8000
@nv2:
    bmi @next8
    beq @next8
    lda a:W_STAGED_SCORES,x
    sta z:DP_SECOND
@next8:
    sep #$20
    .a8
@next:
    .a8
    inx
    inx
    inc z:DP_CLS
    lda z:DP_CLS
    cmp #4
    bne @lp

    rep #$20
    .a16
    lda z:DP_BEST
    sta a:W_JUXT_SCORE
    sec
    sbc z:DP_SECOND
    sta a:W_JUXT_MARG
    cmp #MARGIN_MIN
    sep #$20
    .a8
    bcc @fallback
    lda #1
    sta a:W_USED_MODEL
    lda z:DP_BEST_CLS
    sta a:W_JUXT_CLASS
    rts
@fallback:
    stz a:W_USED_MODEL
    lda #3
    sta a:W_JUXT_CLASS
    rts
.endproc

; Copy null-terminated string at X into W_REPLY_BUF (up to 23 chars + NUL) and mark HUD dirty.
.proc set_reply
    .a8
    .i16
    ldy #0
@cp:
    lda a:0,x
    sta a:W_REPLY_BUF,y
    beq @dn
    inx
    iny
    cpy #23
    bne @cp
    lda #0
    sta a:W_REPLY_BUF,y
@dn:
    lda #1
    sta a:W_HUD_DIRTY
    rts
.endproc

; #147 Epoch-gated cancel: immediately invalidates any in-flight sliced inference
; with zero writes to W_COMMIT_LOG_LEN or W_REPLY_BUF.
.proc cancel_inference
    .a8
    .i16
    lda a:W_INF_PENDING
    beq @done
    inc a:W_INF_EPOCH
    bne @nz
    inc a:W_INF_EPOCH
@nz:
    stz a:W_INF_PENDING
    stz a:W_INF_STEP
    stz a:W_STAGED_VALID
    inc a:W_CANCEL_CNT
@done:
    rts
.endproc

; Start a 4-field sliced juxtaposition inference (or instant authored fallback when W_MODEL_OFF=1).
; Caller populates W_FEATURES[0..8].
.proc start_inference
    .a8
    .i16
    ; Cancel any prior pending work cleanly before starting new epoch.
    jsr cancel_inference
    lda a:W_MODEL_OFF
    bne @authored_immediate
    inc a:W_INF_EPOCH
    bne @nz
    inc a:W_INF_EPOCH
@nz:
    lda a:W_INF_EPOCH
    sta a:W_STAGED_EPOCH
    lda #1
    sta a:W_INF_PENDING
    sta a:W_STAGED_VALID
    stz a:W_INF_STEP
    stz a:W_INF_LATENCY
    rts
@authored_immediate:
    stz a:W_USED_MODEL
    lda #3
    sta a:W_JUXT_CLASS
    stz a:W_INF_LATENCY
    inc a:W_COMMIT_LOG_LEN
    lda a:W_CLUES
    ora #$08
    sta a:W_CLUES
    ldx #str_juxt_fb & $ffff
    jsr set_reply
    rts
.endproc

; Advance one field of sliced 65816 witness inference (1 class row per field = 4 fields total).
; Strictly epoch-gated: refuses commit if W_STAGED_EPOCH != W_INF_EPOCH or W_STAGED_VALID == 0.
.proc step_inference_slice
    .a8
    .i16
    lda a:W_INF_PENDING
    beq @ret
    lda a:W_STAGED_VALID
    beq @stale_abort
    lda a:W_STAGED_EPOCH
    cmp a:W_INF_EPOCH
    bne @stale_abort

    lda a:W_INF_STEP
    sta z:DP_CLS
    jsr score_one_class
    inc a:W_INF_LATENCY
    inc a:W_INF_STEP
    lda a:W_INF_STEP
    cmp #4
    bcc @ret

    ; Re-verify epoch immediately before commit (#147 guard).
    lda a:W_STAGED_VALID
    beq @stale_abort
    lda a:W_STAGED_EPOCH
    cmp a:W_INF_EPOCH
    bne @stale_abort

    stz a:W_INF_PENDING
    stz a:W_STAGED_VALID
    jsr finalize_staged_scores
    inc a:W_COMMIT_LOG_LEN
    lda a:W_CLUES
    ora #$08
    sta a:W_CLUES
    lda a:W_JUXT_CLASS
    cmp #1
    beq @r_conf
    cmp #2
    beq @r_reg
    ldx #str_juxt_fb & $ffff
    jsr set_reply
    rts
@r_conf:
    ldx #str_juxt_conf & $ffff
    jsr set_reply
    rts
@r_reg:
    ldx #str_juxt_reg & $ffff
    jsr set_reply
    rts
@stale_abort:
    stz a:W_INF_PENDING
    stz a:W_STAGED_VALID
    inc a:W_STALE_LEAKS
@ret:
    rts
.endproc

; Populate the 4-word (8-byte) BG1 bell-rope mirror for cel A (0..5) into W_BG1_ROPE_MIR.
.proc fill_rope_mirror
    .a8
    .i16
    ; cel_tile = 7 + cel (tiles 7..12 are the 6 discrete bell-rope sway cels)
    clc
    adc #7
    rep #$20
    .a16
    and #$00ff
    sta a:W_BG1_ROPE_MIR+0
    sta a:W_BG1_ROPE_MIR+2
    sta a:W_BG1_ROPE_MIR+4
    sta a:W_BG1_ROPE_MIR+6
    sep #$20
    .a8
    rts
.endproc

; Advance one field of the 240-field (4.0 s) small-region mystery animation scheduler.
; Updates rain BG2 scroll, palette shimmer, 6-cel 8-byte bell-rope delta, and 16-field
; layered transition, plus tracks exact VBlank DMA bytes and budget cap.
.proc step_animation
    .a8
    .i16
    rep #$20
    .a16
    stz a:W_DMA_BYTES_CUR
    sep #$20
    .a8
    stz a:W_ROPE_DIRTY
    stz a:W_PAL_DIRTY

    lda a:W_MOTION_OFF
    beq @animated
    ; Static baseline (W_MOTION_OFF = 1): zero animation motion, zero animation DMA.
    stz a:W_RAIN_X
    lda #$ff
    sta a:W_RAIN_Y
    stz a:W_ROPE_CEL
    stz a:W_PAL_PHASE
    stz a:W_TRANS_REM
    rts

@animated:
    rep #$20
    .a16
    inc a:W_ANIM_UPDATES
    sep #$20
    .a8

    ; 1. Rain BG2 scroll (0 DMA bytes, Mode-7/D3-safe $210F/$2110):
    ;    W_RAIN_X = (tick >> 1) + W_TRANS_REM
    ;    W_RAIN_Y = (0 - (tick << 1)) & $FF
    lda a:W_ANIM_TICK
    lsr a
    clc
    adc a:W_TRANS_REM
    sta a:W_RAIN_X

    lda a:W_ANIM_TICK
    asl a
    eor #$ff
    inc a
    sta a:W_RAIN_Y

    ; 2. Bell rope small-region delta (6-cel sway cycle, cel = (tick >> 3) % 6):
    lda a:W_ANIM_TICK
    lsr a
    lsr a
    lsr a
@mod6:
    cmp #6
    bcc @got_cel
    sec
    sbc #6
    bra @mod6
@got_cel:
    sta z:DP_TMP0
    ; Record visited cel bit in W_ROPE_CEL_MASK (zero high byte of C before TAX!)
    rep #$20
    .a16
    and #$00ff
    tax
    sep #$20
    .a8
    lda a:bit_mask_6,x
    ora a:W_ROPE_CEL_MASK
    sta a:W_ROPE_CEL_MASK

    lda z:DP_TMP0
    cmp a:W_ROPE_CEL
    beq @chk_pal
    sta a:W_ROPE_CEL
    jsr fill_rope_mirror
    lda #1
    sta a:W_ROPE_DIRTY
    rep #$20
    .a16
    inc a:W_ROPE_UPDATES
    lda a:W_DMA_BYTES_CUR
    clc
    adc #8                  ; 4 BG1 nametable words = 8 bytes!
    sta a:W_DMA_BYTES_CUR
    sep #$20
    .a8

@chk_pal:
    ; 3. Layered transition (16 fields -> 16 B CGRAM ramp) OR rain/lantern shimmer (every 4 fields -> 4 B)
    lda a:W_TRANS_REM
    beq @shimmer
    dec a:W_TRANS_REM
    lda #2
    sta a:W_PAL_DIRTY
    rep #$20
    .a16
    lda a:W_DMA_BYTES_CUR
    clc
    adc #16                 ; 8 CGRAM colors = 16 bytes
    sta a:W_DMA_BYTES_CUR
    sep #$20
    .a8
    bra @adv_tick

@shimmer:
    lda a:W_ANIM_TICK
    and #$03
    bne @adv_tick
    lda a:W_ANIM_TICK
    lsr a
    lsr a
    and #$03
    sta a:W_PAL_PHASE
    lda #1
    sta a:W_PAL_DIRTY
    rep #$20
    .a16
    lda a:W_DMA_BYTES_CUR
    clc
    adc #4                  ; 2 CGRAM shimmer colors = 4 bytes
    sta a:W_DMA_BYTES_CUR
    sep #$20
    .a8

@adv_tick:
    ; Advance 240-field tick (0..239)
    lda a:W_ANIM_TICK
    inc a
    cmp #ANIM_LOOP_LEN
    bcc @st_tick
    lda #0
@st_tick:
    sta a:W_ANIM_TICK

    ; Update peak VBlank DMA counter and check strict DMA_BUDGET_CAP!
    rep #$20
    .a16
    lda a:W_DMA_BYTES_CUR
    cmp a:W_DMA_BYTES_MAX
    bcc @chk_cap
    sta a:W_DMA_BYTES_MAX
@chk_cap:
    cmp #DMA_BUDGET_CAP+1
    bcc @ok_cap
    inc a:W_VBLANK_OVR
@ok_cap:
    sep #$20
    .a8
    rts
.endproc

; Save 16-byte AM01 battery SRAM record ($70:0000..$70:000F) with CRC-16/CCITT-FALSE.
; Never persists uncommitted pending inference state (#147 / #286).
; Layout: [0..3]="AM01", [4]=W_CLUES, [5]=W_ENDING, [6]=W_MOTION_OFF, [7]=W_MODEL_OFF,
;         [8]=W_COMMIT_LOG_LEN, [9]=W_JUXT_CLASS, [10..11]=W_JUXT_SCORE, [12..13]=0, [14..15]=CRC16.
.proc save_sram_anim
    .a8
    .i16
    lda #'A'
    sta a:W_SRAM_BUF+0
    lda #'M'
    sta a:W_SRAM_BUF+1
    lda #'0'
    sta a:W_SRAM_BUF+2
    lda #'1'
    sta a:W_SRAM_BUF+3
    lda a:W_CLUES
    sta a:W_SRAM_BUF+4
    lda a:W_ENDING
    sta a:W_SRAM_BUF+5
    lda a:W_MOTION_OFF
    sta a:W_SRAM_BUF+6
    lda a:W_MODEL_OFF
    sta a:W_SRAM_BUF+7
    lda a:W_COMMIT_LOG_LEN
    sta a:W_SRAM_BUF+8
    lda a:W_JUXT_CLASS
    sta a:W_SRAM_BUF+9
    rep #$20
    .a16
    lda a:W_JUXT_SCORE
    sta a:W_SRAM_BUF+10
    stz a:W_SRAM_BUF+12
    sep #$20
    .a8
    ldx #W_SRAM_BUF
    ldy #14
    jsr crc16_wram
    rep #$20
    .a16
    lda z:DP_CRC
    sta a:W_SRAM_BUF+14
    sep #$20
    .a8
    ldx #0
@wr:
    lda a:W_SRAM_BUF,x
    sta f:SRAM_ANIM,x
    inx
    cpx #16
    bne @wr
    rts
.endproc

; Load and verify 16-byte AM01 battery SRAM record from $70:0000..$70:000F.
; Sets W_SRAM_OK=1 and restores committed state on valid magic+CRC; leaves defaults on bad SRAM.
.proc load_sram_anim
    .a8
    .i16
    stz a:W_SRAM_OK
    ldx #0
@rd:
    lda f:SRAM_ANIM,x
    sta a:W_SRAM_BUF,x
    inx
    cpx #16
    bne @rd
    lda a:W_SRAM_BUF+0
    cmp #'A'
    bne @bad
    lda a:W_SRAM_BUF+1
    cmp #'M'
    bne @bad
    lda a:W_SRAM_BUF+2
    cmp #'0'
    bne @bad
    lda a:W_SRAM_BUF+3
    cmp #'1'
    bne @bad
    ldx #W_SRAM_BUF
    ldy #14
    jsr crc16_wram
    rep #$20
    .a16
    lda a:W_SRAM_BUF+14
    cmp z:DP_CRC
    sep #$20
    .a8
    bne @bad
    lda a:W_SRAM_BUF+4
    sta a:W_CLUES
    lda a:W_SRAM_BUF+5
    sta a:W_ENDING
    lda a:W_SRAM_BUF+6
    sta a:W_MOTION_OFF
    lda a:W_SRAM_BUF+7
    sta a:W_MODEL_OFF
    lda a:W_SRAM_BUF+8
    sta a:W_COMMIT_LOG_LEN
    lda a:W_SRAM_BUF+9
    sta a:W_JUXT_CLASS
    rep #$20
    .a16
    lda a:W_SRAM_BUF+10
    sta a:W_JUXT_SCORE
    sep #$20
    .a8
    ; Never restore uncommitted pending inference state on reopen.
    stz a:W_INF_PENDING
    stz a:W_STAGED_VALID
    lda #1
    sta a:W_SRAM_OK
@bad:
    rts
.endproc

; Populate standard Bram [1,0,1,1,0,1,0,1] or Ines [0,1,1,1,0,1,0,1] features based on W_LOCATION.
.proc fill_witness_features
    .a8
    .i16
    ldx #0
@clr:
    stz a:W_FEATURES,x
    inx
    cpx #8
    bne @clr
    lda a:W_LOCATION
    bne @chk_ines
    lda #1
    sta a:W_FEATURES+0      ; is_bram
    bra @objs
@chk_ines:
    cmp #1
    bne @plaque
    lda #1
    sta a:W_FEATURES+1      ; is_ines
@objs:
    lda #1
    sta a:W_FEATURES+2      ; has_key
    sta a:W_FEATURES+3      ; has_ledger
    sta a:W_FEATURES+5      ; verb_show
    sta a:W_FEATURES+7      ; both_clues
    rts
@plaque:
    lda #1
    sta a:W_FEATURES+4      ; has_bell
    sta a:W_FEATURES+6      ; verb_ask/check
    sta a:W_FEATURES+7
    rts
.endproc

; ---------------------------------------------------------------------------
; Headless 65816 Self-Test Bench (executed on cpu::Cpu when opts.fast == true)
; ---------------------------------------------------------------------------
.proc run_cpu_bench
    .a8
    .i16
    lda #1
    sta a:W_BENCH_RAN

    ; === Pass A: Static baseline (W_MOTION_OFF = 1) ===
    lda #1
    sta a:W_MOTION_OFF
    stz a:W_MODEL_OFF
    lda #$07                ; all 3 clues discovered
    sta a:W_CLUES
    stz a:W_ANIM_TICK
    stz a:W_COMMIT_LOG_LEN
    stz a:W_CANCEL_CNT
    stz a:W_STALE_LEAKS
    rep #$20
    .a16
    stz a:W_DMA_BYTES_MAX
    stz a:W_ANIM_UPDATES
    stz a:W_VBLANK_OVR
    sep #$20
    .a8

    ; Static Bram inference (4 sliced fields)
    stz a:W_LOCATION
    jsr fill_witness_features
    jsr start_inference
    ldx #4
@sb_lp:
    stx a:W_CNT_SAVE
    jsr step_animation
    jsr step_inference_slice
    ldx a:W_CNT_SAVE
    dex
    bne @sb_lp
    lda a:W_JUXT_CLASS
    sta a:W_STATIC_REC+0
    rep #$20
    .a16
    lda a:W_JUXT_SCORE
    sta a:W_STATIC_REC+2
    lda a:W_JUXT_MARG
    sta a:W_STATIC_REC+4
    sep #$20
    .a8

    ; Static Ines inference (4 sliced fields)
    lda #1
    sta a:W_LOCATION
    jsr fill_witness_features
    jsr start_inference
    ldx #4
@si_lp:
    stx a:W_CNT_SAVE
    jsr step_animation
    jsr step_inference_slice
    ldx a:W_CNT_SAVE
    dex
    bne @si_lp
    lda a:W_JUXT_CLASS
    sta a:W_STATIC_REC+1
    rep #$20
    .a16
    lda a:W_JUXT_SCORE
    sta a:W_STATIC_REC+6
    lda a:W_JUXT_MARG
    sta a:W_STATIC_REC+8
    lda a:W_DMA_BYTES_MAX
    sta a:W_STATIC_REC+10
    lda a:W_ANIM_UPDATES
    sta a:W_STATIC_REC+12
    sep #$20
    .a8
    lda a:W_COMMIT_LOG_LEN
    sta a:W_STATIC_REC+14
    lda a:W_INF_LATENCY
    sta a:W_STATIC_REC+15

    ; === Pass B: Animated 240-field (4.0 s) loop (W_MOTION_OFF = 0) ===
    ; Exercises rain BG2 scroll, palette shimmer, 6-cel bell rope delta, 16-field layered
    ; transition, concurrent Bram & Ines sliced inference, and 2 #147 mid-inference cancels!
    stz a:W_MOTION_OFF
    stz a:W_MODEL_OFF
    stz a:W_ANIM_TICK
    stz a:W_ROPE_CEL
    stz a:W_PAL_PHASE
    stz a:W_TRANS_REM
    stz a:W_ROPE_CEL_MASK
    stz a:W_COMMIT_LOG_LEN
    stz a:W_CANCEL_CNT
    stz a:W_STALE_LEAKS
    lda #0
    jsr fill_rope_mirror
    rep #$20
    .a16
    stz a:W_DMA_BYTES_MAX
    stz a:W_ANIM_UPDATES
    stz a:W_ROPE_UPDATES
    stz a:W_VBLANK_OVR
    lda #$ffff
    sta a:W_ANIM_TRACE_CRC
    stz z:DP_LOOP_I
    sep #$20
    .a8

@anim_240:
    ; Field 20: start Bram inference DURING active rain + bell rope + 16-field transition!
    rep #$20
    .a16
    lda z:DP_LOOP_I
    cmp #20
    sep #$20
    .a8
    bne @chk_f60
    lda #16
    sta a:W_TRANS_REM       ; worst-case layered transition overlapping witness answer!
    stz a:W_LOCATION
    jsr fill_witness_features
    jsr start_inference
    bra @do_step

@chk_f60:
    ; Field 60: start inference, then B-cancel mid-flight on field 62 (after 2 of 4 slices)!
    rep #$20
    .a16
    lda z:DP_LOOP_I
    cmp #60
    sep #$20
    .a8
    bne @chk_f62
    stz a:W_LOCATION
    jsr fill_witness_features
    jsr start_inference
    bra @do_step

@chk_f62:
    rep #$20
    .a16
    lda z:DP_LOOP_I
    cmp #62
    sep #$20
    .a8
    bne @chk_f90
    jsr cancel_inference    ; #147 B-cancel #1: zero stale leaks!
    bra @do_step

@chk_f90:
    ; Field 90: start inference, then scene-switch cancel + 16-field transition on field 91!
    rep #$20
    .a16
    lda z:DP_LOOP_I
    cmp #90
    sep #$20
    .a8
    bne @chk_f91
    lda #1
    sta a:W_LOCATION
    jsr fill_witness_features
    jsr start_inference
    bra @do_step

@chk_f91:
    rep #$20
    .a16
    lda z:DP_LOOP_I
    cmp #91
    sep #$20
    .a8
    bne @chk_f120
    jsr cancel_inference    ; #147 scene-switch cancel #2: zero stale leaks!
    lda #16
    sta a:W_TRANS_REM
    bra @do_step

@chk_f120:
    ; Field 120: complete Ines inference during active rain + bell-rope swap!
    rep #$20
    .a16
    lda z:DP_LOOP_I
    cmp #120
    sep #$20
    .a8
    bne @do_step
    lda #1
    sta a:W_LOCATION
    jsr fill_witness_features
    jsr start_inference

@do_step:
    jsr step_animation
    jsr step_inference_slice

    ; Capture Bram result right after field 23 completes (4 fields: 20,21,22,23)
    rep #$20
    .a16
    lda z:DP_LOOP_I
    cmp #23
    sep #$20
    .a8
    bne @chk_cap_ines
    lda a:W_JUXT_CLASS
    sta a:W_ANIM_REC+0
    rep #$20
    .a16
    lda a:W_JUXT_SCORE
    sta a:W_ANIM_REC+2
    lda a:W_JUXT_MARG
    sta a:W_ANIM_REC+4
    sep #$20
    .a8

@chk_cap_ines:
    ; Capture Ines result right after field 123 completes (4 fields: 120,121,122,123)
    rep #$20
    .a16
    lda z:DP_LOOP_I
    cmp #123
    sep #$20
    .a8
    bne @fold_trace
    lda a:W_JUXT_CLASS
    sta a:W_ANIM_REC+1
    rep #$20
    .a16
    lda a:W_JUXT_SCORE
    sta a:W_ANIM_REC+6
    lda a:W_JUXT_MARG
    sta a:W_ANIM_REC+8
    sep #$20
    .a8

@fold_trace:
    ; Fold 4-byte animation state (W_RAIN_X, W_RAIN_Y, W_ROPE_CEL, W_PAL_PHASE | (W_TRANS_REM<<4))
    ; into W_ANIM_TRACE_CRC for bit-exact host reference verification!
    rep #$20
    .a16
    lda a:W_ANIM_TRACE_CRC
    sta z:DP_CRC
    sep #$20
    .a8
    lda a:W_RAIN_X
    jsr crc16_fold
    lda a:W_RAIN_Y
    jsr crc16_fold
    lda a:W_ROPE_CEL
    jsr crc16_fold
    lda a:W_TRANS_REM
    asl a
    asl a
    asl a
    asl a
    ora a:W_PAL_PHASE
    jsr crc16_fold
    rep #$20
    .a16
    lda z:DP_CRC
    sta a:W_ANIM_TRACE_CRC
    inc z:DP_LOOP_I
    lda z:DP_LOOP_I
    cmp #ANIM_LOOP_LEN
    sep #$20
    .a8
    bcs @anim_done
    jmp @anim_240

@anim_done:
    rep #$20
    .a16
    lda a:W_DMA_BYTES_MAX
    sta a:W_ANIM_REC+10
    lda a:W_ANIM_UPDATES
    sta a:W_ANIM_REC+12
    sep #$20
    .a8
    lda a:W_COMMIT_LOG_LEN
    sta a:W_ANIM_REC+14
    lda a:W_INF_LATENCY
    sta a:W_ANIM_REC+15

    ; === Pass C: Power-cycle / battery SRAM reopen check ===
    ; Start a pending inference, commit SRAM (must NOT persist pending!), wipe WRAM, reload!
    lda #1
    sta a:W_ENDING
    stz a:W_LOCATION
    jsr fill_witness_features
    jsr start_inference
    jsr step_inference_slice        ; pending at step 1/4
    jsr save_sram_anim              ; saves committed state only

    ; Simulate power-cycle: clear volatile state and reopen from battery SRAM!
    stz a:W_CLUES
    stz a:W_ENDING
    lda #1
    sta a:W_INF_PENDING
    sta a:W_STAGED_VALID
    jsr load_sram_anim

    lda a:W_SRAM_OK
    sta a:W_REOPEN_REC+0
    lda a:W_CLUES
    sta a:W_REOPEN_REC+1
    lda a:W_ENDING
    sta a:W_REOPEN_REC+2
    lda a:W_INF_PENDING
    sta a:W_REOPEN_REC+3
    lda a:W_STALE_LEAKS
    sta a:W_REOPEN_REC+4
    lda a:W_CANCEL_CNT
    sta a:W_REOPEN_REC+5

    lda #1
    sta a:W_READY
    sta a:W_DONE_CPU
@halt:
    bra @halt
.endproc

; ---------------------------------------------------------------------------
; Live PPU & BG3 HUD Routines (executed on Snes9x, Mesen-S, and hardware)
; ---------------------------------------------------------------------------

.proc map_ascii
    .a8
    .i16
    cmp #' '
    beq @sp
    cmp #'A'
    bcc @dig
    cmp #'Z'+1
    bcs @sp
    sec
    sbc #'A'-1
    rts
@dig:
    cmp #'0'
    bcc @sym
    cmp #'9'+1
    bcs @sym
    sec
    sbc #'0'-27
    rts
@sym:
    cmp #':'
    beq @col
    cmp #'-'
    beq @dsh
@sp:
    lda #0
    rts
@col:
    lda #37
    rts
@dsh:
    lda #38
    rts
.endproc

.proc draw_str
    .a8
    .i16
@lp:
    lda a:0,x
    beq @dn
    jsr map_ascii
    rep #$20
    .a16
    and #$00ff
    ora z:DP_PAL_ATTR
    sta a:W_BG3_MAP,y
    sep #$20
    .a8
    inx
    iny
    iny
    bra @lp
@dn:
    rts
.endproc

.proc render_hud
    .a8
    .i16
    rep #$20
    .a16
    ldx #0
@clr:
    stz a:W_BG3_MAP,x
    inx
    inx
    cpx #1792               ; rows 0..27 (28 rows x 64 B)
    bne @clr
    lda #$2000
    sta z:DP_PAL_ATTR
    sep #$20
    .a8

    ; Row 2: Header (ANIMATED vs STATIC)
    lda a:W_MOTION_OFF
    bne @h_stat
    ldx #str_hdr_anim & $ffff
    bra @h_draw
@h_stat:
    ldx #str_hdr_stat & $ffff
@h_draw:
    ldy #(2 * 32 + 2) * 2
    jsr draw_str

    ; Row 16: Location + Model state
    rep #$20
    .a16
    lda #$2400
    sta z:DP_PAL_ATTR
    sep #$20
    .a8
    lda a:W_LOCATION
    beq @l0
    cmp #1
    beq @l1
    ldx #str_loc_plaque & $ffff
    bra @l_draw
@l0:
    ldx #str_loc_bram & $ffff
    bra @l_draw
@l1:
    ldx #str_loc_ines & $ffff
@l_draw:
    ldy #(16 * 32 + 2) * 2
    jsr draw_str

    ; Row 18: Active committed witness reply
    rep #$20
    .a16
    lda #$2000
    sta z:DP_PAL_ATTR
    sep #$20
    .a8
    ldx #W_REPLY_BUF
    ldy #(18 * 32 + 2) * 2
    jsr draw_str

    ; Row 20: Clues notebook
    lda a:W_CLUES
    and #$07
    asl a
    rep #$20
    .a16
    and #$000e
    tax
    lda a:nb_clue_tbl,x
    tax
    sep #$20
    .a8
    ldy #(20 * 32 + 2) * 2
    jsr draw_str

    ; Row 22: Controls legend
    ldx #str_ctrl & $ffff
    ldy #(22 * 32 + 2) * 2
    jsr draw_str
    rts
.endproc

; Apply strictly bounded VBlank PPU updates and latch OPVCT start/end scanlines.
; Mode-7 / D3 safe: writes BG2HOFS/BG2VOFS ($210F/$2110), never $210D-$210E/$211B-$2120.
.proc apply_vblank_ppu
    .a8
    .i16
    jsr latch_vct
    rep #$20
    .a16
    lda z:DP_TMP0
    sta a:W_HV_START
    sep #$20
    .a8

    ; 1. Rain BG2 scroll ($210F/$2110, 0 DMA bytes)
    lda a:W_RAIN_X
    sta a:BG2HOFS
    stz a:BG2HOFS
    lda a:W_RAIN_Y
    sta a:BG2VOFS
    stz a:BG2VOFS

    ; 2. Small-region bell-rope delta (4 words = 8 B to BG1 col 15, rows 7..10)
    lda a:W_ROPE_DIRTY
    beq @chk_pal_v
    lda #$80
    sta a:VMAIN
    ldx #($1000 + 7 * 32 + 15)
    stx a:VMADD
    rep #$20
    .a16
    lda a:W_BG1_ROPE_MIR+0
    sta a:VMDATAL
    ldx #($1000 + 8 * 32 + 15)
    stx a:VMADD
    lda a:W_BG1_ROPE_MIR+2
    sta a:VMDATAL
    ldx #($1000 + 9 * 32 + 15)
    stx a:VMADD
    lda a:W_BG1_ROPE_MIR+4
    sta a:VMDATAL
    ldx #($1000 + 10 * 32 + 15)
    stx a:VMADD
    lda a:W_BG1_ROPE_MIR+6
    sta a:VMDATAL
    sep #$20
    .a8
    stz a:W_ROPE_DIRTY

@chk_pal_v:
    ; 3. Palette shimmer (4 B) or layered transition ramp (16 B)
    lda a:W_PAL_DIRTY
    beq @chk_hud_v
    cmp #2
    beq @do_trans_pal
    ; 2-color shimmer at CGRAM index 14 (4 B)
    lda #14
    sta a:CGADD
    lda a:W_PAL_PHASE
    asl a
    asl a
    rep #$20
    .a16
    and #$000c
    tax
    sep #$20
    .a8
    ldy #4
@sh_lp:
    lda a:pal_shimmer,x
    sta a:CGDATA
    inx
    dey
    bne @sh_lp
    bra @clr_pal_v

@do_trans_pal:
    ; 8-color layered dusk transition ramp at CGRAM index 8 (16 B)
    lda #8
    sta a:CGADD
    lda a:W_TRANS_REM
    and #$03
    asl a
    asl a
    asl a
    asl a
    rep #$20
    .a16
    and #$0030
    tax
    sep #$20
    .a8
    ldy #16
@tr_lp:
    lda a:pal_trans,x
    sta a:CGDATA
    inx
    dey
    bne @tr_lp
@clr_pal_v:
    stz a:W_PAL_DIRTY

@chk_hud_v:
    ; 4. Dirty BG3 text update (bounded DMA, <= 1,792 B)
    lda a:W_HUD_DIRTY
    beq @end_latch
    stz a:W_HUD_DIRTY
    lda #$80
    sta a:VMAIN
    ldx #$4000
    stx a:VMADD
    lda #$01
    sta a:$4300
    lda #$18
    sta a:$4301
    ldx #W_BG3_MAP
    stx a:$4302
    stz a:$4304
    ldx #1792
    stx a:$4305
    lda #$01
    sta a:$420b
    rep #$20
    .a16
    lda a:W_DMA_BYTES_CUR
    clc
    adc #1792
    sta a:W_DMA_BYTES_CUR
    cmp a:W_DMA_BYTES_MAX
    bcc @h_cap
    sta a:W_DMA_BYTES_MAX
@h_cap:
    cmp #DMA_BUDGET_CAP+1
    bcc @h_ok
    inc a:W_VBLANK_OVR
@h_ok:
    sep #$20
    .a8

@end_latch:
    jsr latch_vct
    rep #$20
    .a16
    lda z:DP_TMP0
    sta a:W_HV_END
    sec
    sbc a:W_HV_START
    bpl @pos_span
    clc
    adc #262
@pos_span:
    cmp a:W_HV_MAX_LINES
    bcc @done
    sta a:W_HV_MAX_LINES
@done:
    sep #$20
    .a8
    rts
.endproc

; ---------------------------------------------------------------------------
; Reset Entry Point
; ---------------------------------------------------------------------------
.proc reset
    sei
    clc
    xce
    cld
    rep #$10
    sep #$20
    .a8
    .i16
    ldx #$01ff
    txs
    lda #$00
    pha
    plb
    rep #$20
    .a16
    lda #$0000
    tcd
    sep #$20
    .a8

    ; Required PPU power-on hygiene before any display enable (sfc::preflight).
    lda #$80
    sta a:INIDISP
    stz a:NMITIMEN
    stz a:HDMAEN
    ppu_quiet

    ; Clear WRAM state ($0200..$03FF) and plant stack canary.
    rep #$20
    .a16
    lda #CANARY_VAL
    sta a:W_CANARY
    stz a:W_NMI_CNT
    ldx #0
@clr:
    stz a:$0200,x
    inx
    inx
    cpx #$0200
    bne @clr
    lda #$ffff
    sta z:DP_LAST_PAD
    sep #$20
    .a8

    ; Probe real SPC700 IPL ($AA/$BB). On cpu.rs (fast flag set, no SPC700 IPL),
    ; run the deterministic 240-field 65816 self-test harness directly!
    jsr probe_spc_ipl
    bcs @live_boot
    lda a:W_CPU_FAST_FLAG
    cmp #1
    bne @live_boot
    jmp run_cpu_bench

@live_boot:
    jsr load_sram_anim

    ; Mode 1: BG1 (town square + bell rope), BG2 (bell tower + rain), BG3 (text/HUD)
    lda #$09
    sta a:BGMODE
    lda #$07
    sta a:TM
    lda #$10                ; BG1 map at VRAM $1000
    sta a:BG1SC
    lda #$18                ; BG2 map at VRAM $1800
    sta a:BG2SC
    lda #$40                ; BG3 map at VRAM $4000
    sta a:BG3SC
    lda #$00                ; BG1/BG2 4bpp tiles at VRAM $0000
    sta a:BG12NBA
    lda #$02                ; BG3 2bpp font at VRAM $2000
    sta a:BG34NBA

    stz a:BG1HOFS
    stz a:BG1HOFS
    stz a:BG2HOFS
    stz a:BG2HOFS
    stz a:BG3HOFS
    stz a:BG3HOFS
    lda #$ff
    sta a:BG1VOFS
    sta a:BG1VOFS
    sta a:BG2VOFS
    sta a:BG2VOFS
    sta a:BG3VOFS
    sta a:BG3VOFS

    ; Upload 4bpp town + rain + 6-cel bell-rope tiles -> VRAM $0000 (1536 B)
    lda #$80
    sta a:VMAIN
    ldx #$0000
    stx a:VMADD
    lda #$01
    sta a:$4300
    lda #$18
    sta a:$4301
    ldx #town_tiles & $ffff
    stx a:$4302
    stz a:$4304
    ldx #1536
    stx a:$4305
    lda #$01
    sta a:$420b

    ; Upload BG1 town square map -> VRAM $1000 (1024 B) + zero lower 1024 B
    ldx #$1000
    stx a:VMADD
    ldx #bg1_map_data & $ffff
    stx a:$4302
    ldx #1024
    stx a:$4305
    lda #$01
    sta a:$420b
    rep #$20
    .a16
    ldx #512
@clr_bg1:
    stz a:VMDATAL
    dex
    bne @clr_bg1
    sep #$20
    .a8

    ; Upload BG2 tower + rain map -> VRAM $1800 (1024 B) + mirror lower 1024 B for seamless rain wrap
    ldx #$1800
    stx a:VMADD
    ldx #bg2_map_data & $ffff
    stx a:$4302
    ldx #1024
    stx a:$4305
    lda #$01
    sta a:$420b
    ldx #$1a00
    stx a:VMADD
    ldx #bg2_map_data & $ffff
    stx a:$4302
    ldx #1024
    stx a:$4305
    lda #$01
    sta a:$420b

    ; Upload 2bpp BG3 font -> VRAM $2000 (800 B)
    ldx #$2000
    stx a:VMADD
    ldx #font_data & $ffff
    stx a:$4302
    ldx #800
    stx a:$4305
    lda #$01
    sta a:$420b

    ; Load dusk mystery palette (32 B)
    stz a:CGADD
    ldx #pal_dusk & $ffff
    ldy #32
@pal_lp:
    lda a:0,x
    sta a:CGDATA
    inx
    dey
    bne @pal_lp

    ; Upload 281-byte bell_motif.spcasm and play opening dusk bell motif ($01)
    jsr upload_spc
    lda #1
    jsr send_bell

    lda #0
    jsr fill_rope_mirror
    ldx #str_welcome & $ffff
    jsr set_reply
    lda #1
    sta a:W_READY
    jsr render_hud
    jsr apply_vblank_ppu

    show_in_vblank $0f
    rep #$20
    .a16
    stz a:W_HV_MAX_LINES
    sep #$20
    .a8
    lda #$81
    sta a:NMITIMEN

    jsr poll_frame
    rep #$20
    .a16
    stz z:DP_LAST_PAD
    sep #$20
    .a8

@main_loop:
    jsr poll_frame
    jsr apply_vblank_ppu
    jsr step_animation
    jsr step_inference_slice

    ; Handle pad edges
    rep #$20
    .a16
    lda z:DP_EDGE
    bne @has_btn
    sep #$20
    .a8
    jmp @maybe_hud

@has_btn:
    .a16
    ; B ($8000): immediate #147 cancel + SPC700 bell mute ($00)
    bit #$8000
    beq @chk_sel
    sep #$20
    .a8
    jsr cancel_inference
    lda #0
    jsr send_bell
    jmp @maybe_hud

@chk_sel:
    .a16
    ; SELECT ($2000): toggle MODEL OFF (authored fallback)
    bit #$2000
    beq @chk_start
    sep #$20
    .a8
    lda a:W_MODEL_OFF
    eor #$01
    sta a:W_MODEL_OFF
    lda #1
    sta a:W_HUD_DIRTY
    jmp @maybe_hud

@chk_start:
    .a16
    ; START ($1000): start sliced 4-field witness juxtaposition inference
    bit #$1000
    beq @chk_x
    sep #$20
    .a8
    lda a:W_CLUES
    and #$03
    cmp #$03
    beq @start_inf_ok
    ldx #str_need_both & $ffff
    jsr set_reply
    jmp @maybe_hud
@start_inf_ok:
    jsr fill_witness_features
    jsr start_inference
    jmp @maybe_hud

@chk_x:
    .a16
    ; X ($0040): toggle W_MOTION_OFF (animated vs static baseline)
    bit #$0040
    beq @chk_l
    sep #$20
    .a8
    lda a:W_MOTION_OFF
    eor #$01
    sta a:W_MOTION_OFF
    lda #1
    sta a:W_HUD_DIRTY
    jmp @maybe_hud

@chk_l:
    .a16
    ; L ($0020): re-trigger SPC700 dusk bell motif ($01)
    bit #$0020
    beq @chk_r
    sep #$20
    .a8
    lda #1
    jsr send_bell
    jmp @maybe_hud

@chk_r:
    .a16
    ; R ($0010): commit AM01 CRC-16 battery SRAM save
    bit #$0010
    beq @chk_a
    sep #$20
    .a8
    lda #1
    sta a:W_ENDING
    jsr save_sram_anim
    ldx #str_saved & $ffff
    jsr set_reply
    jmp @maybe_hud

@chk_a:
    .a16
    ; A ($0080): inspect current witness/site to discover clue
    bit #$0080
    beq @chk_up
    sep #$20
    .a8
    lda a:W_LOCATION
    beq @disc_bram
    cmp #1
    beq @disc_ines
    lda a:W_CLUES
    ora #$04
    sta a:W_CLUES
    ldx #str_plaque & $ffff
    jsr set_reply
    jmp @maybe_hud
@disc_bram:
    lda a:W_CLUES
    ora #$01
    sta a:W_CLUES
    ldx #str_bram & $ffff
    jsr set_reply
    jmp @maybe_hud
@disc_ines:
    lda a:W_CLUES
    ora #$02
    sta a:W_CLUES
    ldx #str_ines & $ffff
    jsr set_reply
    jmp @maybe_hud

@chk_up:
    .a16
    ; UP ($0800) or DOWN ($0400): switch site + #147 cancel + 16-field layered transition
    bit #$0c00
    beq @btn_done8
    bit #$0800
    beq @go_dn
    sep #$20
    .a8
    lda a:W_LOCATION
    bne @dec_l
    lda #3
@dec_l:
    dec a
    bra @set_loc
@go_dn:
    sep #$20
    .a8
    lda a:W_LOCATION
    inc a
    cmp #3
    bcc @set_loc
    lda #0
@set_loc:
    sta a:W_LOCATION
    jsr cancel_inference
    lda a:W_MOTION_OFF
    bne @no_tr
    lda #16
    sta a:W_TRANS_REM
@no_tr:
    lda #1
    sta a:W_HUD_DIRTY
    bra @maybe_hud

@btn_done8:
    sep #$20
    .a8

@maybe_hud:
    lda a:W_HUD_DIRTY
    beq @nx
    jsr render_hud
@nx:
    jmp @main_loop
.endproc

; ---------------------------------------------------------------------------
; Constant Tables, Palettes, Strings, and Host-Patched Asset Slots
; ---------------------------------------------------------------------------

bit_mask_6:
    .byte $01, $02, $04, $08, $10, $20

nb_clue_tbl:
    .word str_nb_0 & $ffff
    .word str_nb_1 & $ffff
    .word str_nb_2 & $ffff
    .word str_nb_3 & $ffff
    .word str_nb_4 & $ffff
    .word str_nb_5 & $ffff
    .word str_nb_6 & $ffff
    .word str_nb_7 & $ffff

str_hdr_anim:   .asciiz "BELL BELOW - RAIN ANIM"
str_hdr_stat:   .asciiz "BELL BELOW - STATIC"
str_loc_bram:   .asciiz "SITE: TOWER - BRAM"
str_loc_ines:   .asciiz "SITE: REGISTRY - INES"
str_loc_plaque: .asciiz "SITE: SQUARE - PLAQUE"
str_welcome:    .asciiz "RAIN FALLS ON THE TOWER"
str_bram:       .asciiz "BRAM: TOWER LOCKED"
str_ines:       .asciiz "INES: KEY SIGNED OUT"
str_plaque:     .asciiz "MARTA ERASED AT DUSK"
str_need_both:  .asciiz "NEED BOTH WITNESS CLUES"
str_juxt_conf:  .asciiz "BRAM: I LENT MARTA KEY"
str_juxt_reg:   .asciiz "INES: INK IS STILL WET"
str_juxt_fb:    .asciiz "AUTHORED: CHECK LEDGER"
str_saved:      .asciiz "SAVED: AM01 BATTERY"
str_ctrl:       .asciiz "A:CLUE ST:ASK X:ANIM"

str_nb_0:       .asciiz "CLUES: NONE YET"
str_nb_1:       .asciiz "CLUES: KEY"
str_nb_2:       .asciiz "CLUES: LEDGER"
str_nb_3:       .asciiz "CLUES: KEY LEDGER"
str_nb_4:       .asciiz "CLUES: BELL"
str_nb_5:       .asciiz "CLUES: KEY BELL"
str_nb_6:       .asciiz "CLUES: LEDGER BELL"
str_nb_7:       .asciiz "CLUES: KEY LEDGER BELL"

; Period 1991-1995 dusk palette (32 B): sky $28E6, cream ink $7BDF, stone $4610, rain $4212, gold $1EFE
pal_dusk:
    .word $28e6, $7bdf, $4610, $1efe, $28e6, $1efe, $39ce, $7bdf
    .word $28e6, $2928, $4610, $4212, $1884, $3dce, $1efe, $6f7b

; 4-step rain/lantern CGRAM shimmer table (4 steps x 2 colors = 16 B)
pal_shimmer:
    .word $1efe, $6f7b
    .word $1abe, $6b5a
    .word $1efe, $739c
    .word $273f, $6f7b

; 4-step layered transition palette ramp (4 steps x 8 colors = 64 B)
pal_trans:
    .word $28e6, $3528, $5ad4, $4e32, $1884, $4631, $1efe, $6f7b
    .word $24c5, $2907, $5292, $4610, $1463, $3df0, $1abe, $6739
    .word $20a4, $2ce6, $4a50, $3def, $1042, $35ae, $167d, $5ef7
    .word $24c5, $2907, $5292, $4610, $1463, $3df0, $1abe, $6739

; Host-packed assets patched at build time by animated_mystery.rs
marker_str:
    .byte "TOKENS4SNES-ANIM-MYSTERY-286", 0
apu_marker:
    .byte "ANIM-APU-SLOT", 0
apu_data:
    .res 281, 0
model_marker:
    .byte "ANIM-MODEL-SLOT", 0
model_tbl:
    .res 40, 0
font_marker:
    .byte "ANIM-FONT-SLOT", 0
font_data:
    .res 800, 0
tiles_marker:
    .byte "ANIM-TILES-SLOT", 0
town_tiles:
    .res 1536, 0
bg1_map_data:
    .res 1024, 0
bg2_map_data:
    .res 1024, 0

.segment "HEADER"
    .byte "BELL BELOW ANIMATED  "
    .byte $20, $02, $05, $03, $01, $00, $00
    .word $0000, $0000

.segment "VECTORS"
    .word $0000, $0000
    .word rti_stub, rti_stub, rti_stub, nmi_handler
    .word $0000, rti_stub
    .word $0000, $0000
    .word rti_stub, $0000, rti_stub, nmi_handler
    .word reset, rti_stub
