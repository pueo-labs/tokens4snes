; Original 65816 generic cartridge runtime for t4s-pkg-v1 model packages (#104).
; Supports all 7 model families (0..6) behind story_runtime.inc ABI 1 on
; LoROM 256 KiB (BOARD_MAP=0), HiROM 4 MiB (BOARD_MAP=1), and ExHiROM 6 MiB (BOARD_MAP=2).
; Mode-7 safe: never writes $211B-$2120 or $210D/$210E. Uses 5A22 $4202/$4203 multiplies.

.p816
.smart

.ifndef BOARD_MAP
BOARD_MAP = 1
.endif

PKG_HDR_BANK = $01 + $80 * (BOARD_MAP <> 0)
PKG_HDR_ADDR = $8000
CODE_BANK    = $00 + $80 * (BOARD_MAP <> 0)

RT_FRAGMENT_CAP = 32
RT_LONG_CALLS = 1

; Kernel direct-page variables ($0000..$00FF)
DP_PTR0     = $00   ; 3-byte far pointer
DP_PTR1     = $04   ; 3-byte far pointer
DP_PTR2     = $08   ; 3-byte far pointer
DP_PTR3     = $0c   ; 3-byte far pointer
DP_ROW      = $10   ; current output row (16-bit)
DP_COL      = $12   ; current column / group (16-bit)
DP_ROWS     = $14   ; total rows (16-bit)
DP_COLS     = $16   ; total cols (16-bit)
DP_GROUPS   = $18   ; cols / 3 (16-bit)
DP_SHIFT    = $1a   ; unscaled shift (16-bit, low byte used)
DP_SCALE_SL = $1c   ; scale descriptor slot ($FF = none)
DP_ROUNDING = $1e   ; 0=half-up-carry, 1=half-even, 2=floor-shift
DP_IN_ADDR  = $20   ; input activation addr in WRAM (16-bit)
DP_OUT_ADDR = $22   ; output i16 addr in WRAM (16-bit)
DP_BIAS     = $24   ; T3 activation sum-of-abs bias (16-bit)
DP_ACC0     = $28   ; 32-bit signed accumulator (lo word)
DP_ACC2     = $2a   ; 32-bit signed accumulator (hi word)
DP_PROD0    = $2c   ; 48-bit product bytes 0..5 ($2c..$31)
DP_PROD2    = $2e
DP_PROD4    = $30
DP_NUM      = $32   ; 16-bit row scale numerator
DP_RSHIFT   = $34   ; 8-bit row scale shift
DP_SIGN     = $36   ; 8-bit sign flag
DP_STICKY   = $38   ; 8-bit sticky bit for half-even
DP_TMP0     = $3a
DP_TMP1     = $3c
DP_TMP2     = $3e
DP_TMP3     = $40
DP_TMP4     = $42
DP_TMP5     = $44
DP_FAMILY   = $46
DP_DMODEL   = $48
DP_DHIDDEN  = $4a
DP_DOUT     = $4c
DP_NLAYERS  = $4e
DP_NEXPERTS = $50
DP_NSTEPS   = $52
DP_INLEN    = $54
DP_FRAGLEN  = $56
DP_CANCELST = $58
DP_FLAGS    = $5a
DP_THRESH   = $5c
DP_STEP     = $5e   ; current generation step (0..n_steps-1)
DP_CUR_TOK  = $60   ; current token/symbol
DP_PREV1    = $62   ; history t-1
DP_PREV2    = $64   ; history t-2
DP_KV_POS   = $66   ; KV cache position for family 0
DP_ACTIVE_RT = $68  ; active story_runtime DP address ($0800 or $0900)
DP_JOB_ID   = $6a   ; 0 = job 1 (complete), 1 = job 2 (mid-backend cancel)
DP_CANCEL_AR = $6c  ; armed cancel point for job 2
DP_LUTS_ADDR = $70  ; 3-byte far pointer to LUT block
DP_LUTS_BANK = $72
DP_OUT_OFF  = $74   ; write cursor into JOB1_OUT_STREAM ($0220+)
DP_BEST_IDX = $76
DP_BEST_VAL = $78
DP_SEC_VAL  = $7a
DP_SUB_CNT  = $7c   ; layer/substep counter inside rt_advance
DP_EXPERT   = $7e   ; selected expert in recurrent-text
DP_T0       = $80   ; T3 Gray build temps
DP_T1       = $82
DP_T2       = $84
DP_M0       = $86   ; 32-bit unsigned magnitude for scale_acc32
DP_M2       = $88
DP_INV_RMS  = $8a
DP_SUM_LO   = $8c
DP_SUM_HI   = $8e
DP_ROUTE_IX = $90

; Fixed WRAM regions (strictly clear of $21xx/$22xx/$30xx/$42xx)
CANARY_ADDR = $01b0
CANARY_VAL  = $ac35

STATUS_DONE      = $0200
STATUS_FAULT     = $0201
STATUS_PBR       = $0202
STATUS_FAMILY    = $0203
STATUS_J1_EPOCH  = $0204
STATUS_J1_FRAGS  = $0206
STATUS_J1_STEPS  = $0208
STATUS_J1_STATE  = $020a
STATUS_J2_STATE  = $020b
STATUS_J2_FRAG   = $020c
STATUS_J2_EPOCH  = $020e
STATUS_HASH_PFX  = $0210 ; 8 bytes
STATUS_ROUTES    = $0218 ; 8 bytes
JOB1_OUT_STREAM  = $0220 ; 128 bytes ($0220..$029f)

RT_FRAG_BUF = $0300 ; 32 bytes ($0300..$031f)
Q_VEC       = $0320 ; up to 192 bytes i8 ($0320..$03df)
X_VEC       = $0400 ; up to 96 i16 ($0400..$04bf)
STATE_H     = $04c0 ; up to 96 i16 ($04c0..$057f)
STATE_P     = $0580 ; up to 96 i16 ($0580..$063f)
HID_VEC     = $0640 ; up to 192 i16 ($0640..$07bf)
AUX_VEC     = $07c0 ; 64 bytes ($07c0..$07ff)
RT_DP_JOB1  = $0800 ; 256 bytes story_runtime DP #1
RT_DP_JOB2  = $0900 ; 256 bytes story_runtime DP #2
OUT_LOGITS  = $0a00 ; up to 256 i16 ($0a00..$0bff)
KV_K_CACHE  = $0c00 ; 16 pos x 32 B = 512 B ($0c00..$0dff)
KV_V_CACHE  = $0e00 ; 16 pos x 32 B = 512 B ($0e00..$0fff)
T3_TABLES   = $1000 ; 64 groups x 64 B = 4096 B ($1000..$1fff)

; Bank $7E extended scratch (clear of all register ranges)
V_RAW_FAR   = $7e5000 ; up to 96 i16 (192 B)
Z_RAW_FAR   = $7e5100 ; up to 96 i16 (192 B)
ATTN_SC_FAR = $7e5200 ; 16 i16 scores (32 B)
ATTN_WT_FAR = $7e5240 ; 16 u8 weights (16 B)
ATTN_Q_FAR  = $7e5260 ; 32 i8 Q vector (32 B)
ATTN_O_FAR  = $7e5280 ; 32 i16 attention out (64 B)

; Descriptor slot indices inside PKG_HDR+$40 (each 8 bytes)
SLOT_LUTS     = 0
SLOT_INPUT    = 1
SLOT_INIT     = 2
SLOT_EMB      = 3
SLOT_NGRAM_BI = 4
SLOT_NGRAM_TR = 5
SLOT_W0       = 6
SLOT_W1       = 7
SLOT_W2       = 8
SLOT_W3       = 9
SLOT_W4       = 10
SLOT_W5       = 11
SLOT_W6       = 12
SLOT_W7       = 13
SLOT_S0       = 14
SLOT_WHEAD_R  = 22

; LUT offsets inside SLOT_LUTS payload
LUT_SQ_OFF      = $0000 ; 128 u16 = 256 B
LUT_INVRMS_OFF  = $0100 ; 256 u8
LUT_SIGMOID_OFF = $0200 ; 256 u8
LUT_RELU2_OFF   = $0300 ; 128 u8
LUT_EXP_OFF     = $0380 ; 256 u8

.segment "CODE"

.include "hw.inc"
.include "ppu_init.inc"

.proc reset
    sei
    clc
    xce
    cld
    .a8
    .i8
    sep #$30
    stz $4200
    stz $420b
    stz $420c
    lda #$80
    sta $2100
    ppu_quiet
.if ::BOARD_MAP = 1
    lda #$01
    sta $420d
    jml $800000 | fast_entry
.elseif ::BOARD_MAP = 2
    lda #$01
    sta $420d
    jml fast_entry
.else
    jmp fast_entry
.endif
.endproc

.proc nmi_handler
    rti
.endproc

.proc irq_handler
    rti
.endproc

.if BOARD_MAP = 2
.segment "FASTCODE"
.endif

.include "story_runtime.inc"

marker:
    .asciiz "TOKENS4SNES-PKG-RUNTIME"

.proc fast_entry
    rep #$30
    .a16
    .i16
    lda #$0000
    tcd
    lda #$01ff
    tcs
    sep #$20
    .a8
    lda #$00
    pha
    plb

    ; Zero low WRAM $0000..$1FFF and bank $7E $5000..$52FF cleanly (avoid stack $0100..$01FF).
    rep #$30
    .a16
    .i16
    ldx #$0000
@clr_dp:
    stz $0000,x
    inx
    inx
    cpx #$0100
    bcc @clr_dp
    ldx #$0200
@clr_wram:
    stz $0000,x
    inx
    inx
    cpx #$2000
    bcc @clr_wram
    ldx #$0000
@clr_far:
    lda #$0000
    sta f:$7e5000,x
    inx
    inx
    cpx #$0300
    bcc @clr_far

    ; Install stack canary and record execution PBR.
    lda #CANARY_VAL
    sta a:CANARY_ADDR
    sep #$20
    .a8
    phk
    pla
    sta a:STATUS_PBR
    rep #$20
    .a16

    ; Validate magic "T4SPKG1\0" at PKG_HDR_BANK:$8000 and load header metadata.
    jsr load_pkg_header
    bcc @hdr_ok
    sep #$20
    .a8
    lda #$01
    sta a:STATUS_FAULT
    lda #$01
    sta a:STATUS_DONE
    jmp @halt
@hdr_ok:
    .a16
    .i16

    ; ---- JOB 2 (run first so Job 1 leaves clean final state/logits/KV in WRAM) ----
    ; Mid-backend cancellation test on relocatable DP=$0900
    jsr init_family_state
    lda #$0001
    sta z:DP_JOB_ID
    lda z:DP_CANCELST
    bne :+
    lda #$0001
:
    sta z:DP_CANCEL_AR
    lda #RT_DP_JOB2
    sta z:DP_ACTIVE_RT

    phd
    lda #RT_DP_JOB2
    tcd
    lda #$0001
    jsr rt_init
    lda #$0001
    sta z:RT_PROMPT_ADDR
    stz z:RT_PROMPT_BANK
    lda #$0001
    sta z:RT_PROMPT_LEN
    lda #$0002
    sta z:RT_OUTPUT_LIMIT
    jsr rt_begin_job
    bcc :+
    jmp @j2_err_dp
:
    lda z:RT_EPOCH
    sta a:STATUS_J2_EPOCH
    jsr rt_step
    sta a:DP_TMP2
    ; Attempt rt_get_fragment after cancel - must return 0!
    lda z:RT_EPOCH
    jsr rt_get_fragment
    sta a:STATUS_J2_FRAG
    pld

    sep #$20
    .a8
    lda z:DP_TMP2
    sta a:STATUS_J2_STATE
    cmp #RT_CANCELLED
    beq :+
    jmp @j2_bad
:
    rep #$20
    .a16
    lda a:STATUS_J2_FRAG
    beq :+
    jmp @j2_bad16
:

    ; Clear working buffers ($0300..$1FFF) before Job 1 so Job 1 starts clean
    ldx #$0300
@clr_before_j1:
    stz $0000,x
    inx
    inx
    cpx #$2000
    bcc @clr_before_j1

    ; ---- JOB 1: Full run through story_runtime.inc ABI on DP=$0800 ----
    stz z:DP_JOB_ID
    stz z:DP_OUT_OFF
    stz z:DP_ROUTE_IX
    jsr init_family_state
    lda #RT_DP_JOB1
    sta z:DP_ACTIVE_RT

    ; Call rt_init(1) on DP=$0800
    phd
    lda #RT_DP_JOB1
    tcd
    lda #$0001
    jsr rt_init
    ; Configure prompt & output limit
    lda #$0001
    sta z:RT_PROMPT_ADDR
    stz z:RT_PROMPT_BANK
    pld
    lda z:DP_INLEN
    bne :+
    lda #$0001
:
    tax
    lda z:DP_NSTEPS
    tay
    phd
    lda #RT_DP_JOB1
    tcd
    stx z:RT_PROMPT_LEN
    sty z:RT_OUTPUT_LIMIT
    jsr rt_begin_job
    bcc @j1_started
    pld
    sep #$20
    .a8
    lda #$02
    sta a:STATUS_FAULT
    lda #$01
    sta a:STATUS_DONE
    jmp @halt
@j1_started:
    .a16
    .i16
    lda z:RT_EPOCH
    sta a:STATUS_J1_EPOCH
    pld

@j1_loop:
    phd
    lda #RT_DP_JOB1
    tcd
    jsr rt_step
    sta a:DP_TMP0
    ; Collect fragment if available (RT_FRAGMENT or RT_DONE)
    lda z:RT_EPOCH
    jsr rt_get_fragment
    sta a:DP_TMP1
    lda z:RT_STATE
    sta a:DP_TMP2
    lda z:RT_GENERATED
    sta a:STATUS_J1_STEPS
    pld

    ; Copy returned fragment bytes from RT_FRAG_BUF to JOB1_OUT_STREAM
    lda z:DP_TMP1
    beq @j1_no_frag
    jsr append_fragment_bytes
@j1_no_frag:
    lda z:DP_TMP2
    cmp #RT_DONE
    beq @j1_done
    cmp #RT_ERROR
    beq @j1_err
    cmp #RT_CANCELLED
    beq @j1_err
    bra @j1_loop

@j1_err:
    sep #$20
    .a8
    lda #$03
    sta a:STATUS_FAULT
    lda #$01
    sta a:STATUS_DONE
    bra @halt

@j1_done:
    sep #$20
    .a8
    lda z:DP_TMP2
    sta a:STATUS_J1_STATE
    rep #$20
    .a16
    lda z:DP_OUT_OFF
    sta a:STATUS_J1_FRAGS

    lda a:CANARY_ADDR
    cmp #CANARY_VAL
    bne @j2_bad16

    sep #$20
    .a8
    stz a:STATUS_FAULT
    lda #$01
    sta a:STATUS_DONE
    bra @halt

@j2_err_dp:
    pld
@j2_bad16:
    sep #$20
    .a8
@j2_bad:
    lda #$04
    sta a:STATUS_FAULT
    lda #$01
    sta a:STATUS_DONE
@halt:
    bra @halt
.endproc

; Copy DP_TMP1 bytes from RT_FRAG_BUF into JOB1_OUT_STREAM + DP_OUT_OFF.
.proc append_fragment_bytes
    .a16
    .i16
    ldx #$0000
    ldy z:DP_OUT_OFF
    sep #$20
    .a8
@loop:
    cpx z:DP_TMP1
    bcs @done
    cpy #128
    bcs @done
    lda a:RT_FRAG_BUF,x
    sta a:JOB1_OUT_STREAM,y
    inx
    iny
    bra @loop
@done:
    rep #$20
    .a16
    sty z:DP_OUT_OFF
    rts
.endproc

; Read PKG_HDR at PKG_HDR_BANK:$8000, verify magic, populate DP fields.
; Returns carry clear on ok, carry set on bad magic.
.proc load_pkg_header
    .a16
    .i16
    lda #PKG_HDR_ADDR
    sta z:DP_PTR0
    sep #$20
    .a8
    lda #PKG_HDR_BANK
    sta z:DP_PTR0+2

    ; Check magic "T4SPKG1\0"
    ldy #$0000
@chk_mag:
    lda [DP_PTR0],y
    tyx
    cmp f:expected_magic,x
    beq :+
    jmp @bad
:
    iny
    cpy #$0008
    bcc @chk_mag

    ; Copy 8-byte manifest hash prefix (+$18..$1F) to STATUS_HASH_PFX
    ldy #$0018
    ldx #$0000
@cpy_hash:
    lda [DP_PTR0],y
    sta a:STATUS_HASH_PFX,x
    iny
    inx
    cpx #$0008
    bcc @cpy_hash

    ; Read single-byte header fields zero-extended to 16-bit DP slots
    ldy #$0008
    lda [DP_PTR0],y
    sta z:DP_FAMILY
    sta a:STATUS_FAMILY
    stz z:DP_FAMILY+1
    iny
    lda [DP_PTR0],y
    sta z:DP_ROUNDING
    stz z:DP_ROUNDING+1
    iny
    lda [DP_PTR0],y
    sta z:DP_DMODEL
    stz z:DP_DMODEL+1
    iny
    lda [DP_PTR0],y
    sta z:DP_DHIDDEN
    stz z:DP_DHIDDEN+1
    iny
    lda [DP_PTR0],y
    sta z:DP_DOUT
    stz z:DP_DOUT+1
    bne :+
    lda #$01
    sta z:DP_DOUT+1 ; 0 means 256
:
    iny
    lda [DP_PTR0],y
    sta z:DP_NLAYERS
    stz z:DP_NLAYERS+1
    iny
    lda [DP_PTR0],y
    sta z:DP_NEXPERTS
    stz z:DP_NEXPERTS+1
    iny
    lda [DP_PTR0],y
    sta z:DP_NSTEPS
    stz z:DP_NSTEPS+1
    iny
    lda [DP_PTR0],y
    sta z:DP_INLEN
    stz z:DP_INLEN+1
    iny
    lda [DP_PTR0],y
    sta z:DP_FRAGLEN
    stz z:DP_FRAGLEN+1
    iny
    lda [DP_PTR0],y
    sta z:DP_CANCELST
    stz z:DP_CANCELST+1
    iny
    lda [DP_PTR0],y
    sta z:DP_FLAGS
    stz z:DP_FLAGS+1
    rep #$20
    .a16
    ldy #$0014
    lda [DP_PTR0],y
    sta z:DP_THRESH

    ; Cache SLOT_LUTS 24-bit pointer in DP_LUTS_ADDR
    lda #SLOT_LUTS
    jsr load_desc_ptr0
    lda z:DP_PTR0
    sta z:DP_LUTS_ADDR
    sep #$20
    .a8
    lda z:DP_PTR0+2
    sta z:DP_LUTS_BANK
    rep #$20
    .a16
    clc
    rts
@bad:
    rep #$20
    .a16
    sec
    rts
.endproc

expected_magic:
    .byte "T4SPKG1", 0

; Load descriptor slot A (0..23) into:
;   DP_PTR0 (addr + bank), DP_ROWS, DP_COLS, DP_SHIFT, DP_SCALE_SL.
; Preserves X? No; returns in A16/I16.
.proc load_desc_ptr0
    .a16
    .i16
    asl a
    asl a
    asl a
    clc
    adc #(PKG_HDR_ADDR + $40)
    sta z:DP_PTR3
    sep #$20
    .a8
    lda #PKG_HDR_BANK
    sta z:DP_PTR3+2
    rep #$20
    .a16
    ldy #$0000
    lda [DP_PTR3],y
    sta z:DP_PTR0
    sep #$20
    .a8
    ldy #$0002
    lda [DP_PTR3],y
    sta z:DP_PTR0+2
    ldy #$0004
    lda [DP_PTR3],y
    sta z:DP_ROWS
    stz z:DP_ROWS+1
    bne :+
    lda #$01
    sta z:DP_ROWS+1 ; 0 means 256
:
    ldy #$0005
    lda [DP_PTR3],y
    sta z:DP_COLS
    stz z:DP_COLS+1
    bne :+
    lda #$01
    sta z:DP_COLS+1
:
    ldy #$0006
    lda [DP_PTR3],y
    sta z:DP_SHIFT
    stz z:DP_SHIFT+1
    ldy #$0007
    lda [DP_PTR3],y
    sta z:DP_SCALE_SL
    stz z:DP_SCALE_SL+1
    rep #$20
    .a16
    rts
.endproc

; Load descriptor slot A's 24-bit pointer into DP_PTR1 only.
.proc load_desc_ptr1
    .a16
    .i16
    asl a
    asl a
    asl a
    clc
    adc #(PKG_HDR_ADDR + $40)
    sta z:DP_PTR3
    sep #$20
    .a8
    lda #PKG_HDR_BANK
    sta z:DP_PTR3+2
    rep #$20
    .a16
    ldy #$0000
    lda [DP_PTR3],y
    sta z:DP_PTR1
    sep #$20
    .a8
    ldy #$0002
    lda [DP_PTR3],y
    sta z:DP_PTR1+2
    rep #$20
    .a16
    rts
.endproc

; Initialize per-family persistent state from SLOT_INIT and SLOT_INPUT before Job 1.
.proc init_family_state
    .a16
    .i16
    stz z:DP_STEP
    stz z:DP_KV_POS

    ; Load initial history/input seed from SLOT_INPUT (first 3 bytes if available)
    lda #SLOT_INPUT
    jsr load_desc_ptr0
    sep #$20
    .a8
    ldy #$0000
    lda [DP_PTR0],y
    sta z:DP_PREV2
    stz z:DP_PREV2+1
    iny
    lda [DP_PTR0],y
    sta z:DP_PREV1
    stz z:DP_PREV1+1
    iny
    lda [DP_PTR0],y
    sta z:DP_CUR_TOK
    stz z:DP_CUR_TOK+1
    rep #$20
    .a16

    ; Load initial STATE_H and STATE_P from SLOT_INIT if present (bank != 0)
    lda #SLOT_INIT
    jsr load_desc_ptr0
    sep #$20
    .a8
    lda z:DP_PTR0+2
    rep #$20
    .a16
    and #$00ff
    beq @no_init
    ; Copy d_model * 2 bytes -> STATE_H, then d_model * 2 bytes -> STATE_P
    lda z:DP_DMODEL
    asl a
    sta z:DP_TMP0
    ldy #$0000
    ldx #$0000
@cpy_h:
    cpx z:DP_TMP0
    bcs @cpy_p_init
    lda [DP_PTR0],y
    sta a:STATE_H,x
    iny
    iny
    inx
    inx
    bra @cpy_h
@cpy_p_init:
    ldx #$0000
@cpy_p:
    cpx z:DP_TMP0
    bcs @no_init
    lda [DP_PTR0],y
    sta a:STATE_P,x
    iny
    iny
    inx
    inx
    bra @cpy_p
@no_init:
    rts
.endproc

; Check whether cancellation should be raised (Job 2) or is already requested.
; Increments DP_SUB_CNT; if DP_JOB_ID != 0 && DP_SUB_CNT == DP_CANCEL_AR, sets RT_CANCEL_REQ=1
; on DP_ACTIVE_RT! Returns carry set if cancelled, carry clear to continue.
.proc check_cancel_boundary
    .a16
    .i16
    inc z:DP_SUB_CNT
    lda z:DP_JOB_ID
    beq @chk_req
    lda z:DP_SUB_CNT
    cmp z:DP_CANCEL_AR
    bne @chk_req
    ldx z:DP_ACTIVE_RT
    lda #$0001
    sta a:RT_CANCEL_REQ,x
@chk_req:
    ldx z:DP_ACTIVE_RT
    lda a:RT_CANCEL_REQ,x
    beq @ok
    sec
    rts
@ok:
    clc
    rts
.endproc

; ============================================================================
; Story runtime backend callback: rt_advance
; Entered with D = DP_ACTIVE_RT, A16/I16.
; Writes RT_FRAG_BUF and returns A = fragment byte count, C = 1 if final step.
; ============================================================================
.proc rt_advance
    .a16
    .i16
    phd
    lda #$0000
    tcd
    stz z:DP_SUB_CNT

    lda z:DP_FAMILY
    bne @not_f0
    jsr run_family0_stock_transformer
    bra @fam_done
@not_f0:
    cmp #$0001
    bne @not_f1
    jsr run_family1_recurrent_text
    bra @fam_done
@not_f1:
    cmp #$0002
    bne @not_f2
    jsr run_family2_picture_planner
    bra @fam_done
@not_f2:
    cmp #$0003
    bne @not_f3
    jsr run_family3_critic
    bra @fam_done
@not_f3:
    cmp #$0004
    bne @not_f4
    jsr run_family4_speech_frontend
    bra @fam_done
@not_f4:
    cmp #$0005
    bne @not_f5
    jsr run_family5_decision_policy
    bra @fam_done
@not_f5:
    jsr run_family6_song_writer
@fam_done:

    ; Advance step counter and determine final-step carry
    inc z:DP_STEP
    lda z:DP_STEP
    cmp z:DP_NSTEPS
    ; If cancelled, carry doesn't matter (rt_step checks RT_CANCEL_REQ first)
    bcs @final
    lda z:DP_FRAGLEN
    clc
    pld
    rts
@final:
    lda z:DP_FRAGLEN
    sec
    pld
    rts
.endproc

; ============================================================================
; Family 0: stock-transformer (int8 Q/K/V, 1-head static-scale KV attn, O, FFN, head)
; ============================================================================
.proc run_family0_stock_transformer
    .a16
    .i16
    ; Token ID = SLOT_INPUT[DP_STEP] on step 0, else DP_CUR_TOK (autoregressive)
    lda z:DP_STEP
    bne @have_tok
    lda #SLOT_INPUT
    jsr load_desc_ptr0
    sep #$20
    .a8
    ldy #$0000
    lda [DP_PTR0],y
    sta z:DP_CUR_TOK
    stz z:DP_CUR_TOK+1
    rep #$20
    .a16
@have_tok:
    ; 1. Embedding lookup: X_VEC[c] = emb[tok][c] << 2
    lda z:DP_CUR_TOK
    jsr embed_lookup_scaled4

    ; 2. RMSNorm(X_VEC) -> Q_VEC
    lda #X_VEC
    ldx z:DP_DMODEL
    jsr rmsnorm_quant

    ; 3. Q = i8_matvec_scaled(SLOT_W0, Q_VEC) -> HID_VEC (q_raw)
    lda #SLOT_W0
    ldx #Q_VEC
    ldy #HID_VEC
    jsr i8_matvec_scaled
    ; Quantize Q to i8 in ATTN_Q_FAR: clamp(q_raw >> 2, -127..127)
    jsr quant_hid_to_attn_q

    ; Check cancel boundary after Q projection!
    jsr check_cancel_boundary
    bcc :+
    rts
:
    ; 4. K = i8_matvec_scaled(SLOT_W1, Q_VEC) -> HID_VEC -> store i8 into KV_K_CACHE[kv_pos]
    lda #SLOT_W1
    ldx #Q_VEC
    ldy #HID_VEC
    jsr i8_matvec_scaled
    lda #KV_K_CACHE
    jsr store_hid_to_kv

    ; 5. V = i8_matvec_scaled(SLOT_W2, Q_VEC) -> HID_VEC -> store i8 into KV_V_CACHE[kv_pos]
    lda #SLOT_W2
    ldx #Q_VEC
    ldy #HID_VEC
    jsr i8_matvec_scaled
    lda #KV_V_CACHE
    jsr store_hid_to_kv

    ; 6. Static-scale 1-head attention over positions 0..=kv_pos -> ATTN_O_FAR -> HID_VEC
    jsr static_attn_over_kv
    inc z:DP_KV_POS

    ; 7. RMSNorm(ATTN_O -> HID_VEC) -> Q_VEC, then O = i8_matvec_scaled(SLOT_W3, Q_VEC) -> HID_VEC, X += O
    lda #HID_VEC
    ldx z:DP_DMODEL
    jsr rmsnorm_quant
    lda #SLOT_W3
    ldx #Q_VEC
    ldy #HID_VEC
    jsr i8_matvec_scaled
    lda #HID_VEC
    ldx z:DP_DMODEL
    jsr add_sat_x

    ; 8. FFN: RMSNorm(X) -> Q_VEC -> W1(SLOT_W4) -> ReLU2 -> Q_VEC -> W2(SLOT_W5) -> X += W2
    lda #X_VEC
    ldx z:DP_DMODEL
    jsr rmsnorm_quant
    lda #SLOT_W4
    ldx #Q_VEC
    ldy #HID_VEC
    jsr i8_matvec_scaled
    ldx z:DP_DHIDDEN
    jsr relu2_hid_to_q
    lda #SLOT_W5
    ldx #Q_VEC
    ldy #HID_VEC
    jsr i8_matvec_scaled
    lda #HID_VEC
    ldx z:DP_DMODEL
    jsr add_sat_x

    ; 9. Final RMSNorm(X) -> Q_VEC -> Whead(SLOT_W6) -> OUT_LOGITS -> argmax
    lda #X_VEC
    ldx z:DP_DMODEL
    jsr rmsnorm_quant
    lda #SLOT_W6
    ldx #Q_VEC
    ldy #OUT_LOGITS
    jsr i8_matvec_scaled
    ldx z:DP_DOUT
    jsr argmax_logits

    ; Emit 2-byte LE token ID into RT_FRAG_BUF and update DP_CUR_TOK
    lda z:DP_BEST_IDX
    sta z:DP_CUR_TOK
    sta a:RT_FRAG_BUF
    rts
.endproc

; ============================================================================
; Family 1: recurrent-text (T3 + minGRU + token-shift + MoE + n-gram + T3 head)
; ============================================================================
.proc run_family1_recurrent_text
    .a16
    .i16
    ; 1. Embedding + hashed bigram + hashed trigram -> X_VEC
    jsr embed_plus_ngram

    ; 2. Token shift(X_VEC, STATE_P) -> HID_VEC
    jsr token_shift_step

    ; 3. RMSNorm(HID_VEC) -> Q_VEC, build T3 tables once for d_model
    lda #HID_VEC
    ldx z:DP_DMODEL
    jsr rmsnorm_quant
    lda #Q_VEC
    ldx z:DP_DMODEL
    jsr t3_build_tables

    ; 4. Wz(SLOT_W0) -> Z_RAW_FAR, Wv(SLOT_W1) -> V_RAW_FAR
    lda #SLOT_W0
    ldy #HID_VEC
    jsr t3_matvec_scaled
    jsr copy_hid_to_zraw

    jsr check_cancel_boundary
    bcc :+
    rts
:
    lda #SLOT_W1
    ldy #HID_VEC
    jsr t3_matvec_scaled
    jsr copy_hid_to_vraw

    ; 5. minGRU update(STATE_H, Z_RAW_FAR, V_RAW_FAR) -> STATE_H & HID_VEC
    jsr mingru_update_step

    ; 6. RMSNorm(HID_VEC) -> Q_VEC, T3 Wo(SLOT_W2) -> HID_VEC, X += Wo
    lda #HID_VEC
    ldx z:DP_DMODEL
    jsr rmsnorm_quant
    lda #Q_VEC
    ldx z:DP_DMODEL
    jsr t3_build_tables
    lda #SLOT_W2
    ldy #HID_VEC
    jsr t3_matvec_scaled
    lda #HID_VEC
    ldx z:DP_DMODEL
    jsr add_sat_x

    ; 7. Router: RMSNorm(X_VEC) -> Q_VEC, T3 Wrouter(SLOT_W3) -> AUX_VEC -> argmax expert
    lda #X_VEC
    ldx z:DP_DMODEL
    jsr rmsnorm_quant
    lda #Q_VEC
    ldx z:DP_DMODEL
    jsr t3_build_tables
    lda #SLOT_W3
    ldy #AUX_VEC
    jsr t3_matvec_scaled
    ldx z:DP_NEXPERTS
    lda #AUX_VEC
    jsr argmax_vec
    lda z:DP_BEST_IDX
    sta z:DP_EXPERT
    ; Record route in STATUS_ROUTES
    ldx z:DP_ROUTE_IX
    cpx #$0008
    bcs :+
    sep #$20
    .a8
    lda z:DP_EXPERT
    sta a:STATUS_ROUTES,x
    rep #$20
    .a16
    inc z:DP_ROUTE_IX
:
    ; 8. Routed expert Wup (SLOT_W4 + expert*2) -> ReLU2 -> T3 Wdown (SLOT_W5 + expert*2) -> X += Wdown
    lda z:DP_EXPERT
    asl a
    clc
    adc #SLOT_W4
    ldy #HID_VEC
    jsr t3_matvec_scaled
    ldx z:DP_DHIDDEN
    jsr relu2_hid_to_q
    lda #Q_VEC
    ldx z:DP_DHIDDEN
    jsr t3_build_tables
    lda z:DP_EXPERT
    asl a
    clc
    adc #SLOT_W5
    ldy #HID_VEC
    jsr t3_matvec_scaled
    lda #HID_VEC
    ldx z:DP_DMODEL
    jsr add_sat_x

    ; 9. Final RMSNorm(X_VEC) -> Q_VEC -> T3 head(SLOT_WHEAD_R) -> OUT_LOGITS -> argmax
    lda #X_VEC
    ldx z:DP_DMODEL
    jsr rmsnorm_quant
    lda #Q_VEC
    ldx z:DP_DMODEL
    jsr t3_build_tables
    lda #SLOT_WHEAD_R
    ldy #OUT_LOGITS
    jsr t3_matvec_scaled
    ldx z:DP_DOUT
    jsr argmax_logits

    ; Shift token history & emit 2-byte LE token ID
    lda z:DP_PREV1
    sta z:DP_PREV2
    lda z:DP_CUR_TOK
    sta z:DP_PREV1
    lda z:DP_BEST_IDX
    sta z:DP_CUR_TOK
    sta a:RT_FRAG_BUF
    rts
.endproc

; ============================================================================
; Family 2: picture-planner (prompt symbols -> T3 encoder -> ReLU2 -> T3 plan head -> 8-byte plan)
; ============================================================================
.proc run_family2_picture_planner
    .a16
    .i16
    ; Sum embeddings of all input symbols in SLOT_INPUT[0..DP_INLEN] -> X_VEC
    jsr sum_input_embeddings
    lda #X_VEC
    ldx z:DP_DMODEL
    jsr rmsnorm_quant
    lda #Q_VEC
    ldx z:DP_DMODEL
    jsr t3_build_tables
    lda #SLOT_W0
    ldy #HID_VEC
    jsr t3_matvec_scaled

    jsr check_cancel_boundary
    bcc :+
    rts
:
    ldx z:DP_DHIDDEN
    jsr relu2_hid_to_q
    lda #Q_VEC
    ldx z:DP_DHIDDEN
    jsr t3_build_tables
    lda #SLOT_W1
    ldy #OUT_LOGITS
    jsr t3_matvec_scaled

    ; Pack d_out (8) output command channels as unsigned bytes: clamp((logit >> 2) + 128, 0..255)
    ldx #$0000
    ldy #$0000
@pack_cmd:
    cpy z:DP_DOUT
    bcs @done
    lda a:OUT_LOGITS,x
    cmp #$8000
    ror a
    cmp #$8000
    ror a
    clc
    adc #$0080
    bpl :+
    lda #$0000
    bra @st_cmd
:
    cmp #$0100
    bcc @st_cmd
    lda #$00ff
@st_cmd:
    sep #$20
    .a8
    sta a:RT_FRAG_BUF,y
    rep #$20
    .a16
    inx
    inx
    iny
    bra @pack_cmd
@done:
    rts
.endproc

; ============================================================================
; Family 3: critic (context+candidate -> int8 hidden -> ReLU2 -> scaled score + accept byte)
; ============================================================================
.proc run_family3_critic
    .a16
    .i16
    jsr sum_input_embeddings
    lda #X_VEC
    ldx z:DP_DMODEL
    jsr rmsnorm_quant
    lda #SLOT_W0
    ldx #Q_VEC
    ldy #HID_VEC
    jsr i8_matvec_scaled

    jsr check_cancel_boundary
    bcc :+
    rts
:
    ldx z:DP_DHIDDEN
    jsr relu2_hid_to_q
    lda #SLOT_W1
    ldx #Q_VEC
    ldy #OUT_LOGITS
    jsr i8_matvec_scaled

    ; Fragment = 3 bytes: score_lo, score_hi, verdict (1 if score >= DP_THRESH else 0)
    lda a:OUT_LOGITS
    sta a:RT_FRAG_BUF
    sec
    sbc z:DP_THRESH
    bvs @signed_ovf
    bmi @reject
    bra @accept
@signed_ovf:
    bpl @reject
@accept:
    sep #$20
    .a8
    lda #$01
    sta a:RT_FRAG_BUF+2
    rep #$20
    .a16
    rts
@reject:
    sep #$20
    .a8
    stz a:RT_FRAG_BUF+2
    rep #$20
    .a16
    rts
.endproc

; ============================================================================
; Family 4: speech-frontend (phone+end duration lookup + int8 prosody head -> 4-byte frame)
; ============================================================================
.proc run_family4_speech_frontend
    .a16
    .i16
    ; Input pairs at SLOT_INPUT[step*2], SLOT_INPUT[step*2 + 1]: (phone_id, is_end)
    lda #SLOT_INPUT
    jsr load_desc_ptr0
    lda z:DP_STEP
    asl a
    tay
    sep #$20
    .a8
    lda [DP_PTR0],y
    sta z:DP_TMP4       ; phone_id
    stz z:DP_TMP4+1
    iny
    lda [DP_PTR0],y
    and #$01
    sta z:DP_TMP5       ; is_end
    stz z:DP_TMP5+1
    rep #$20
    .a16

    ; 1. Duration table lookup: SLOT_W0[(phone_id << 1) | is_end]
    lda #SLOT_W0
    jsr load_desc_ptr0
    lda z:DP_TMP4
    asl a
    ora z:DP_TMP5
    tay
    sep #$20
    .a8
    lda [DP_PTR0],y
    sta a:RT_FRAG_BUF   ; byte 0 = duration_ticks
    rep #$20
    .a16

    jsr check_cancel_boundary
    bcc :+
    rts
:
    ; 2. Embed phone_id -> X_VEC -> RMSNorm -> Q_VEC -> int8 prosody(SLOT_W1, 3 rows) -> OUT_LOGITS
    lda z:DP_TMP4
    jsr embed_lookup_scaled4
    lda #X_VEC
    ldx z:DP_DMODEL
    jsr rmsnorm_quant
    lda #SLOT_W1
    ldx #Q_VEC
    ldy #OUT_LOGITS
    jsr i8_matvec_scaled

    ; Pack 3 prosody bytes (pitch, formant, energy) = clamp((logit >> 2) + 128, 0..255)
    ldx #$0000
    ldy #$0001
@pack_pr:
    cpy #$0004
    bcs @done
    lda a:OUT_LOGITS,x
    cmp #$8000
    ror a
    cmp #$8000
    ror a
    clc
    adc #$0080
    bpl :+
    lda #$0000
    bra @st_pr
:
    cmp #$0100
    bcc @st_pr
    lda #$00ff
@st_pr:
    sep #$20
    .a8
    sta a:RT_FRAG_BUF,y
    rep #$20
    .a16
    inx
    inx
    iny
    bra @pack_pr
@done:
    rts
.endproc

; ============================================================================
; Family 5: decision-policy (i8 obs -> T3 hidden -> ReLU2 -> T3 action head -> action + top-2 margin)
; ============================================================================
.proc run_family5_decision_policy
    .a16
    .i16
    ; Load d_model i8 observation bytes directly from SLOT_INPUT into Q_VEC
    lda #SLOT_INPUT
    jsr load_desc_ptr0
    ldy #$0000
    sep #$20
    .a8
@ld_obs:
    cpy z:DP_DMODEL
    bcs @obs_done
    lda [DP_PTR0],y
    sta a:Q_VEC,y
    iny
    bra @ld_obs
@obs_done:
    rep #$20
    .a16

    lda #Q_VEC
    ldx z:DP_DMODEL
    jsr t3_build_tables
    lda #SLOT_W0
    ldy #HID_VEC
    jsr t3_matvec_scaled

    jsr check_cancel_boundary
    bcc :+
    rts
:
    ldx z:DP_DHIDDEN
    jsr relu2_hid_to_q
    lda #Q_VEC
    ldx z:DP_DHIDDEN
    jsr t3_build_tables
    lda #SLOT_W1
    ldy #OUT_LOGITS
    jsr t3_matvec_scaled

    ; Compute argmax AND second-best logit for policy margin
    ldx z:DP_DOUT
    jsr argmax_and_second_logits

    sep #$20
    .a8
    lda z:DP_BEST_IDX
    sta a:RT_FRAG_BUF
    rep #$20
    .a16
    lda z:DP_BEST_VAL
    sec
    sbc z:DP_SEC_VAL
    sta a:RT_FRAG_BUF+1
    rts
.endproc

; ============================================================================
; Family 6: song-writer (style/bar/motif embed -> minGRU bar state -> T3 pattern MLP -> 4-byte event)
; ============================================================================
.proc run_family6_song_writer
    .a16
    .i16
    ; Step input symbol = SLOT_INPUT[DP_STEP]
    lda #SLOT_INPUT
    jsr load_desc_ptr0
    ldy z:DP_STEP
    sep #$20
    .a8
    lda [DP_PTR0],y
    sta z:DP_CUR_TOK
    stz z:DP_CUR_TOK+1
    rep #$20
    .a16

    lda z:DP_CUR_TOK
    jsr embed_lookup_scaled4
    lda #X_VEC
    ldx z:DP_DMODEL
    jsr rmsnorm_quant
    lda #Q_VEC
    ldx z:DP_DMODEL
    jsr t3_build_tables

    ; Recurrent bar state: Wz(SLOT_W0) -> Z_RAW_FAR, Wv(SLOT_W1) -> V_RAW_FAR -> minGRU -> STATE_H
    lda #SLOT_W0
    ldy #HID_VEC
    jsr t3_matvec_scaled
    jsr copy_hid_to_zraw

    jsr check_cancel_boundary
    bcc :+
    rts
:
    lda #SLOT_W1
    ldy #HID_VEC
    jsr t3_matvec_scaled
    jsr copy_hid_to_vraw
    jsr mingru_update_step

    ; Pattern MLP: RMSNorm(HID_VEC) -> Q_VEC -> T3 Whid(SLOT_W2) -> ReLU2 -> T3 Wevt(SLOT_W3, 4 rows) -> OUT_LOGITS
    lda #HID_VEC
    ldx z:DP_DMODEL
    jsr rmsnorm_quant
    lda #Q_VEC
    ldx z:DP_DMODEL
    jsr t3_build_tables
    lda #SLOT_W2
    ldy #HID_VEC
    jsr t3_matvec_scaled
    ldx z:DP_DHIDDEN
    jsr relu2_hid_to_q
    lda #Q_VEC
    ldx z:DP_DHIDDEN
    jsr t3_build_tables
    lda #SLOT_W3
    ldy #OUT_LOGITS
    jsr t3_matvec_scaled

    ; Pack 4-byte tracker event (note, instrument, velocity, duration) = clamp((logit >> 2) + 128, 0..255)
    ldx #$0000
    ldy #$0000
@pack_ev:
    cpy #$0004
    bcs @done
    lda a:OUT_LOGITS,x
    cmp #$8000
    ror a
    cmp #$8000
    ror a
    clc
    adc #$0080
    bpl :+
    lda #$0000
    bra @st_ev
:
    cmp #$0100
    bcc @st_ev
    lda #$00ff
@st_ev:
    sep #$20
    .a8
    sta a:RT_FRAG_BUF,y
    rep #$20
    .a16
    inx
    inx
    iny
    bra @pack_ev
@done:
    rts
.endproc

; ============================================================================
; Shared Kernels
; ============================================================================

; Embedding lookup for token A: X_VEC[c] = sign_ext(emb[A * d_model + c]) << 2
.proc embed_lookup_scaled4
    .a16
    .i16
    sta z:DP_TMP4
    lda #SLOT_EMB
    jsr load_desc_ptr0
    ; Compute offset = DP_TMP4 * DP_DMODEL (8x8 hardware multiply)
    sep #$20
    .a8
    lda z:DP_TMP4
    sta $4202
    lda z:DP_DMODEL
    sta $4203
    nop
    nop
    nop
    nop
    rep #$20
    .a16
    lda $4216
    clc
    adc z:DP_PTR0
    sta z:DP_PTR0

    ldy #$0000
    ldx #$0000
@loop:
    cpy z:DP_DMODEL
    bcs @done
    sep #$20
    .a8
    lda [DP_PTR0],y
    rep #$20
    .a16
    and #$00ff
    bit #$0080
    beq :+
    ora #$ff00
:
    asl a
    asl a
    sta a:X_VEC,x
    inx
    inx
    iny
    bra @loop
@done:
    rts
.endproc

; Sum embeddings of SLOT_INPUT[0..DP_INLEN] (each << 2) into X_VEC.
.proc sum_input_embeddings
    .a16
    .i16
    ; Zero X_VEC[0..d_model]
    lda z:DP_DMODEL
    asl a
    tax
    dex
    dex
@zloop:
    stz a:X_VEC,x
    dex
    dex
    bpl @zloop

    lda #$0000
    sta z:DP_TMP5 ; input token index
@tok_loop:
    lda z:DP_TMP5
    cmp z:DP_INLEN
    bcs @done
    lda #SLOT_INPUT
    jsr load_desc_ptr0
    ldy z:DP_TMP5
    sep #$20
    .a8
    lda [DP_PTR0],y
    rep #$20
    .a16
    and #$00ff
    sta z:DP_TMP4

    lda #SLOT_EMB
    jsr load_desc_ptr0
    sep #$20
    .a8
    lda z:DP_TMP4
    sta $4202
    lda z:DP_DMODEL
    sta $4203
    nop
    nop
    nop
    nop
    rep #$20
    .a16
    lda $4216
    clc
    adc z:DP_PTR0
    sta z:DP_PTR0

    ldy #$0000
    ldx #$0000
@add_c:
    cpy z:DP_DMODEL
    bcs @next_tok
    sep #$20
    .a8
    lda [DP_PTR0],y
    rep #$20
    .a16
    and #$00ff
    bit #$0080
    beq :+
    ora #$ff00
:
    asl a
    asl a
    clc
    adc a:X_VEC,x
    sta a:X_VEC,x
    inx
    inx
    iny
    bra @add_c
@next_tok:
    inc z:DP_TMP5
    bra @tok_loop
@done:
    rts
.endproc

; Embedding + hashed bigram + hashed trigram for recurrent-text (matches #87).
; b2 = ((prev1 * 73) ^ (cur * 131) ^ $5a) & (V - 1)
; b3 = ((prev2 * 37) ^ b2 ^ $ff) & (V - 1)
.proc embed_plus_ngram
    .a16
    .i16
    lda z:DP_CUR_TOK
    jsr embed_lookup_scaled4

    ; Compute mask = ngram_rows - 1 (from SLOT_NGRAM_BI rows)
    lda #SLOT_NGRAM_BI
    jsr load_desc_ptr0
    lda z:DP_ROWS
    dec a
    sta z:DP_TMP3 ; mask

    ; b2 = ((prev1 * 73) ^ (cur * 131) ^ $5a) & mask
    sep #$20
    .a8
    lda z:DP_PREV1
    sta $4202
    lda #73
    sta $4203
    nop
    nop
    nop
    nop
    lda $4216
    sta z:DP_TMP4
    lda z:DP_CUR_TOK
    sta $4202
    lda #131
    sta $4203
    nop
    nop
    nop
    nop
    lda $4216
    eor z:DP_TMP4
    eor #$5a
    and z:DP_TMP3
    sta z:DP_TMP4 ; b2
    stz z:DP_TMP4+1

    ; b3 = ((prev2 * 37) ^ b2 ^ $ff) & mask
    lda z:DP_PREV2
    sta $4202
    lda #37
    sta $4203
    nop
    nop
    nop
    nop
    lda $4216
    eor z:DP_TMP4
    eor #$ff
    and z:DP_TMP3
    sta z:DP_TMP5 ; b3
    stz z:DP_TMP5+1

    ; Add SLOT_NGRAM_BI[b2]
    lda z:DP_TMP4
    sta $4202
    lda z:DP_DMODEL
    sta $4203
    nop
    nop
    nop
    nop
    rep #$20
    .a16
    lda $4216
    clc
    adc z:DP_PTR0
    sta z:DP_PTR0
    jsr add_i8_ptr0_to_x

    ; Add SLOT_NGRAM_TR[b3]
    lda #SLOT_NGRAM_TR
    jsr load_desc_ptr0
    sep #$20
    .a8
    lda z:DP_TMP5
    sta $4202
    lda z:DP_DMODEL
    sta $4203
    nop
    nop
    nop
    nop
    rep #$20
    .a16
    lda $4216
    clc
    adc z:DP_PTR0
    sta z:DP_PTR0
    jsr add_i8_ptr0_to_x
    rts
.endproc

.proc add_i8_ptr0_to_x
    .a16
    .i16
    ldy #$0000
    ldx #$0000
@loop:
    cpy z:DP_DMODEL
    bcs @done
    sep #$20
    .a8
    lda [DP_PTR0],y
    rep #$20
    .a16
    and #$00ff
    bit #$0080
    beq :+
    ora #$ff00
:
    clc
    adc a:X_VEC,x
    sta a:X_VEC,x
    inx
    inx
    iny
    bra @loop
@done:
    rts
.endproc

; Token shift: diff = X_VEC[c] - STATE_P[c];
; even c: delta = diff >> 1; odd c: delta = (diff >> 1) + (diff >> 2);
; HID_VEC[c] = STATE_P[c] + delta; STATE_P[c] = X_VEC[c].
.proc token_shift_step
    .a16
    .i16
    ldx #$0000
    ldy #$0000
@loop:
    cpy z:DP_DMODEL
    bcs @done
    lda a:X_VEC,x
    sec
    sbc a:STATE_P,x
    cmp #$8000
    ror a
    sta z:DP_TMP0
    tya
    and #$0001
    beq @even
    lda z:DP_TMP0
    cmp #$8000
    ror a
    clc
    adc z:DP_TMP0
    sta z:DP_TMP0
@even:
    lda a:STATE_P,x
    clc
    adc z:DP_TMP0
    sta a:HID_VEC,x
    lda a:X_VEC,x
    sta a:STATE_P,x
    inx
    inx
    iny
    bra @loop
@done:
    rts
.endproc

; RMSNorm + int8 quantize: A = source i16 WRAM addr, X = length -> Q_VEC (i8).
; Matches #87 exact arithmetic.
.proc rmsnorm_quant
    .a16
    .i16
    sta z:DP_TMP0 ; src ptr
    stx z:DP_TMP1 ; len
    stz z:DP_SUM_LO
    stz z:DP_SUM_HI

    ; Point DP_PTR2 to LUT_SQ
    lda z:DP_LUTS_ADDR
    clc
    adc #LUT_SQ_OFF
    sta z:DP_PTR2
    sep #$20
    .a8
    lda z:DP_LUTS_BANK
    sta z:DP_PTR2+2
    rep #$20
    .a16

    ldx #$0000
    lda #$0000
    sta z:DP_TMP2 ; elem counter
@sq_loop:
    lda z:DP_TMP2
    cmp z:DP_TMP1
    bcs @sq_done
    ldy z:DP_TMP0
    lda a:$0000,y
    bpl :+
    eor #$ffff
    inc a
:
    lsr a
    lsr a
    lsr a
    cmp #128
    bcc :+
    lda #127
:
    asl a
    tay
    lda [DP_PTR2],y
    clc
    adc z:DP_SUM_LO
    sta z:DP_SUM_LO
    bcc :+
    inc z:DP_SUM_HI
:
    inc z:DP_TMP0
    inc z:DP_TMP0
    inc z:DP_TMP2
    bra @sq_loop

@sq_done:
    ; Restore src ptr: DP_TMP0 -= len*2
    lda z:DP_TMP1
    asl a
    sta z:DP_TMP3
    lda z:DP_TMP0
    sec
    sbc z:DP_TMP3
    sta z:DP_TMP0

    ; idx = min(sum_sq >> 13, 255)
    ; sum_sq = (DP_SUM_HI << 16) | DP_SUM_LO -> >> 13 = (DP_SUM_HI << 3) | (DP_SUM_LO >> 13)
    lda z:DP_SUM_HI
    asl a
    asl a
    asl a
    sta z:DP_TMP3
    lda z:DP_SUM_LO
    xba
    and #$00ff
    lsr a
    lsr a
    lsr a
    lsr a
    lsr a
    ora z:DP_TMP3
    cmp #256
    bcc :+
    lda #255
:
    tay
    lda z:DP_LUTS_ADDR
    clc
    adc #LUT_INVRMS_OFF
    sta z:DP_PTR2
    sep #$20
    .a8
    lda [DP_PTR2],y
    sta z:DP_INV_RMS
    stz z:DP_INV_RMS+1
    rep #$20
    .a16

    ; Quantize each channel
    ldx #$0000
@q_loop:
    cpx z:DP_TMP1
    bcs @done
    ldy z:DP_TMP0
    lda a:$0000,y
    sta z:DP_TMP3 ; original signed value
    bpl :+
    eor #$ffff
    inc a
:
    lsr a
    lsr a
    cmp #256
    bcc :+
    lda #255
:
    sep #$20
    .a8
    sta $4202
    lda z:DP_INV_RMS
    sta $4203
    nop
    nop
    nop
    nop
    lda $4217 ; >> 8
    cmp #128
    bcc :+
    lda #127
:
    ldy z:DP_TMP3
    bpl @q_pos
    eor #$ff
    inc a
@q_pos:
    sta a:Q_VEC,x
    rep #$20
    .a16
    inc z:DP_TMP0
    inc z:DP_TMP0
    inx
    bra @q_loop
@done:
    rts
.endproc

; ReLU^2 on HID_VEC[0..X] -> Q_VEC[0..X] (i8) using LUT_RELU2.
.proc relu2_hid_to_q
    .a16
    .i16
    stx z:DP_TMP1
    lda z:DP_LUTS_ADDR
    clc
    adc #LUT_RELU2_OFF
    sta z:DP_PTR2
    sep #$20
    .a8
    lda z:DP_LUTS_BANK
    sta z:DP_PTR2+2
    rep #$20
    .a16

    ldx #$0000
    lda #$0000
    sta z:DP_TMP2
@loop:
    lda z:DP_TMP2
    cmp z:DP_TMP1
    bcs @done
    lda a:HID_VEC,x
    beq @zero
    bmi @zero
    lsr a
    lsr a
    cmp #128
    bcc :+
    lda #127
:
    tay
    sep #$20
    .a8
    lda [DP_PTR2],y
    ldy z:DP_TMP2
    sta a:Q_VEC,y
    rep #$20
    .a16
    bra @next
@zero:
    sep #$20
    .a8
    ldy z:DP_TMP2
    lda #$00
    sta a:Q_VEC,y
    rep #$20
    .a16
@next:
    inx
    inx
    inc z:DP_TMP2
    bra @loop
@done:
    rts
.endproc

; Saturating add: X_VEC[0..X] = sat_i16(X_VEC + [A])
.proc add_sat_x
    .a16
    .i16
    sta z:DP_TMP0
    stx z:DP_TMP1
    ldx #$0000
    lda #$0000
    sta z:DP_TMP2
@loop:
    lda z:DP_TMP2
    cmp z:DP_TMP1
    bcs @done
    ldy z:DP_TMP0
    lda a:X_VEC,x
    clc
    adc a:$0000,y
    bvc @store
    ; Signed overflow: check sign of result (negative -> positive overflow -> $7FFF)
    bpl @neg_ovf
    lda #$7fff
    bra @store
@neg_ovf:
    lda #$8000
@store:
    sta a:X_VEC,x
    inc z:DP_TMP0
    inc z:DP_TMP0
    inx
    inx
    inc z:DP_TMP2
    bra @loop
@done:
    rts
.endproc

; Copy HID_VEC[0..DP_DMODEL] to Z_RAW_FAR / V_RAW_FAR.
.proc copy_hid_to_zraw
    .a16
    .i16
    lda z:DP_DMODEL
    asl a
    sta z:DP_TMP0
    ldx #$0000
@loop:
    cpx z:DP_TMP0
    bcs @done
    lda a:HID_VEC,x
    sta f:Z_RAW_FAR,x
    inx
    inx
    bra @loop
@done:
    rts
.endproc

.proc copy_hid_to_vraw
    .a16
    .i16
    lda z:DP_DMODEL
    asl a
    sta z:DP_TMP0
    ldx #$0000
@loop:
    cpx z:DP_TMP0
    bcs @done
    lda a:HID_VEC,x
    sta f:V_RAW_FAR,x
    inx
    inx
    bra @loop
@done:
    rts
.endproc

; minGRU update: for c in 0..DP_DMODEL:
;   g_idx = clamp(Z_RAW_FAR[c] >> 2, -128..127) + 128
;   z = sigmoid[g_idx]
;   t1 = smul_i16_u8_shr8(STATE_H[c], 255 - z)
;   t2 = smul_i16_u8_shr8(V_RAW_FAR[c], z)
;   h_new = sat_i16(t1 + t2); STATE_H[c] = h_new; HID_VEC[c] = h_new
.proc mingru_update_step
    .a16
    .i16
    lda z:DP_LUTS_ADDR
    clc
    adc #LUT_SIGMOID_OFF
    sta z:DP_PTR2
    sep #$20
    .a8
    lda z:DP_LUTS_BANK
    sta z:DP_PTR2+2
    rep #$20
    .a16

    ldx #$0000
    lda #$0000
    sta z:DP_TMP5 ; channel counter
@loop:
    lda z:DP_TMP5
    cmp z:DP_DMODEL
    bcc @body
    rts
@body:
    lda f:Z_RAW_FAR,x
    cmp #$8000
    ror a
    cmp #$8000
    ror a
    clc
    adc #128
    bpl :+
    lda #$0000
    bra @sig_ok
:
    cmp #256
    bcc @sig_ok
    lda #255
@sig_ok:
    tay
    sep #$20
    .a8
    lda [DP_PTR2],y
    sta z:DP_TMP0 ; z
    lda #255
    sec
    sbc z:DP_TMP0
    sta z:DP_TMP1 ; 255 - z
    rep #$20
    .a16

    ; t1 = smul_i16_u8_shr8(STATE_H[x], 255 - z)
    lda a:STATE_H,x
    ldy z:DP_TMP1
    jsr smul_i16_u8_shr8
    sta z:DP_TMP2

    ; t2 = smul_i16_u8_shr8(V_RAW_FAR[x], z)
    lda f:V_RAW_FAR,x
    ldy z:DP_TMP0
    jsr smul_i16_u8_shr8
    clc
    adc z:DP_TMP2
    bvc @st_h
    bpl @h_neg
    lda #$7fff
    bra @st_h
@h_neg:
    lda #$8000
@st_h:
    sta a:STATE_H,x
    sta a:HID_VEC,x
    inx
    inx
    inc z:DP_TMP5
    bra @loop
.endproc

; Signed i16 A * unsigned u8 (Y low byte) >> 8, matching #87 exact arithmetic.
.proc smul_i16_u8_shr8
    .a16
    .i16
    sta z:DP_TMP3
    bit #$8000
    beq @pos
    eor #$ffff
    inc a
@pos:
    sta z:DP_TMP4 ; mag
    sep #$20
    .a8
    tya
    sta $4202
    lda z:DP_TMP4
    sta $4203
    nop
    nop
    nop
    nop
    lda $4217 ; p_lo = (mag_lo * w) >> 8
    sta z:DP_SIGN
    tya
    sta $4202
    lda z:DP_TMP4+1
    sta $4203
    nop
    nop
    nop
    nop
    rep #$20
    .a16
    lda z:DP_SIGN
    and #$00ff
    clc
    adc $4216
    ldy z:DP_TMP3
    bpl @ret
    eor #$ffff
    inc a
@ret:
    rts
.endproc

; ============================================================================
; T3 Gray-code table builder (#87):
; A = activation i8 WRAM addr, X = cols (multiple of 3, <= 192).
; Writes 27 signed 16-bit entries (54 bytes, padded to 64 bytes/group) at T3_TABLES ($1000+).
; ============================================================================
.proc t3_build_tables
    .a16
    .i16
    sta z:DP_IN_ADDR
    stx z:DP_COLS
    stz z:DP_BIAS

    ; Compute groups = cols / 3
    ldx #$0000
    lda z:DP_COLS
@div3:
    beq @div_done
    inx
    sec
    sbc #$0003
    bra @div3
@div_done:
    stx z:DP_GROUPS

    lda #T3_TABLES
    sta z:DP_TMP2 ; current group table base
    stz z:DP_COL  ; group index
    ldy z:DP_IN_ADDR

@grp_loop:
    lda z:DP_COL
    cmp z:DP_GROUPS
    bcc @grp_body
    rts
@grp_body:
    ; Load 3 signed i8 activations -> DP_T0, DP_T1, DP_T2 (sign-extended i16)
    sep #$20
    .a8
    lda a:$0000,y
    rep #$20
    .a16
    and #$00ff
    bit #$0080
    beq :+
    ora #$ff00
:
    sta z:DP_T0
    iny

    sep #$20
    .a8
    lda a:$0000,y
    rep #$20
    .a16
    and #$00ff
    bit #$0080
    beq :+
    ora #$ff00
:
    sta z:DP_T1
    iny

    sep #$20
    .a8
    lda a:$0000,y
    rep #$20
    .a16
    and #$00ff
    bit #$0080
    beq :+
    ora #$ff00
:
    sta z:DP_T2
    iny
    phy

    ; Build 27 Gray-code partial sums matching patterns_t3() in #87:
    ; Start at [-1, -1, -1] = -(T0 + T1 + T2)
    ldx z:DP_TMP2
    lda #$0000
    sec
    sbc z:DP_T0
    sec
    sbc z:DP_T1
    sec
    sbc z:DP_T2

    ; Gray walk (exact same 26 single-lane steps as #87 patterns_t3):
    ; Block 0 (lane 2 = -1):
    sta a:$00,x       ; 0: (-1,-1,-1)
    clc
    adc z:DP_T0
    sta a:$02,x       ; 1: ( 0,-1,-1)
    clc
    adc z:DP_T0
    sta a:$04,x       ; 2: ( 1,-1,-1)
    clc
    adc z:DP_T1
    sta a:$06,x       ; 3: ( 1, 0,-1)
    sec
    sbc z:DP_T0
    sta a:$08,x       ; 4: ( 0, 0,-1)
    sec
    sbc z:DP_T0
    sta a:$0a,x       ; 5: (-1, 0,-1)
    clc
    adc z:DP_T1
    sta a:$0c,x       ; 6: (-1, 1,-1)
    clc
    adc z:DP_T0
    sta a:$0e,x       ; 7: ( 0, 1,-1)
    clc
    adc z:DP_T0
    sta a:$10,x       ; 8: ( 1, 1,-1)

    ; Block 1 (lane 2 = 0, reverse order):
    clc
    adc z:DP_T2
    sta a:$12,x       ; 9: ( 1, 1, 0)
    sec
    sbc z:DP_T0
    sta a:$14,x       ; 10: ( 0, 1, 0)
    sec
    sbc z:DP_T0
    sta a:$16,x       ; 11: (-1, 1, 0)
    sec
    sbc z:DP_T1
    sta a:$18,x       ; 12: (-1, 0, 0)
    clc
    adc z:DP_T0
    sta a:$1a,x       ; 13: ( 0, 0, 0)
    clc
    adc z:DP_T0
    sta a:$1c,x       ; 14: ( 1, 0, 0)
    sec
    sbc z:DP_T1
    sta a:$1e,x       ; 15: ( 1,-1, 0)
    sec
    sbc z:DP_T0
    sta a:$20,x       ; 16: ( 0,-1, 0)
    sec
    sbc z:DP_T0
    sta a:$22,x       ; 17: (-1,-1, 0)

    ; Block 2 (lane 2 = +1, forward order):
    clc
    adc z:DP_T2
    sta a:$24,x       ; 18: (-1,-1, 1)
    clc
    adc z:DP_T0
    sta a:$26,x       ; 19: ( 0,-1, 1)
    clc
    adc z:DP_T0
    sta a:$28,x       ; 20: ( 1,-1, 1)
    clc
    adc z:DP_T1
    sta a:$2a,x       ; 21: ( 1, 0, 1)
    sec
    sbc z:DP_T0
    sta a:$2c,x       ; 22: ( 0, 0, 1)
    sec
    sbc z:DP_T0
    sta a:$2e,x       ; 23: (-1, 0, 1)
    clc
    adc z:DP_T1
    sta a:$30,x       ; 24: (-1, 1, 1)
    clc
    adc z:DP_T0
    sta a:$32,x       ; 25: ( 0, 1, 1)
    clc
    adc z:DP_T0
    sta a:$34,x       ; 26: ( 1, 1, 1)

    ply
    lda z:DP_TMP2
    clc
    adc #64
    sta z:DP_TMP2
    inc z:DP_COL
    jmp @grp_loop
.endproc

; ============================================================================
; T3 Matrix-Vector Multiply + Per-Row Scale (#104 + #94):
; A = weight descriptor slot, Y = output i16 WRAM addr.
; Weight bytes stored tightly as [rows, groups] (row-major: row * groups + g).
; Uses T3_TABLES prebuilt by t3_build_tables.
; ============================================================================
.proc t3_matvec_scaled
    .a16
    .i16
    sty z:DP_OUT_ADDR
    jsr load_desc_ptr0

    ; Load scale pointer into DP_PTR1 if DP_SCALE_SL != $FF
    lda z:DP_SCALE_SL
    cmp #$00ff
    beq @no_scale_ptr
    jsr load_desc_ptr1
@no_scale_ptr:
    ; Compute groups = DP_COLS / 3
    ldx #$0000
    lda z:DP_COLS
@d3:
    beq @d3_done
    inx
    sec
    sbc #$0003
    bra @d3
@d3_done:
    stx z:DP_GROUPS

    stz z:DP_ROW
@row_loop:
    lda z:DP_ROW
    cmp z:DP_ROWS
    bcc @row_body
    rts
@row_body:
    stz z:DP_ACC0
    stz z:DP_ACC2
    lda #T3_TABLES
    sta z:DP_TMP2
    ldy #$0000
@g_loop:
    cpy z:DP_GROUPS
    bcs @g_done
    sep #$20
    .a8
    lda [DP_PTR0],y
    rep #$20
    .a16
    and #$00ff
    clc
    adc z:DP_TMP2
    tax
    lda a:$0000,x
    clc
    adc z:DP_ACC0
    sta z:DP_ACC0
    ; Advance table base by 64
    lda z:DP_TMP2
    clc
    adc #64
    sta z:DP_TMP2
    iny
    bra @g_loop

@g_done:
    ; Advance DP_PTR0 by DP_GROUPS
    lda z:DP_PTR0
    clc
    adc z:DP_GROUPS
    sta z:DP_PTR0

    ; Sign-extend 16-bit DP_ACC0 to 32-bit (DP_ACC0, DP_ACC2)
    lda z:DP_ACC0
    bpl @acc_pos
    lda #$ffff
    bra @acc_hi
@acc_pos:
    lda #$0000
@acc_hi:
    sta z:DP_ACC2

    jsr finalize_row_scale_store
    inc z:DP_ROW
    jmp @row_loop
.endproc

; ============================================================================
; Int8 Matrix-Vector Multiply + Per-Row Scale (#104 + #94):
; A = weight descriptor slot, X = activation i8 WRAM addr, Y = output i16 WRAM addr.
; Weight bytes stored row-major [rows, cols] in i8. 32-bit signed accumulator.
; ============================================================================
.proc i8_matvec_scaled
    .a16
    .i16
    stx z:DP_IN_ADDR
    sty z:DP_OUT_ADDR
    jsr load_desc_ptr0

    lda z:DP_SCALE_SL
    cmp #$00ff
    beq @no_sc
    jsr load_desc_ptr1
@no_sc:
    stz z:DP_ROW
@row_loop:
    lda z:DP_ROW
    cmp z:DP_ROWS
    bcc @row_body
    rts
@row_body:
    stz z:DP_ACC0
    stz z:DP_ACC2
    ldy #$0000
    ldx z:DP_IN_ADDR
@c_loop:
    cpy z:DP_COLS
    bcs @c_done
    ; Signed i8 [DP_PTR0],y * signed i8 a:$0000,x -> add to 32-bit DP_ACC0..DP_ACC2
    sep #$20
    .a8
    lda [DP_PTR0],y
    sta z:DP_TMP0 ; w
    lda a:$0000,x
    sta z:DP_TMP1 ; a
    ; Sign flag = (w ^ a) & $80
    eor z:DP_TMP0
    sta z:DP_SIGN
    lda z:DP_TMP0
    bpl :+
    eor #$ff
    inc a
:
    sta $4202
    lda z:DP_TMP1
    bpl :+
    eor #$ff
    inc a
:
    sta $4203
    nop
    nop
    nop
    nop
    rep #$20
    .a16
    lda $4216
    sta z:DP_TMP2
    lda z:DP_SIGN
    and #$0080
    beq @pos_prod
    ; Negative product: sign-extend negate into 32-bit add
    lda z:DP_TMP2
    beq @next_c ; product == 0
    eor #$ffff
    inc a
    clc
    adc z:DP_ACC0
    sta z:DP_ACC0
    lda #$ffff
    adc z:DP_ACC2
    sta z:DP_ACC2
    bra @next_c
@pos_prod:
    lda z:DP_TMP2
    clc
    adc z:DP_ACC0
    sta z:DP_ACC0
    bcc @next_c
    inc z:DP_ACC2
@next_c:
    inx
    iny
    bra @c_loop

@c_done:
    lda z:DP_PTR0
    clc
    adc z:DP_COLS
    sta z:DP_PTR0

    jsr finalize_row_scale_store
    inc z:DP_ROW
    jmp @row_loop
.endproc

; Apply either per-row (num: u16, shift: u8) from DP_PTR1[row*3] or (num=1, shift=DP_SHIFT),
; call scale_acc32_to_i16, and store to DP_OUT_ADDR[row*2].
.proc finalize_row_scale_store
    .a16
    .i16
    lda z:DP_SCALE_SL
    cmp #$00ff
    beq @unscaled
    ; Read 3-byte scale entry from DP_PTR1 at offset row * 3
    lda z:DP_ROW
    asl a
    clc
    adc z:DP_ROW
    tay
    lda [DP_PTR1],y
    sta z:DP_NUM
    iny
    iny
    sep #$20
    .a8
    lda [DP_PTR1],y
    sta z:DP_RSHIFT
    stz z:DP_RSHIFT+1
    rep #$20
    .a16
    bra @do_scale
@unscaled:
    lda #$0001
    sta z:DP_NUM
    lda z:DP_SHIFT
    sta z:DP_RSHIFT
@do_scale:
    jsr scale_acc32_to_i16
    ldy z:DP_OUT_ADDR
    sta a:$0000,y
    inc z:DP_OUT_ADDR
    inc z:DP_OUT_ADDR
    rts
.endproc

; ============================================================================
; Bit-exact 32x16 -> 48-bit signed multiply + rounding (#94) + clamp to i16.
; Inputs: DP_ACC0..DP_ACC2 (signed i32), DP_NUM (u16), DP_RSHIFT (u8 0..24), DP_ROUNDING.
; Output: A = clamped signed i16.
; ============================================================================
.proc scale_acc32_to_i16
    .a16
    .i16
    ; 1. Extract sign and unsigned 32-bit magnitude into DP_M0..DP_M2
    stz z:DP_SIGN
    lda z:DP_ACC2
    bpl @pos_acc
    lda #$0001
    sta z:DP_SIGN
    ; Negate 32-bit DP_ACC0..DP_ACC2 -> DP_M0..DP_M2
    lda z:DP_ACC0
    eor #$ffff
    clc
    adc #$0001
    sta z:DP_M0
    lda z:DP_ACC2
    eor #$ffff
    adc #$0000
    sta z:DP_M2
    bra @do_mul
@pos_acc:
    lda z:DP_ACC0
    sta z:DP_M0
    lda z:DP_ACC2
    sta z:DP_M2

@do_mul:
    ; 2. Unsigned 32x16 -> 48-bit multiply: DP_PROD0..DP_PROD4 = DP_M * DP_NUM
    jmp scale_acc32_mul_clean
.endproc

.proc scale_acc32_mul_clean
    .a16
    .i16
    stz z:DP_PROD0
    stz z:DP_PROD2
    stz z:DP_PROD4
    stz z:DP_TMP4 ; i = 0..3
@loop:
    ldx z:DP_TMP4
    cpx #$0004
    bcs @mul_done
    ; Part A: M[i] * NUM_LO added at byte offset i
    sep #$20
    .a8
    lda z:DP_M0,x
    sta $4202
    lda z:DP_NUM
    sta $4203
    nop
    nop
    nop
    nop
    rep #$20
    .a16
    lda $4216
    jsr add16_to_prod_at_x

    ; Part B: M[i] * NUM_HI added at byte offset i + 1
    ldx z:DP_TMP4
    sep #$20
    .a8
    lda z:DP_M0,x
    sta $4202
    lda z:DP_NUM+1
    sta $4203
    nop
    nop
    nop
    nop
    rep #$20
    .a16
    lda $4216
    inx
    jsr add16_to_prod_at_x

    inc z:DP_TMP4
    bra @loop

@mul_done:
    ; 3. If DP_SIGN != 0, two's-complement negate 48-bit DP_PROD0..DP_PROD4
    lda z:DP_SIGN
    beq @signed_ok
    lda z:DP_PROD0
    eor #$ffff
    clc
    adc #$0001
    sta z:DP_PROD0
    lda z:DP_PROD2
    eor #$ffff
    adc #$0000
    sta z:DP_PROD2
    lda z:DP_PROD4
    eor #$ffff
    adc #$0000
    sta z:DP_PROD4

@signed_ok:
    ; 4. Arithmetic right shift 48-bit DP_PROD by DP_RSHIFT with exact rounding (#94)
    stz z:DP_STICKY
    lda z:DP_RSHIFT
    and #$00ff
    beq @clamp
    tax
@sh_loop:
    cpx #$0001
    beq @last_shift
    ; Arithmetic shift right 1 bit, folding carry-out into DP_STICKY
    lda z:DP_PROD4
    cmp #$8000
    ror z:DP_PROD4
    ror z:DP_PROD2
    ror z:DP_PROD0
    bcc :+
    lda #$0001
    sta z:DP_STICKY
:
    dex
    bra @sh_loop

@last_shift:
    lda z:DP_PROD4
    cmp #$8000
    ror z:DP_PROD4
    ror z:DP_PROD2
    ror z:DP_PROD0
    ; Carry now holds the half bit!
    bcc @clamp ; half bit is 0 -> no rounding up under any rule!
    lda z:DP_ROUNDING
    cmp #$0002 ; FloorShift -> never round up
    beq @clamp
    cmp #$0000 ; HalfUpCarry -> always round up when half bit == 1
    beq @round_up
    ; HalfEven (1): round up iff STICKY != 0 OR (DP_PROD0 & 1) != 0
    lda z:DP_STICKY
    bne @round_up
    lda z:DP_PROD0
    and #$0001
    beq @clamp
@round_up:
    lda z:DP_PROD0
    clc
    adc #$0001
    sta z:DP_PROD0
    lda z:DP_PROD2
    adc #$0000
    sta z:DP_PROD2
    lda z:DP_PROD4
    adc #$0000
    sta z:DP_PROD4

@clamp:
    ; 5. Clamp 48-bit signed DP_PROD0..DP_PROD4 to signed 16-bit [-32768..+32767]
    lda z:DP_PROD4
    bmi @chk_neg
    ; Non-negative: must have PROD4==0, PROD2==0, PROD0 < $8000
    bne @sat_max
    lda z:DP_PROD2
    bne @sat_max
    lda z:DP_PROD0
    bmi @sat_max
    rts
@sat_max:
    lda #$7fff
    rts
@chk_neg:
    ; Negative: must have PROD4==$FFFF, PROD2==$FFFF, PROD0 >= $8000 (bit 15 == 1)
    cmp #$ffff
    bne @sat_min
    lda z:DP_PROD2
    cmp #$ffff
    bne @sat_min
    lda z:DP_PROD0
    bpl @sat_min
    rts
@sat_min:
    lda #$8000
    rts
.endproc

; Add 16-bit unsigned A into 48-bit DP_PROD0..5 starting at byte offset X (0..4).
.proc add16_to_prod_at_x
    .a16
    .i16
    clc
    adc z:DP_PROD0,x
    sta z:DP_PROD0,x
    bcc @done
    inx
    inx
    sep #$20
    .a8
@carry:
    cpx #$0006
    bcs @cdone
    inc z:DP_PROD0,x
    bne @cdone
    inx
    bra @carry
@cdone:
    rep #$20
    .a16
@done:
    rts
.endproc

; ============================================================================
; Family 0 Helpers: KV cache store & 1-head static-scale attention
; ============================================================================
.proc quant_hid_to_attn_q
    .a16
    .i16
    ldx #$0000
    ldy #$0000
@loop:
    cpy z:DP_DMODEL
    bcs @done
    lda a:HID_VEC,x
    cmp #$8000
    ror a
    cmp #$8000
    ror a
    jsr clamp_i8
    phx
    tyx
    sep #$20
    .a8
    lda z:DP_TMP0
    sta f:ATTN_Q_FAR,x
    rep #$20
    .a16
    plx
    inx
    inx
    iny
    bra @loop
@done:
    rts
.endproc

; A = KV_K_CACHE or KV_V_CACHE; stores clamp(HID_VEC[c] >> 2, -127..127) at cache + kv_pos * d_model
.proc store_hid_to_kv
    .a16
    .i16
    sta z:DP_TMP4
    sep #$20
    .a8
    lda z:DP_KV_POS
    sta $4202
    lda z:DP_DMODEL
    sta $4203
    nop
    nop
    nop
    nop
    rep #$20
    .a16
    lda $4216
    clc
    adc z:DP_TMP4
    sta z:DP_TMP4 ; dest addr

    ldx #$0000
    ldy #$0000
@loop:
    cpy z:DP_DMODEL
    bcs @done
    lda a:HID_VEC,x
    cmp #$8000
    ror a
    cmp #$8000
    ror a
    jsr clamp_i8
    phy
    tya
    clc
    adc z:DP_TMP4
    tay
    sep #$20
    .a8
    lda z:DP_TMP0 ; clamp_i8 puts result in A & DP_TMP0
    sta a:$0000,y
    rep #$20
    .a16
    ply
    inx
    inx
    iny
    bra @loop
@done:
    rts
.endproc

; Clamp signed i16 A to [-127..+127], returning byte in A (low byte) and DP_TMP0.
.proc clamp_i8
    .a16
    .i16
    bit #$8000
    bne @neg
    cmp #128
    bcc @ok
    lda #127
    bra @ok
@neg:
    cmp #$ff81 ; -127
    bcs @ok
    lda #$ff81
@ok:
    sta z:DP_TMP0
    rts
.endproc

; Static-scale 1-head int8 attention over positions 0..=DP_KV_POS (matches #87 attention kernel!).
; Writes output i16[0..d_model] into HID_VEC.
.proc static_attn_over_kv
    .a16
    .i16
    lda z:DP_KV_POS
    inc a
    sta z:DP_TMP5 ; n_keys = kv_pos + 1
    lda #$8000
    sta z:DP_BEST_VAL ; max_score

    ; Pass 1: score[k] = sum_c (Q[c] * K[k][c])
    stz z:DP_ROW ; key index
    lda #KV_K_CACHE
    sta z:DP_TMP4 ; k row ptr
@k_loop:
    lda z:DP_ROW
    cmp z:DP_TMP5
    bcc :+
    jmp @k_done
:
    stz z:DP_ACC0
    ldy #$0000
@d_loop:
    cpy z:DP_DMODEL
    bcs @d_done
    tyx
    sep #$20
    .a8
    lda f:ATTN_Q_FAR,x
    sta z:DP_TMP0
    rep #$20
    .a16
    tya
    clc
    adc z:DP_TMP4
    tax
    sep #$20
    .a8
    lda a:$0000,x
    sta z:DP_TMP1
    eor z:DP_TMP0
    sta z:DP_SIGN
    lda z:DP_TMP0
    bpl :+
    eor #$ff
    inc a
:
    sta $4202
    lda z:DP_TMP1
    bpl :+
    eor #$ff
    inc a
:
    sta $4203
    nop
    nop
    nop
    nop
    rep #$20
    .a16
    lda $4216
    sta z:DP_TMP2
    lda z:DP_SIGN
    and #$0080
    beq @d_add
    lda z:DP_TMP2
    eor #$ffff
    inc a
    bra @d_add2
@d_add:
    lda z:DP_TMP2
@d_add2:
    clc
    adc z:DP_ACC0
    sta z:DP_ACC0
    iny
    bra @d_loop
@d_done:
    lda z:DP_ROW
    asl a
    tax
    lda z:DP_ACC0
    sta f:ATTN_SC_FAR,x
    ; Signed max comparison: if ACC0 > BEST_VAL
    sec
    sbc z:DP_BEST_VAL
    bvs @mv_ovf
    bmi @not_max
    beq @not_max
    bra @set_max
@mv_ovf:
    bpl @not_max
@set_max:
    lda z:DP_ACC0
    sta z:DP_BEST_VAL
@not_max:
    lda z:DP_TMP4
    clc
    adc z:DP_DMODEL
    sta z:DP_TMP4
    inc z:DP_ROW
    jmp @k_loop

@k_done:
    ; Pass 2: weights[k] = exp[max(0, ((score[k] - max_score) >> 4) + 255)]
    lda z:DP_LUTS_ADDR
    clc
    adc #LUT_EXP_OFF
    sta z:DP_PTR2
    sep #$20
    .a8
    lda z:DP_LUTS_BANK
    sta z:DP_PTR2+2
    rep #$20
    .a16

    stz z:DP_ROW
@w_loop:
    lda z:DP_ROW
    cmp z:DP_TMP5
    bcs @w_done
    asl a
    tax
    lda f:ATTN_SC_FAR,x
    sec
    sbc z:DP_BEST_VAL
    cmp #$8000
    ror a
    cmp #$8000
    ror a
    cmp #$8000
    ror a
    cmp #$8000
    ror a
    clc
    adc #255
    bpl :+
    lda #$0000
:
    tay
    sep #$20
    .a8
    lda [DP_PTR2],y
    ldx z:DP_ROW
    sta f:ATTN_WT_FAR,x
    rep #$20
    .a16
    inc z:DP_ROW
    bra @w_loop

@w_done:
    ; Pass 3: HID_VEC[lane] = sum_k sign(V[k][lane]) * ((|V[k][lane]| * w[k]) >> 4)
    stz z:DP_COL ; lane
@l_loop:
    lda z:DP_COL
    cmp z:DP_DMODEL
    bcc @l_body
    rts
@l_body:
    stz z:DP_ACC0
    stz z:DP_ROW
    lda #KV_V_CACHE
    clc
    adc z:DP_COL
    sta z:DP_TMP4
@vk_loop:
    lda z:DP_ROW
    cmp z:DP_TMP5
    bcs @vk_done
    tax
    sep #$20
    .a8
    lda f:ATTN_WT_FAR,x
    beq @vk_next8
    sta $4202
    ldy z:DP_TMP4
    lda a:$0000,y
    sta z:DP_SIGN
    bpl :+
    eor #$ff
    inc a
:
    sta $4203
    nop
    nop
    nop
    nop
    rep #$20
    .a16
    lda $4216
    lsr a
    lsr a
    lsr a
    lsr a
    sta z:DP_TMP2
    lda z:DP_SIGN
    and #$0080
    beq @vk_add
    lda z:DP_TMP2
    eor #$ffff
    inc a
    bra @vk_add2
@vk_add:
    lda z:DP_TMP2
@vk_add2:
    clc
    adc z:DP_ACC0
    sta z:DP_ACC0
    bra @vk_next16
@vk_next8:
    rep #$20
    .a16
@vk_next16:
    lda z:DP_TMP4
    clc
    adc z:DP_DMODEL
    sta z:DP_TMP4
    inc z:DP_ROW
    bra @vk_loop
@vk_done:
    lda z:DP_COL
    asl a
    tax
    lda z:DP_ACC0
    sta a:HID_VEC,x
    inc z:DP_COL
    jmp @l_loop
.endproc

; ============================================================================
; Argmax helpers
; ============================================================================

; Argmax over OUT_LOGITS[0..X] -> DP_BEST_IDX, DP_BEST_VAL.
.proc argmax_logits
    .a16
    .i16
    lda #OUT_LOGITS
    jmp argmax_vec
.endproc

; Argmax over i16 vector at WRAM A of length X -> DP_BEST_IDX, DP_BEST_VAL.
.proc argmax_vec
    .a16
    .i16
    sta z:DP_TMP0
    stx z:DP_TMP1
    stz z:DP_BEST_IDX
    ldy z:DP_TMP0
    lda a:$0000,y
    sta z:DP_BEST_VAL
    lda #$0001
    sta z:DP_TMP2
    inc z:DP_TMP0
    inc z:DP_TMP0
@loop:
    lda z:DP_TMP2
    cmp z:DP_TMP1
    bcs @done
    ldy z:DP_TMP0
    lda a:$0000,y
    sta z:DP_TMP3
    sec
    sbc z:DP_BEST_VAL
    bvs @ovf
    bmi @next
    beq @next
    bra @take
@ovf:
    bpl @next
@take:
    lda z:DP_TMP3
    sta z:DP_BEST_VAL
    lda z:DP_TMP2
    sta z:DP_BEST_IDX
@next:
    inc z:DP_TMP0
    inc z:DP_TMP0
    inc z:DP_TMP2
    bra @loop
@done:
    rts
.endproc

; Compute argmax AND second-best signed i16 over OUT_LOGITS[0..X] (X >= 2).
.proc argmax_and_second_logits
    .a16
    .i16
    stx z:DP_TMP1
    stz z:DP_BEST_IDX
    lda a:OUT_LOGITS
    sta z:DP_BEST_VAL
    lda #$8000
    sta z:DP_SEC_VAL
    lda #(OUT_LOGITS + 2)
    sta z:DP_TMP0
    lda #$0001
    sta z:DP_TMP2
@loop:
    lda z:DP_TMP2
    cmp z:DP_TMP1
    bcs @done
    ldy z:DP_TMP0
    lda a:$0000,y
    sta z:DP_TMP3
    ; Compare val > best
    sec
    sbc z:DP_BEST_VAL
    bvs @b_ovf
    bmi @chk_sec
    beq @chk_sec
    bra @new_best
@b_ovf:
    bpl @chk_sec
@new_best:
    lda z:DP_BEST_VAL
    sta z:DP_SEC_VAL
    lda z:DP_TMP3
    sta z:DP_BEST_VAL
    lda z:DP_TMP2
    sta z:DP_BEST_IDX
    bra @next
@chk_sec:
    lda z:DP_TMP3
    sec
    sbc z:DP_SEC_VAL
    bvs @s_ovf
    bmi @next
    beq @next
    bra @new_sec
@s_ovf:
    bpl @next
@new_sec:
    lda z:DP_TMP3
    sta z:DP_SEC_VAL
@next:
    inc z:DP_TMP0
    inc z:DP_TMP0
    inc z:DP_TMP2
    bra @loop
@done:
    rts
.endproc

.segment "HEADER"
    .byte "TOKENS4SNES PKG RUN  " ; 21 bytes
.if BOARD_MAP = 0
    .byte $20 ; LoROM SlowROM
    .byte $00 ; ROM only
    .byte $08 ; 256 KiB
    .byte $00 ; no SRAM
.elseif BOARD_MAP = 1
    .byte $31 ; HiROM FastROM
    .byte $02 ; ROM + RAM + Battery
    .byte $0c ; 4 MiB
    .byte $05 ; 32 KiB SRAM
.else
    .byte $35 ; ExHiROM FastROM
    .byte $02 ; ROM + RAM + Battery
    .byte $0d ; 6 MiB (8 MiB header code)
    .byte $05 ; 32 KiB SRAM
.endif
    .byte $01 ; NTSC North America
    .byte $00 ; developer
    .byte $00 ; version
    .word $ffff, $0000 ; checksum fixed by pack

.segment "VECTORS"
    .word $0000, $0000, irq_handler, irq_handler, irq_handler, nmi_handler, $0000, irq_handler
    .word $0000, $0000, irq_handler, $0000, irq_handler, nmi_handler, reset, irq_handler

.if BOARD_MAP = 2
; Synchronized mirror header/vectors at file 0x00FFC0 for ExHiROM Snes9x/Mesen-S compatibility (#105).
.segment "FASTHEADER"
    .byte "TOKENS4SNES PKG RUN  "
    .byte $35
    .byte $02
    .byte $0d
    .byte $05
    .byte $01
    .byte $00
    .byte $00
    .word $ffff, $0000

.segment "FASTVECTORS"
    .word $0000, $0000, irq_handler, irq_handler, irq_handler, nmi_handler, $0000, irq_handler
    .word $0000, $0000, irq_handler, $0000, irq_handler, nmi_handler, reset, irq_handler
.endif
