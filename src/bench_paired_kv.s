; Native 65816 paired query-head shared K/V load benchmark (#45).
; Compares serial 2-head attention against paired shared-K/V 2-head attention
; on canonical 68-byte packed KV slots in stock WRAM ($7E:4000+), using the
; exact 1,600-byte paired workspace ($7F:D600..$7F:DC3F) from paired_placement.inc.
;
; Build flags (-D):
;   FAST_ROM=0 : LoROM SlowROM ($20)
;   FAST_ROM=1 : LoROM FastROM ($30, MEMSEL=1, JML $80:xxxx)
;   LIVE_NMI=0 : Quiet forced-blank timing
;   LIVE_NMI=1 : Live Mode 1 display + VBlank NMI + joypad polling + cancel check
;
; Mode-7 safe: never writes $211B-$2120 or $210D/$210E. Uses 5A22 $4202/$4203 multiplies.

.p816
.smart

.ifndef FAST_ROM
FAST_ROM = 0
.endif

.ifndef LIVE_NMI
LIVE_NMI = 0
.endif

; Direct page ($0000..$00FF)
DP_NKEYS    = $00   ; number of causal keys (1..256)
DP_POS      = $02   ; current key position (0..nkeys-1)
DP_SLOT     = $04   ; byte offset in bank $7E ($4000 + pos*68)
DP_GROUP    = $06   ; KV group (0..3)
DP_SIDE     = $08   ; head side (0 or 1)
DP_Q_OFF    = $0a   ; query offset for current side
DP_K_OFF    = $0c   ; K lane base inside 68-byte slot
DP_V_OFF    = $0e   ; V lane base inside 68-byte slot
DP_ACC_L    = $10   ; signed 16-bit dot accumulator (left / serial)
DP_ACC_R    = $12   ; signed 16-bit dot accumulator (right)
DP_MAX_L    = $14   ; max score left
DP_MAX_R    = $16   ; max score right
DP_TOT_L0   = $18   ; 32-bit softmax denominator left
DP_TOT_L2   = $1a
DP_TOT_R0   = $1c   ; 32-bit softmax denominator right
DP_TOT_R2   = $1e
DP_MQ       = $20   ; query mantissa (u8)
DP_EQ       = $21   ; query shift (u8)
DP_MK       = $22   ; key mantissa (u8)
DP_EK       = $23   ; key shift (u8)
DP_MV       = $24   ; value mantissa (u8)
DP_EV       = $25   ; value shift (u8)
DP_MINEV    = $26   ; minimum non-zero ev across keys (init 255)
DP_SIGN     = $28
DP_TMP0     = $2a
DP_TMP1     = $2c
DP_TMP2     = $2e
DP_TMP3     = $30
DP_TMP4     = $32
DP_TMP5     = $34
DP_NMI_CNT  = $36   ; 16-bit VBlank counter
DP_CANCEL   = $38   ; joypad B-cancel latch
DP_DIV_N0   = $3a   ; 32-bit dividend / quotient
DP_DIV_N2   = $3c
DP_DIV_D0   = $3e   ; 32-bit divisor
DP_DIV_D2   = $40
DP_DIV_R0   = $42   ; 32-bit remainder
DP_DIV_R2   = $44
DP_WL       = $46   ; weighted value multiplier left (u16)
DP_WR       = $48   ; weighted value multiplier right (u16)
DP_LANE     = $4a
DP_SH_LO    = $4c   ; 32-bit shift temp
DP_SH_HI    = $4e
DP_READS_S  = $50   ; 32-bit logical KV read byte counter (serial)
DP_READS_S2 = $52
DP_READS_P  = $54   ; 32-bit logical KV read byte counter (paired)
DP_READS_P2 = $56
DP_STAMP_IX = $58

; Atomic 7-byte timing stamps at $0080..$00EF (up to 16 stamps)
STAMP_BASE  = $0080

; Stack ($0100..$01FF)
CANARY_ADDR = $01b0
CANARY_VAL  = $ac35

; Status & outputs ($0200..$02FF)
STATUS_DONE    = $0200
STATUS_FAULT   = $0201
STATUS_PBR     = $0202
STATUS_NMIS    = $0204 ; u16 live NMIs during paired run
STATUS_READS_S = $0208 ; u32 serial logical KV bytes read
STATUS_READS_P = $020c ; u32 paired logical KV bytes read
OUT_SER_L      = $0210 ; 8 i16 = 16 B (serial head 0 lanes)
OUT_SER_R      = $0220 ; 8 i16 = 16 B (serial head 1 lanes)
OUT_PAR_L      = $0230 ; 8 i16 = 16 B (paired head 0 lanes)
OUT_PAR_R      = $0240 ; 8 i16 = 16 B (paired head 1 lanes)
OUT_SER_N1     = $0250 ; 16+16 B (n=1 serial)
OUT_PAR_N1     = $0270 ; 16+16 B (n=1 paired)
OUT_SER_N50    = $0290 ; 16+16 B (n=50 serial)
OUT_PAR_N50    = $02b0 ; 16+16 B (n=50 paired)

; Low-WRAM query buffer & serial single-head working arrays ($0300..$09FF)
QUERY_BUF   = $0300 ; 64 i8 + 2 B (mq, eq) = 66 B
SER_SCORES  = $0400 ; 256 i16 = 512 B (serial single-head score/prob buffer)
SER_MV      = $0600 ; 256 u8 = 256 B (serial scale cache)
SER_EV      = $0700 ; 256 u8 = 256 B
SER_ACC     = $0800 ; 8 i32 = 32 B (serial single-head AV accumulators)

; Canonical stock WRAM packed KV cache ($7E:4000..$7E:83FF, 256 x 68 B = 17,408 B)
KV_BASE     = $7e4000

; Exact #45 1,600-byte paired workspace in bank $7F ($7F:D600..$7F:DC3F)
PAIR_LEFT   = $7fd600 ; 256 i16 = 512 B
PAIR_RIGHT  = $7fd800 ; 256 i16 = 512 B
PAIR_SCALE  = $7fda00 ; 256 x 2 B (mv, ev) = 512 B
PAIR_ACC_L  = $7fdc00 ; 8 i32 = 32 B
PAIR_ACC_R  = $7fdc20 ; 8 i32 = 32 B
.assert (PAIR_ACC_R + 32) - PAIR_LEFT = 1600, error, "paired workspace must be exact 1600 bytes"

; Test fixture data placed by host in bank $01/$81 (LoROM bank 1 = file 0x008000):
;   $8000..$80FF: fixture header (group, query[66])
;   $8100..$86FF: exp_lut (768 u16 LE = 1,536 B, exact stock LUT!)
;   $8800..$CBFF: 256 x 68 B = 17,408 B canonical packed KV cache!
DATA_BANK      = $01 + $80 * (FAST_ROM <> 0)
FIX_HDR_FAR    = DATA_BANK * $10000 + $8000
FIX_Q_FAR      = DATA_BANK * $10000 + $8002
FIX_EXPLUT_FAR = DATA_BANK * $10000 + $8100
FIX_KV_FAR     = DATA_BANK * $10000 + $8800

.segment "CODE"

.include "hw.inc"
.include "ppu_init.inc"

marker:
    .asciiz "TOKENS4SNES-PAIRED-KV"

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
.if ::FAST_ROM <> 0
    lda #$01
    sta $420d
    jml $800000 | fast_entry
.endif
fast_entry:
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

    ; Clear DP ($0000..$00FF) and status/scratch ($0200..$09FF)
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
@clr_lo:
    stz $0000,x
    inx
    inx
    cpx #$0a00
    bcc @clr_lo

    lda #CANARY_VAL
    sta a:CANARY_ADDR
    sep #$20
    .a8
    phk
    pla
    sta a:STATUS_PBR
    rep #$20
    .a16

    ; Load fixture query[66] and group from DATA_BANK:FIX_HDR
    jsr load_fixture_data

    ; Enable NMI for atomic timing stamps (plus live Mode 1 screen + joypad when LIVE_NMI=1)
    sep #$20
    .a8
    lda $4210
.if ::LIVE_NMI <> 0
    lda #$01
    sta $2105 ; Mode 1
    lda #$0f
    sta $2100 ; full brightness
    lda #$81  ; NMI + auto-joypad
.else
    lda #$80  ; NMI only for frame counter stamps
.endif
    sta $4200
    cli
    rep #$20
    .a16

    ; Wait 1 VBlank so H/V counters and NMI are cleanly synchronized
    lda z:DP_NMI_CNT
@wait_sync:
    cmp z:DP_NMI_CNT
    beq @wait_sync

    ; ---- Case A: n = 1 position ----
    lda #$0001
    sta z:DP_NKEYS
    jsr take_stamp ; stamp 0
    jsr run_serial_pair
    jsr take_stamp ; stamp 1
    lda #OUT_SER_N1
    jsr copy_ser_out
    jsr run_paired_shared
    jsr take_stamp ; stamp 2
    lda #OUT_PAR_N1
    jsr copy_par_out

    ; ---- Case B: n = 50 positions ----
    lda #50
    sta z:DP_NKEYS
    jsr take_stamp ; stamp 3
    jsr run_serial_pair
    jsr take_stamp ; stamp 4
    lda #OUT_SER_N50
    jsr copy_ser_out
    jsr run_paired_shared
    jsr take_stamp ; stamp 5
    lda #OUT_PAR_N50
    jsr copy_par_out

    ; ---- Case C: n = 256 positions (full stock layer context!) ----
    stz z:DP_READS_S
    stz z:DP_READS_S2
    stz z:DP_READS_P
    stz z:DP_READS_P2
    lda #256
    sta z:DP_NKEYS
    jsr take_stamp ; stamp 6
    jsr run_serial_pair
    jsr take_stamp ; stamp 7
    lda #OUT_SER_L
    jsr copy_ser_out

    lda z:DP_NMI_CNT
    pha
    jsr take_stamp ; stamp 8
    jsr run_paired_shared
    jsr take_stamp ; stamp 9
    pla
    sta z:DP_TMP5
    lda z:DP_NMI_CNT
    sec
    sbc z:DP_TMP5
    sta a:STATUS_NMIS
    lda #OUT_PAR_L
    jsr copy_par_out

    ; Record 32-bit logical KV read counts for n=256
    lda z:DP_READS_S
    sta a:STATUS_READS_S
    lda z:DP_READS_S2
    sta a:STATUS_READS_S+2
    lda z:DP_READS_P
    sta a:STATUS_READS_P
    lda z:DP_READS_P2
    sta a:STATUS_READS_P+2

    ; Check canary and publish DONE
    lda a:CANARY_ADDR
    cmp #CANARY_VAL
    beq @ok
    sep #$20
    .a8
    lda #$01
    sta a:STATUS_FAULT
    bra @fin
@ok:
    sep #$20
    .a8
    stz a:STATUS_FAULT
@fin:
    lda #$01
    sta a:STATUS_DONE
@halt:
    bra @halt
.endproc

; Copy fixture query (66 bytes), group, and 256x68 = 17,408 B KV cache into $7E:4000 via DMA/loop.
.proc load_fixture_data
    .a16
    .i16
    sep #$20
    .a8
    lda f:FIX_HDR_FAR
    sta z:DP_GROUP
    stz z:DP_GROUP+1

    ; Copy 66-byte query (64 i8 + mq + eq) into QUERY_BUF
    ldx #$0000
@q_cpy:
    lda f:FIX_Q_FAR,x
    sta a:QUERY_BUF,x
    inx
    cpx #66
    bcc @q_cpy
    lda a:QUERY_BUF+64
    sta z:DP_MQ
    lda a:QUERY_BUF+65
    sta z:DP_EQ

    ; Copy 17,408 B canonical KV cache from DATA_BANK:FIX_KVDATA -> $7E:4000 (256 x 68 B)
    ldx #$0000
@kv_cpy:
    lda f:FIX_KV_FAR,x
    sta f:KV_BASE,x
    inx
    cpx #17408
    bcc @kv_cpy
    rep #$20
    .a16
    rts
.endproc

; Atomic 7-byte timing stamp: NMI_LO, NMI_HI, H_LO, H_HI, V_LO, V_HI, STAT78
.proc take_stamp
    .a16
    .i16
    sep #$20
    .a8
    sei
    lda $2137 ; latch H/V counters
    lda $213c
    sta z:DP_TMP0
    lda $213c
    sta z:DP_TMP0+1
    lda $213d
    sta z:DP_TMP1
    lda $213d
    sta z:DP_TMP1+1
    lda $213f
    sta z:DP_TMP2
    lda z:DP_NMI_CNT
    sta z:DP_TMP3
    lda z:DP_NMI_CNT+1
    sta z:DP_TMP3+1
    cli

    rep #$20
    .a16
    ; offset = DP_STAMP_IX * 7
    lda z:DP_STAMP_IX
    asl a
    asl a
    asl a
    sec
    sbc z:DP_STAMP_IX
    tax
    sep #$20
    .a8
    lda z:DP_TMP3
    sta a:STAMP_BASE,x
    lda z:DP_TMP3+1
    sta a:STAMP_BASE+1,x
    lda z:DP_TMP0
    sta a:STAMP_BASE+2,x
    lda z:DP_TMP0+1
    sta a:STAMP_BASE+3,x
    lda z:DP_TMP1
    sta a:STAMP_BASE+4,x
    lda z:DP_TMP1+1
    sta a:STAMP_BASE+5,x
    lda z:DP_TMP2
    sta a:STAMP_BASE+6,x
    rep #$20
    .a16
    inc z:DP_STAMP_IX
    rts
.endproc

; Copy 32 B (head 0 + head 1 lanes) from OUT_SER_L / OUT_PAR_L scratch to WRAM addr A
.proc copy_ser_out
    .a16
    .i16
    tay
    ldx #$0000
@loop:
    lda a:OUT_SER_L,x
    sta a:$0000,y
    inx
    inx
    iny
    iny
    cpx #32
    bcc @loop
    rts
.endproc

.proc copy_par_out
    .a16
    .i16
    tay
    ldx #$0000
@loop:
    lda a:OUT_PAR_L,x
    sta a:$0000,y
    inx
    inx
    iny
    iny
    cpx #32
    bcc @loop
    rts
.endproc

; ============================================================================
; SERIAL 2-HEAD PATH: Runs side 0 then side 1 independently, reading K & V twice
; ============================================================================
.proc run_serial_pair
    .a16
    .i16
    ; Compute K_OFF = group * 8, V_OFF = 34 + group * 8
    lda z:DP_GROUP
    asl a
    asl a
    asl a
    sta z:DP_K_OFF
    clc
    adc #34
    sta z:DP_V_OFF

    stz z:DP_SIDE
    jsr run_serial_one_head
    lda #$0001
    sta z:DP_SIDE
    jsr run_serial_one_head
    rts
.endproc

.proc run_serial_one_head
    .a16
    .i16
    ; Q_OFF = group * 16 + side * 8
    lda z:DP_GROUP
    asl a
    asl a
    asl a
    asl a
    sta z:DP_Q_OFF
    lda z:DP_SIDE
    beq :+
    lda z:DP_Q_OFF
    clc
    adc #8
    sta z:DP_Q_OFF
:
    lda #$8000
    sta z:DP_MAX_L
    sep #$20
    .a8
    lda #$ff
    sta z:DP_MINEV
    rep #$20
    .a16

    ; Pass 1: Read mk, ek, mv, ev, and 8 K bytes per key -> compute qk_score_q6 -> SER_SCORES
    stz z:DP_POS
    stz z:DP_SLOT
@s_k_loop:
    lda z:DP_POS
    cmp z:DP_NKEYS
    bcc :+
    jmp @s_k_done
:
    ; Read 4 scale bytes (mk, ek, mv, ev) from KV_BASE + slot + {32, 33, 66, 67}
    ldx z:DP_SLOT
    sep #$20
    .a8
    lda f:KV_BASE+32,x
    sta z:DP_MK
    lda f:KV_BASE+33,x
    sta z:DP_EK
    lda f:KV_BASE+66,x
    sta z:DP_MV
    ldy z:DP_POS
    sta a:SER_MV,y
    lda f:KV_BASE+67,x
    sta z:DP_EV
    sta a:SER_EV,y
    lda z:DP_MV
    beq @s_skip_min
    lda z:DP_EV
    cmp z:DP_MINEV
    bcs @s_skip_min
    sta z:DP_MINEV
@s_skip_min:
    rep #$20
    .a16

    ; Dot 8 K lanes with Q[Q_OFF..Q_OFF+7]
    stz z:DP_ACC_L
    lda z:DP_SLOT
    clc
    adc z:DP_K_OFF
    tax
    ldy z:DP_Q_OFF
    lda #$0008
    sta z:DP_LANE
@s_dot:
    sep #$20
    .a8
    lda f:KV_BASE,x
    sta z:DP_TMP0
    lda a:QUERY_BUF,y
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
    beq @s_dpos
    lda z:DP_TMP2
    eor #$ffff
    inc a
    bra @s_dadd
@s_dpos:
    lda z:DP_TMP2
@s_dadd:
    clc
    adc z:DP_ACC_L
    sta z:DP_ACC_L
    inx
    iny
    dec z:DP_LANE
    bne @s_dot

    ; Account 12 logical KV bytes read in Pass 1 (4 scale + 8 K)
    lda z:DP_READS_S
    clc
    adc #12
    sta z:DP_READS_S
    bcc :+
    inc z:DP_READS_S2
:
    ; Compute exact qk_score_q6(DP_ACC_L, mq, eq, mk, ek) -> A (i16)
    lda z:DP_ACC_L
    jsr qk_score_q6_65816
    sta z:DP_TMP2
    lda z:DP_POS
    asl a
    tax
    lda z:DP_TMP2
    sta a:SER_SCORES,x
    ; Signed max update
    sec
    sbc z:DP_MAX_L
    bvs @s_movf
    bmi @s_nmax
    beq @s_nmax
    bra @s_setm
@s_movf:
    bpl @s_nmax
@s_setm:
    lda z:DP_TMP2
    sta z:DP_MAX_L
@s_nmax:
    lda z:DP_SLOT
    clc
    adc #68
    sta z:DP_SLOT
    inc z:DP_POS
    jmp @s_k_loop

@s_k_done:
    ; Pass 2: Softmax normalize SER_SCORES[0..NKEYS] in place -> prob u8 (in low byte of word)
    lda #SER_SCORES
    ldx z:DP_MAX_L
    jsr normalize_low_wram

    ; Pass 3: Zero 8 i32 accumulators at SER_ACC ($0800..$081F)
    ldx #$0000
@s_zacc:
    stz a:SER_ACC,x
    inx
    inx
    cpx #32
    bcc @s_zacc

    stz z:DP_POS
    stz z:DP_SLOT
@s_v_loop:
    lda z:DP_POS
    cmp z:DP_NKEYS
    bcc :+
    jmp @s_v_done
:
    ; Compute w = av_pw(prob, mv, ev, min_ev)
    lda z:DP_POS
    asl a
    tax
    lda a:SER_SCORES,x
    and #$00ff
    sta z:DP_TMP0 ; prob
    ldy z:DP_POS
    sep #$20
    .a8
    lda a:SER_MV,y
    sta z:DP_MV
    lda a:SER_EV,y
    sta z:DP_EV
    rep #$20
    .a16
    lda z:DP_TMP0
    jsr av_pw_65816
    sta z:DP_WL

    ; Read 8 V bytes from KV_BASE + slot + V_OFF and accumulate 8 x i32
    lda z:DP_SLOT
    clc
    adc z:DP_V_OFF
    tax
    ldy #$0000 ; acc offset (0, 4, ..., 28)
    lda #$0008
    sta z:DP_LANE
@s_av:
    sep #$20
    .a8
    lda f:KV_BASE,x
    sta z:DP_SIGN
    bpl :+
    eor #$ff
    inc a
:
    sta $4202
    lda z:DP_WL
    sta $4203
    nop
    nop
    nop
    nop
    rep #$20
    .a16
    lda $4216
    jsr add_signed_prod_to_ser
    inx
    iny
    iny
    iny
    iny
    dec z:DP_LANE
    bne @s_av

    ; Account 8 logical V bytes read
    lda z:DP_READS_S
    clc
    adc #8
    sta z:DP_READS_S
    bcc :+
    inc z:DP_READS_S2
:
    lda z:DP_SLOT
    clc
    adc #68
    sta z:DP_SLOT
    inc z:DP_POS
    jmp @s_v_loop

@s_v_done:
    ; Finalize 8 output lanes: rshift_round_signed(acc, min_ev - 11) -> clamp_i16 -> OUT_SER_L or OUT_SER_R
    lda #OUT_SER_L
    ldx z:DP_SIDE
    beq :+
    lda #OUT_SER_R
:
    sta z:DP_TMP5
    jsr finalize_ser_lanes
    rts
.endproc

; ============================================================================
; PAIRED SHARED-K/V 2-HEAD PATH (#45):
; Reads each K byte and V byte ONCE for both adjacent heads, storing scores,
; scales and AV accumulators in the exact 1,600-byte $7F:D600..$7F:DC3F workspace!
; ============================================================================
.proc run_paired_shared
    .a16
    .i16
    lda z:DP_GROUP
    asl a
    asl a
    asl a
    sta z:DP_K_OFF
    clc
    adc #34
    sta z:DP_V_OFF
    lda z:DP_GROUP
    asl a
    asl a
    asl a
    asl a
    sta z:DP_Q_OFF ; left head Q at Q_OFF, right head Q at Q_OFF + 8

    lda #$8000
    sta z:DP_MAX_L
    sta z:DP_MAX_R
    sep #$20
    .a8
    lda #$ff
    sta z:DP_MINEV
    rep #$20
    .a16

    ; Pass 1: Read each K slot ONCE -> accumulate BOTH DP_ACC_L and DP_ACC_R -> PAIR_LEFT, PAIR_RIGHT, PAIR_SCALE
    stz z:DP_POS
    stz z:DP_SLOT
@p_k_loop:
    lda z:DP_POS
    cmp z:DP_NKEYS
    bcc :+
    jmp @p_k_done
:
    ; Read 4 scale bytes once and store (mv, ev) into PAIR_SCALE[pos*2]
    ldx z:DP_SLOT
    lda z:DP_POS
    asl a
    tay
    sep #$20
    .a8
    lda f:KV_BASE+32,x
    sta z:DP_MK
    lda f:KV_BASE+33,x
    sta z:DP_EK
    lda f:KV_BASE+66,x
    sta z:DP_MV
    phx
    tyx
    sta f:PAIR_SCALE,x
    plx
    lda f:KV_BASE+67,x
    sta z:DP_EV
    phx
    tyx
    sta f:PAIR_SCALE+1,x
    plx
    lda z:DP_MV
    beq @p_skip_min
    lda z:DP_EV
    cmp z:DP_MINEV
    bcs @p_skip_min
    sta z:DP_MINEV
@p_skip_min:
    rep #$20
    .a16

    ; Shared K dot: load K[lane] ONCE, compute |K|, multiply against BOTH Q_L[lane] and Q_R[lane]!
    stz z:DP_ACC_L
    stz z:DP_ACC_R
    lda z:DP_SLOT
    clc
    adc z:DP_K_OFF
    tax
    ldy z:DP_Q_OFF
    lda #$0008
    sta z:DP_LANE
@p_dot:
    sep #$20
    .a8
    lda f:KV_BASE,x
    sta z:DP_TMP0 ; raw signed K byte (loaded ONCE!)
    bpl :+
    eor #$ff
    inc a
:
    sta $4202     ; WRMPYA = |K| (written ONCE for BOTH heads!)
    ; Left head: |K| * |Q_L|
    lda a:QUERY_BUF,y
    sta z:DP_TMP1
    eor z:DP_TMP0
    sta z:DP_SIGN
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
    beq @pl_pos
    lda z:DP_TMP2
    eor #$ffff
    inc a
    bra @pl_add
@pl_pos:
    lda z:DP_TMP2
@pl_add:
    clc
    adc z:DP_ACC_L
    sta z:DP_ACC_L

    ; Right head: reuse $4202 = |K| (no reload of K or $4202!)
    sep #$20
    .a8
    lda a:QUERY_BUF+8,y
    sta z:DP_TMP1
    eor z:DP_TMP0
    sta z:DP_SIGN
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
    beq @pr_pos
    lda z:DP_TMP2
    eor #$ffff
    inc a
    bra @pr_add
@pr_pos:
    lda z:DP_TMP2
@pr_add:
    clc
    adc z:DP_ACC_R
    sta z:DP_ACC_R

    inx
    iny
    dec z:DP_LANE
    beq :+
    jmp @p_dot
:
    ; Account 12 logical KV bytes read ONCE for BOTH heads (4 scale + 8 K)
    lda z:DP_READS_P
    clc
    adc #12
    sta z:DP_READS_P
    bcc :+
    inc z:DP_READS_P2
:
    ; Score left head -> PAIR_LEFT[pos]
    lda z:DP_ACC_L
    jsr qk_score_q6_65816
    sta z:DP_TMP2
    lda z:DP_POS
    asl a
    tax
    lda z:DP_TMP2
    sta f:PAIR_LEFT,x
    sec
    sbc z:DP_MAX_L
    bvs @pl_movf
    bmi @pl_nmax
    beq @pl_nmax
    bra @pl_setm
@pl_movf:
    bpl @pl_nmax
@pl_setm:
    lda z:DP_TMP2
    sta z:DP_MAX_L
@pl_nmax:

    ; Score right head -> PAIR_RIGHT[pos]
    lda z:DP_ACC_R
    jsr qk_score_q6_65816
    sta z:DP_TMP2
    lda z:DP_POS
    asl a
    tax
    lda z:DP_TMP2
    sta f:PAIR_RIGHT,x
    sec
    sbc z:DP_MAX_R
    bvs @pr_movf
    bmi @pr_nmax
    beq @pr_nmax
    bra @pr_setm
@pr_movf:
    bpl @pr_nmax
@pr_setm:
    lda z:DP_TMP2
    sta z:DP_MAX_R
@pr_nmax:

    lda z:DP_SLOT
    clc
    adc #68
    sta z:DP_SLOT
    inc z:DP_POS
    jmp @p_k_loop

@p_k_done:
    ; Pass 2: Normalize PAIR_LEFT and PAIR_RIGHT independently in $7F
    lda #$0000 ; 0 = PAIR_LEFT
    ldx z:DP_MAX_L
    jsr normalize_pair_far
    lda #$0001 ; 1 = PAIR_RIGHT
    ldx z:DP_MAX_R
    jsr normalize_pair_far

    ; Pass 3: Zero 64 B of PAIR_ACC_L + PAIR_ACC_R in $7F:DC00..$7F:DC3F
    ldx #$0000
    lda #$0000
@p_zacc:
    sta f:PAIR_ACC_L,x
    inx
    inx
    cpx #64
    bcc @p_zacc

    ; Shared V pass: read each V byte ONCE and accumulate into BOTH PAIR_ACC_L and PAIR_ACC_R!
    stz z:DP_POS
    stz z:DP_SLOT
@p_v_loop:
    lda z:DP_POS
    cmp z:DP_NKEYS
    bcc :+
    jmp @p_v_done
:
    lda z:DP_POS
    asl a
    tax
    sep #$20
    .a8
    lda f:PAIR_SCALE,x
    sta z:DP_MV
    lda f:PAIR_SCALE+1,x
    sta z:DP_EV
    rep #$20
    .a16
    lda f:PAIR_LEFT,x
    and #$00ff
    jsr av_pw_65816
    sta z:DP_WL
    lda z:DP_POS
    asl a
    tax
    lda f:PAIR_RIGHT,x
    and #$00ff
    jsr av_pw_65816
    sta z:DP_WR

    lda z:DP_SLOT
    clc
    adc z:DP_V_OFF
    tax
    ldy #$0000 ; acc offset 0..28
    lda #$0008
    sta z:DP_LANE
@p_av:
    sep #$20
    .a8
    lda f:KV_BASE,x ; V byte loaded ONCE for BOTH heads!
    sta z:DP_SIGN
    bpl :+
    eor #$ff
    inc a
:
    sta $4202       ; |V| written ONCE for BOTH heads!
    lda z:DP_WL
    sta $4203
    nop
    nop
    nop
    nop
    rep #$20
    .a16
    lda $4216
    jsr add_signed_prod_to_pair_l

    sep #$20
    .a8
    lda z:DP_WR     ; reuse $4202 = |V| without reloading V!
    sta $4203
    nop
    nop
    nop
    nop
    rep #$20
    .a16
    lda $4216
    jsr add_signed_prod_to_pair_r

    inx
    iny
    iny
    iny
    iny
    dec z:DP_LANE
    beq :+
    jmp @p_av
:

    ; Account 8 logical V bytes read ONCE for BOTH heads
    lda z:DP_READS_P
    clc
    adc #8
    sta z:DP_READS_P
    bcc :+
    inc z:DP_READS_P2
:
    lda z:DP_SLOT
    clc
    adc #68
    sta z:DP_SLOT
    inc z:DP_POS
    jmp @p_v_loop

@p_v_done:
    ; Finalize both heads from PAIR_ACC_L -> OUT_PAR_L and PAIR_ACC_R -> OUT_PAR_R
    lda #$0000
    jsr finalize_pair_lanes
    lda #$0001
    jsr finalize_pair_lanes
    rts
.endproc

; ============================================================================
; Exact stock integer math helpers (matching ref_model.rs bit for bit!)
; ============================================================================

; qk_score_q6_65816(A = signed i16 dot, DP_MQ, DP_EQ, DP_MK, DP_EK) -> A = clamped i16
; Exact formula from ref_model.rs::qk_score_q6:
;   if mq == 0 || mk == 0 { return 0; }
;   m_qk = (mq * mk + 128) >> 8;
;   m_sc = (m_qk * 181 + 128) >> 8;
;   sh_sc = eq + ek - 13;
;   clamp_i16(rshift_round_signed(dot * m_sc, sh_sc))
.proc qk_score_q6_65816
    .a16
    .i16
    sta z:DP_TMP0 ; dot (i16)
    sep #$20
    .a8
    lda z:DP_MQ
    bne :+
    jmp @ret_zero
:
    sta $4202
    lda z:DP_MK
    bne :+
    jmp @ret_zero
:
    sta $4203
    nop
    nop
    nop
    nop
    rep #$20
    .a16
    lda $4216
    clc
    adc #128
    sep #$20
    .a8
    xba ; high byte = m_qk
    sta $4202
    lda #181
    sta $4203
    nop
    nop
    nop
    nop
    rep #$20
    .a16
    lda $4216
    clc
    adc #128
    sep #$20
    .a8
    xba ; high byte = m_sc (0..180)
    sta z:DP_TMP1
    stz z:DP_TMP1+1
    rep #$20
    .a16

    ; Signed 16-bit dot * u8 m_sc -> 32-bit DP_SH_LO..DP_SH_HI
    stz z:DP_SIGN
    lda z:DP_TMP0
    bit #$8000
    beq @pos_dot
    lda #$0001
    sta z:DP_SIGN
    lda z:DP_TMP0
    eor #$ffff
    inc a
@pos_dot:
    sta z:DP_TMP0 ; |dot| (u16)
    stz z:DP_SH_HI
    sep #$20
    .a8
    lda z:DP_TMP0
    sta $4202
    lda z:DP_TMP1
    sta $4203
    nop
    nop
    nop
    nop
    rep #$20
    .a16
    lda $4216
    sta z:DP_SH_LO
    sep #$20
    .a8
    lda z:DP_TMP0+1
    sta $4202
    lda z:DP_TMP1
    sta $4203
    nop
    nop
    nop
    nop
    rep #$20
    .a16
    lda $4216
    jsr add16_sh_byte1

    lda z:DP_SIGN
    beq @shift_it
    lda z:DP_SH_LO
    eor #$ffff
    clc
    adc #$0001
    sta z:DP_SH_LO
    lda z:DP_SH_HI
    eor #$ffff
    adc #$0000
    sta z:DP_SH_HI

@shift_it:
    ; sh_sc = eq + ek - 13 (signed i16)
    lda z:DP_EQ
    and #$00ff
    sta z:DP_TMP3
    lda z:DP_EK
    and #$00ff
    clc
    adc z:DP_TMP3
    sec
    sbc #13
    jsr rshift_round_signed_clamp16
    rts

@ret_zero:
    rep #$20
    .a16
    lda #$0000
    rts
.endproc

.proc add16_sh_byte1
    .a16
    .i16
    clc
    adc z:DP_SH_LO+1
    sta z:DP_SH_LO+1
    bcc @done
    sep #$20
    .a8
    inc z:DP_SH_HI+1
    rep #$20
    .a16
@done:
    rts
.endproc

; Exact ref_model::rshift_round_signed(DP_SH_LO..DP_SH_HI, shift = signed A) clamped to i16!
; For shift > 0: ties away from zero (sign-magnitude: (|x| + (1<<(s-1))) >> s, then restore sign)!
; For shift < 0: left shift by -shift (saturating).
.proc rshift_round_signed_clamp16
    .a16
    .i16
    sta z:DP_TMP3
    beq @clamp
    bit #$8000
    bne @lshift

    ; Right shift s = DP_TMP3 (> 0) with ties-away-from-zero
    stz z:DP_SIGN
    lda z:DP_SH_HI
    bpl @rs_pos
    lda #$0001
    sta z:DP_SIGN
    lda z:DP_SH_LO
    eor #$ffff
    clc
    adc #$0001
    sta z:DP_SH_LO
    lda z:DP_SH_HI
    eor #$ffff
    adc #$0000
    sta z:DP_SH_HI
@rs_pos:
    lda z:DP_TMP3
    cmp #32
    bcc :+
    lda #$0000
    rts
:
    tax
@rs_loop:
    lsr z:DP_SH_HI
    ror z:DP_SH_LO
    dex
    bne @rs_loop
    ; Carry holds bit (s-1) of |x| -> add carry for exact half-away-from-zero!
    bcc @rs_sign
    lda z:DP_SH_LO
    clc
    adc #$0001
    sta z:DP_SH_LO
    lda z:DP_SH_HI
    adc #$0000
    sta z:DP_SH_HI
@rs_sign:
    lda z:DP_SIGN
    beq @clamp
    lda z:DP_SH_LO
    eor #$ffff
    clc
    adc #$0001
    sta z:DP_SH_LO
    lda z:DP_SH_HI
    eor #$ffff
    adc #$0000
    sta z:DP_SH_HI
    bra @clamp

@lshift:
    eor #$ffff
    inc a
    tax
@ls_loop:
    asl z:DP_SH_LO
    rol z:DP_SH_HI
    dex
    bne @ls_loop

@clamp:
    lda z:DP_SH_HI
    bmi @chk_neg
    bne @sat_max
    lda z:DP_SH_LO
    bmi @sat_max
    rts
@sat_max:
    lda #$7fff
    rts
@chk_neg:
    cmp #$ffff
    bne @sat_min
    lda z:DP_SH_LO
    bpl @sat_min
    rts
@sat_min:
    lda #$8000
    rts
.endproc

; Exact ref_model::av_pw(A = prob u8, DP_MV u8, DP_EV u8, DP_MINEV u8) -> A = u8 (0..254)
; Formula: if pt == 0 || mv == 0 { 0 } else if ediff < 16 { (pt * mv + (1 << (ediff + 7))) >> (ediff + 8) } else { 0 }
.proc av_pw_65816
    .a16
    .i16
    and #$00ff
    beq @zero16
    sta z:DP_TMP0
    sep #$20
    .a8
    lda z:DP_MV
    beq @zero
    sta $4202
    lda z:DP_TMP0
    sta $4203
    nop
    nop
    nop
    nop
    lda z:DP_EV
    sec
    sbc z:DP_MINEV
    cmp #16
    bcs @zero
    clc
    adc #8 ; shift = ediff + 8 (8..23)
    sta z:DP_TMP1
    stz z:DP_TMP1+1
    rep #$20
    .a16
    lda $4216
    ldx z:DP_TMP1
    ; Shift right 8..23 bits on u16 with round-half-up from last bit shifted out!
    cpx #17
    bcs @zero16 ; u16 <= 65025, half-up >> 17 is always 0 (65025 < 65536 = 2^16)!
@sh:
    lsr a
    dex
    bne @sh
    adc #$0000
    rts
@zero:
    rep #$20
    .a16
@zero16:
    lda #$0000
    rts
.endproc

; Softmax normalize in low WRAM (A = SER_SCORES, X = max_score) -> writes prob (0..255) in place.
.proc normalize_low_wram
    .a16
    .i16
    sta z:DP_TMP4
    stx z:DP_TMP5 ; max
    stz z:DP_TOT_L0
    stz z:DP_TOT_L2

    ldy #$0000
    stz z:DP_POS
@exp_loop:
    lda z:DP_POS
    cmp z:DP_NKEYS
    bcs @exp_done
    lda z:DP_TMP5
    sec
    sbc a:SER_SCORES,y
    bvs @out_lut
    cmp #768
    bcc @in_lut
@out_lut:
    lda #$0000
    bra @got_w
@in_lut:
    asl a
    tax
    lda f:FIX_EXPLUT_FAR,x
@got_w:
    sta a:SER_SCORES,y
    clc
    adc z:DP_TOT_L0
    sta z:DP_TOT_L0
    bcc :+
    inc z:DP_TOT_L2
:
    iny
    iny
    inc z:DP_POS
    bra @exp_loop

@exp_done:
    lda z:DP_TOT_L0
    ora z:DP_TOT_L2
    bne @div_pass
    ; Total == 0 -> slot 0 = 255, rest 0
    lda #255
    sta a:SER_SCORES
    rts

@div_pass:
    ldy #$0000
    stz z:DP_POS
@d_loop:
    lda z:DP_POS
    cmp z:DP_NKEYS
    bcs @d_done
    lda a:SER_SCORES,y
    ; Compute (255 * w + total / 2) / total -> A
    jsr softmax_div_u32
    sta a:SER_SCORES,y
    iny
    iny
    inc z:DP_POS
    bra @d_loop
@d_done:
    rts
.endproc

; Softmax normalize in $7F (A = 0 -> PAIR_LEFT, A = 1 -> PAIR_RIGHT; X = max_score).
.proc normalize_pair_far
    .a16
    .i16
    sta z:DP_SIDE
    stx z:DP_TMP5 ; max
    stz z:DP_TOT_L0
    stz z:DP_TOT_L2

    ldy #$0000
    stz z:DP_POS
@exp_loop:
    lda z:DP_POS
    cmp z:DP_NKEYS
    bcs @exp_done
    tyx
    lda z:DP_SIDE
    bne @ld_r
    lda f:PAIR_LEFT,x
    bra @got_s
@ld_r:
    lda f:PAIR_RIGHT,x
@got_s:
    sta z:DP_TMP0
    lda z:DP_TMP5
    sec
    sbc z:DP_TMP0
    bvs @out_lut
    cmp #768
    bcc @in_lut
@out_lut:
    lda #$0000
    bra @got_w
@in_lut:
    asl a
    tax
    lda f:FIX_EXPLUT_FAR,x
@got_w:
    sta z:DP_TMP0
    tyx
    lda z:DP_SIDE
    bne @st_r
    lda z:DP_TMP0
    sta f:PAIR_LEFT,x
    bra @add_tot
@st_r:
    lda z:DP_TMP0
    sta f:PAIR_RIGHT,x
@add_tot:
    lda z:DP_TMP0
    clc
    adc z:DP_TOT_L0
    sta z:DP_TOT_L0
    bcc :+
    inc z:DP_TOT_L2
:
    iny
    iny
    inc z:DP_POS
    bra @exp_loop

@exp_done:
    lda z:DP_TOT_L0
    ora z:DP_TOT_L2
    bne @div_pass
    lda #255
    ldx #$0000
    ldy z:DP_SIDE
    bne @z_r
    sta f:PAIR_LEFT,x
    rts
@z_r:
    sta f:PAIR_RIGHT,x
    rts

@div_pass:
    ldy #$0000
    stz z:DP_POS
@d_loop:
    lda z:DP_POS
    cmp z:DP_NKEYS
    bcs @d_done
    tyx
    lda z:DP_SIDE
    bne @dl_r
    lda f:PAIR_LEFT,x
    bra @do_div
@dl_r:
    lda f:PAIR_RIGHT,x
@do_div:
    jsr softmax_div_u32
    sta z:DP_TMP0
    tyx
    lda z:DP_SIDE
    bne @ds_r
    lda z:DP_TMP0
    sta f:PAIR_LEFT,x
    bra @d_next
@ds_r:
    lda z:DP_TMP0
    sta f:PAIR_RIGHT,x
@d_next:
    iny
    iny
    inc z:DP_POS
    bra @d_loop
@d_done:
    rts
.endproc

; Exact unsigned 32-bit division: (255 * A + (DP_TOT_L >> 1)) / DP_TOT_L -> A (0..255).
; Preserves Y!
.proc softmax_div_u32
    .a16
    .i16
    phy
    ; 255 * w = (w << 8) - w (exact 32-bit!)
    sta z:DP_TMP0
    xba
    and #$ff00
    sta z:DP_DIV_N0
    lda z:DP_TMP0
    xba
    and #$00ff
    sta z:DP_DIV_N2
    lda z:DP_DIV_N0
    sec
    sbc z:DP_TMP0
    sta z:DP_DIV_N0
    lda z:DP_DIV_N2
    sbc #$0000
    sta z:DP_DIV_N2

    ; Add total >> 1
    lda z:DP_TOT_L2
    lsr a
    sta z:DP_TMP1
    lda z:DP_TOT_L0
    ror a
    clc
    adc z:DP_DIV_N0
    sta z:DP_DIV_N0
    lda z:DP_TMP1
    adc z:DP_DIV_N2
    sta z:DP_DIV_N2

    ; Binary long division (32-bit / 32-bit, restoring)
    stz z:DP_DIV_R0
    stz z:DP_DIV_R2
    ldx #32
@bit:
    asl z:DP_DIV_N0
    rol z:DP_DIV_N2
    rol z:DP_DIV_R0
    rol z:DP_DIV_R2
    ; Check R >= TOT
    lda z:DP_DIV_R0
    sec
    sbc z:DP_TOT_L0
    sta z:DP_TMP2
    lda z:DP_DIV_R2
    sbc z:DP_TOT_L2
    bcc @no_sub
    sta z:DP_DIV_R2
    lda z:DP_TMP2
    sta z:DP_DIV_R0
    inc z:DP_DIV_N0
@no_sub:
    dex
    bne @bit
    lda z:DP_DIV_N0
    ply
    rts
.endproc

; Add signed product (magnitude in A u16, sign bit 7 in DP_SIGN) to 32-bit SER_ACC[Y], PAIR_ACC_L[Y], PAIR_ACC_R[Y].
.proc add_signed_prod_to_ser
    .a16
    .i16
    sta z:DP_TMP0
    lda z:DP_SIGN
    and #$0080
    beq @pos
    lda z:DP_TMP0
    beq @done
    eor #$ffff
    inc a
    clc
    adc a:SER_ACC,y
    sta a:SER_ACC,y
    lda #$ffff
    adc a:SER_ACC+2,y
    sta a:SER_ACC+2,y
    rts
@pos:
    lda z:DP_TMP0
    clc
    adc a:SER_ACC,y
    sta a:SER_ACC,y
    bcc @done
    lda a:SER_ACC+2,y
    inc a
    sta a:SER_ACC+2,y
@done:
    rts
.endproc

.proc add_signed_prod_to_pair_l
    .a16
    .i16
    sta z:DP_TMP0
    phx
    tyx
    lda z:DP_SIGN
    and #$0080
    beq @pos
    lda z:DP_TMP0
    beq @done
    eor #$ffff
    inc a
    clc
    adc f:PAIR_ACC_L,x
    sta f:PAIR_ACC_L,x
    lda #$ffff
    adc f:PAIR_ACC_L+2,x
    sta f:PAIR_ACC_L+2,x
    plx
    rts
@pos:
    lda z:DP_TMP0
    clc
    adc f:PAIR_ACC_L,x
    sta f:PAIR_ACC_L,x
    bcc @done
    lda f:PAIR_ACC_L+2,x
    inc a
    sta f:PAIR_ACC_L+2,x
@done:
    plx
    rts
.endproc

.proc add_signed_prod_to_pair_r
    .a16
    .i16
    sta z:DP_TMP0
    phx
    tyx
    lda z:DP_SIGN
    and #$0080
    beq @pos
    lda z:DP_TMP0
    beq @done
    eor #$ffff
    inc a
    clc
    adc f:PAIR_ACC_R,x
    sta f:PAIR_ACC_R,x
    lda #$ffff
    adc f:PAIR_ACC_R+2,x
    sta f:PAIR_ACC_R+2,x
    plx
    rts
@pos:
    lda z:DP_TMP0
    clc
    adc f:PAIR_ACC_R,x
    sta f:PAIR_ACC_R,x
    bcc @done
    lda f:PAIR_ACC_R+2,x
    inc a
    sta f:PAIR_ACC_R+2,x
@done:
    plx
    rts
.endproc

; Finalize 8 i32 accumulators from SER_ACC -> [DP_TMP5] (16 B)
.proc finalize_ser_lanes
    .a16
    .i16
    sep #$20
    .a8
    lda z:DP_MINEV
    cmp #255
    rep #$20
    .a16
    bne @have_v
    ; Zero output when all mv == 0
    ldy z:DP_TMP5
    ldx #$0000
@zloop:
    lda #$0000
    sta a:$0000,y
    iny
    iny
    inx
    cpx #8
    bcc @zloop
    rts
@have_v:
    lda z:DP_MINEV
    and #$00ff
    sec
    sbc #11 ; Q_RES = 11
    sta z:DP_TMP4
    ldx #$0000
    stz z:DP_LANE
@loop:
    lda z:DP_LANE
    cmp #8
    bcs @done
    lda a:SER_ACC,x
    sta z:DP_SH_LO
    lda a:SER_ACC+2,x
    sta z:DP_SH_HI
    phx
    lda z:DP_TMP4
    jsr rshift_round_signed_clamp16
    ldy z:DP_TMP5
    sta a:$0000,y
    inc z:DP_TMP5
    inc z:DP_TMP5
    plx
    inx
    inx
    inx
    inx
    inc z:DP_LANE
    bra @loop
@done:
    rts
.endproc

; Finalize 8 i32 accumulators from PAIR_ACC_L (A=0) or PAIR_ACC_R (A=1) -> OUT_PAR_L / OUT_PAR_R
.proc finalize_pair_lanes
    .a16
    .i16
    sta z:DP_SIDE
    lda #OUT_PAR_L
    ldx z:DP_SIDE
    beq :+
    lda #OUT_PAR_R
:
    sta z:DP_TMP5
    sep #$20
    .a8
    lda z:DP_MINEV
    cmp #255
    rep #$20
    .a16
    bne @have_v
    ldy z:DP_TMP5
    ldx #$0000
@zloop:
    lda #$0000
    sta a:$0000,y
    iny
    iny
    inx
    cpx #8
    bcc @zloop
    rts
@have_v:
    lda z:DP_MINEV
    and #$00ff
    sec
    sbc #11
    sta z:DP_TMP4
    ldx #$0000
    stz z:DP_LANE
@loop:
    lda z:DP_LANE
    cmp #8
    bcs @done
    lda z:DP_SIDE
    bne @ld_r
    lda f:PAIR_ACC_L,x
    sta z:DP_SH_LO
    lda f:PAIR_ACC_L+2,x
    sta z:DP_SH_HI
    bra @do_sh
@ld_r:
    lda f:PAIR_ACC_R,x
    sta z:DP_SH_LO
    lda f:PAIR_ACC_R+2,x
    sta z:DP_SH_HI
@do_sh:
    phx
    lda z:DP_TMP4
    jsr rshift_round_signed_clamp16
    ldy z:DP_TMP5
    sta a:$0000,y
    inc z:DP_TMP5
    inc z:DP_TMP5
    plx
    inx
    inx
    inx
    inx
    inc z:DP_LANE
    bra @loop
@done:
    rts
.endproc

.proc nmi_handler
    rep #$30
    .a16
    .i16
    pha
    phx
    phy
    phb
    phd
    lda #$0000
    tcd
    sep #$20
    .a8
    lda #$00
    pha
    plb
    lda $4210
    rep #$20
    .a16
    inc z:DP_NMI_CNT
.if ::LIVE_NMI <> 0
    ; Wait auto-joypad ready & latch B button ($8000 in JOY1H)
    sep #$20
    .a8
@wait_joy:
    lda $4212
    and #$01
    bne @wait_joy
    rep #$20
    .a16
    lda $4218
    and #$8000
    beq :+
    lda #$0001
    sta z:DP_CANCEL
:
.endif
    pld
    plb
    ply
    plx
    pla
    rti
.endproc

.proc irq_handler
    rti
.endproc

.segment "HEADER"
    .byte "TOKENS4SNES PAIRED KV" ; 21 bytes
.if FAST_ROM = 0
    .byte $20 ; LoROM SlowROM
.else
    .byte $30 ; LoROM FastROM
.endif
    .byte $00 ; ROM only
    .byte $08 ; 256 KiB
    .byte $00 ; no SRAM
    .byte $01 ; NTSC
    .byte $00
    .byte $00
    .word $ffff, $0000

.segment "VECTORS"
    .word $0000, $0000, irq_handler, irq_handler, irq_handler, nmi_handler, $0000, irq_handler
    .word $0000, $0000, irq_handler, $0000, irq_handler, nmi_handler, reset, irq_handler
