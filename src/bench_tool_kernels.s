; Native 65816 Pure-Tool & Dice Kernels (#141, T0 parity against tools/assistant_tools.rs).
; 32 KiB SlowROM LoROM ($20), 100% Mode-7 safe (zero $211B-$2120 / $4202/$4203 writes).
;
; Executes a table of 16 typed tool vectors (12 valid + 4 invalid boundary/zero-div/zero-rng)
; matching `tool_wire.rs` & `tools/assistant_tools.rs` bit-for-bit:
;   op 0: CALC_ADD (a, b) -> a + b (rejects > 65535 overflow)
;   op 1: CALC_SUB (a, b) -> a - b (rejects a < b underflow)
;   op 2: CALC_MUL (a, b) -> a * b (rejects a or b outside 1..=99)
;   op 3: CALC_DIV (a, b) -> quot, rem (rejects b == 0)
;   op 4: CONV_M_CM (metres) -> metres * 100 (rejects outside 1..=600)
;   op 5: DICE (count, sides, rng) -> unbiased LFSR ($B400) rejection sampling
;         (rejects count outside 1..=10, sides outside 2..=100, or rng == 0;
;         preserves exact rng on non-dice calls and on rejected dice calls!)

.p816
.smart
.include "hw.inc"
.include "ppu_init.inc"

; Direct page ($20..$4F)
DP_OP        = $20 ; u16
DP_A         = $22 ; u16
DP_B         = $24 ; u16
DP_RNG       = $26 ; u16
DP_RES       = $28 ; u16
DP_REM       = $2a ; u16
DP_ERR       = $2c ; u16 (0=ok, 1=rejected)
DP_TMP0      = $2e ; u16
DP_TMP1      = $30 ; u16
DP_LIMIT     = $32 ; u16
DP_TOTAL     = $34 ; u16
DP_CNT       = $36 ; u16
DP_IDX       = $38 ; u16

W_CANARY     = $01b0 ; u16 = $AC35
W_DONE       = $0200 ; u8  = 1 when finished
W_COUNT      = $0202 ; u16 = number of cases executed
; Output records ($0300..$03FF): 16 cases x 16 B = [err(u16), res(u16), rem(u16), out_rng(u16), 8 B pad]
W_OUT        = $0300

CANARY_VAL   = $ac35

.segment "CODE"

.proc rti_stub
    rti
.endproc

; Unsigned 16x16 -> 16-bit shift-add multiply (Mode-7 safe).
; Input: DP_TMP0 (multiplicand), DP_TMP1 (multiplier). Output: A (u16).
.proc mul_u16
    .a16
    .i16
    lda #0
    sta z:DP_RES
    ldy #16
@lp:
    lsr z:DP_TMP1
    bcc @no_add
    lda z:DP_RES
    clc
    adc z:DP_TMP0
    sta z:DP_RES
@no_add:
    asl z:DP_TMP0
    dey
    bne @lp
    lda z:DP_RES
    rts
.endproc

; Unsigned 16 / 16 restoring division (Mode-7 safe).
; Input: DP_TMP0 (dividend), DP_TMP1 (divisor != 0). Output: DP_RES (quot), DP_REM (rem).
.proc div_u16
    .a16
    .i16
    stz z:DP_REM
    stz z:DP_RES
    ldy #16
@lp:
    asl z:DP_TMP0           ; shift MSB of dividend into carry
    rol z:DP_REM            ; shift carry into remainder
    lda z:DP_REM
    cmp z:DP_TMP1
    bcc @bit0
    sec
    sbc z:DP_TMP1
    sta z:DP_REM
    sec
    bra @sh_q
@bit0:
    clc
@sh_q:
    rol z:DP_RES
    dey
    bne @lp
    rts
.endproc

; Execute one tool vector in (DP_OP, DP_A, DP_B, DP_RNG).
; Outputs: DP_ERR (0/1), DP_RES, DP_REM, DP_RNG (updated ONLY on valid dice!).
.proc exec_one_tool
    .a16
    .i16
    stz z:DP_ERR
    stz z:DP_RES
    stz z:DP_REM

    lda z:DP_OP
    beq @op_add
    cmp #1
    beq @op_sub
    cmp #2
    beq @op_mul
    cmp #3
    beq @op_div
    cmp #4
    beq @op_conv
    cmp #5
    bne @bad_op
    jmp @op_dice
@bad_op:
    lda #1
    sta z:DP_ERR
    rts

@op_add:
    lda z:DP_A
    clc
    adc z:DP_B
    bcs @err_ret            ; reject > 65535 overflow!
    sta z:DP_RES
    rts

@op_sub:
    lda z:DP_A
    cmp z:DP_B
    bcc @err_ret            ; reject underflow (a < b)!
    sec
    sbc z:DP_B
    sta z:DP_RES
    rts

@op_mul:
    ; Validate 1 <= a <= 99 and 1 <= b <= 99
    lda z:DP_A
    beq @err_ret
    cmp #100
    bcs @err_ret
    lda z:DP_B
    beq @err_ret
    cmp #100
    bcs @err_ret
    lda z:DP_A
    sta z:DP_TMP0
    lda z:DP_B
    sta z:DP_TMP1
    jsr mul_u16
    rts

@op_div:
    lda z:DP_B
    beq @err_ret            ; reject div by zero!
    lda z:DP_A
    sta z:DP_TMP0
    lda z:DP_B
    sta z:DP_TMP1
    jsr div_u16
    rts

@op_conv:
    ; Validate 1 <= metres <= 600 -> metres * 100
    lda z:DP_A
    beq @err_ret
    cmp #601
    bcs @err_ret
    sta z:DP_TMP0
    lda #100
    sta z:DP_TMP1
    jsr mul_u16
    rts

@err_ret:
    lda #1
    sta z:DP_ERR
    rts

@op_dice:
    ; Validate 1 <= count <= 10, 2 <= sides <= 100, rng != 0
    lda z:DP_A
    beq @err_ret
    cmp #11
    bcs @err_ret
    lda z:DP_B
    cmp #2
    bcc @err_ret
    cmp #101
    bcs @err_ret
    lda z:DP_RNG
    beq @err_ret

    ; limit = 65535 - (65535 % sides)
    lda #$ffff
    sta z:DP_TMP0
    lda z:DP_B
    sta z:DP_TMP1
    jsr div_u16             ; DP_REM = 65535 % sides
    lda #$ffff
    sec
    sbc z:DP_REM
    sta z:DP_LIMIT

    stz z:DP_TOTAL
    lda z:DP_A
    sta z:DP_CNT
@die_lp:
    ; Rejection loop over visible Galois LFSR ($B400)
@rej_lp:
    lda z:DP_RNG
    lsr a
    bcc @no_xor
    eor #$b400
@no_xor:
    sta z:DP_RNG
    dec a                   ; draw = rng - 1
    cmp z:DP_LIMIT
    bcs @rej_lp             ; rejected draw!
    ; face = (draw % sides) + 1
    sta z:DP_TMP0
    lda z:DP_B
    sta z:DP_TMP1
    jsr div_u16
    lda z:DP_REM
    inc a
    clc
    adc z:DP_TOTAL
    sta z:DP_TOTAL
    dec z:DP_CNT
    bne @die_lp

    lda z:DP_TOTAL
    sta z:DP_RES
    stz z:DP_REM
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
    phk
    plb

    lda #CANARY_VAL
    sta a:W_CANARY
    ldx #0
@clr:
    stz a:$0200,x
    inx
    inx
    cpx #$0200
    bne @clr

    sep #$20
    .a8
    lda #$80
    sta INIDISP
    ppu_quiet
    stz NMITIMEN
    stz HDMAEN
    rep #$20
    .a16

    lda a:vec_count
    sta a:W_COUNT
    stz z:DP_IDX
@lp:
    lda z:DP_IDX
    cmp a:W_COUNT
    bcs @done
    ; Input record offset = idx * 8: [op, a, b, rng]
    asl
    asl
    asl
    tax
    lda a:vec_data+0,x
    sta z:DP_OP
    lda a:vec_data+2,x
    sta z:DP_A
    lda a:vec_data+4,x
    sta z:DP_B
    lda a:vec_data+6,x
    sta z:DP_RNG

    jsr exec_one_tool

    ; Output record offset = idx * 16: [err, res, rem, out_rng]
    lda z:DP_IDX
    asl
    asl
    asl
    asl
    tax
    lda z:DP_ERR
    sta a:W_OUT+0,x
    lda z:DP_RES
    sta a:W_OUT+2,x
    lda z:DP_REM
    sta a:W_OUT+4,x
    lda z:DP_RNG
    sta a:W_OUT+6,x

    inc z:DP_IDX
    bra @lp

@done:
    sep #$20
    .a8
    lda #1
    sta a:W_DONE
@halt:
    bra @halt
.endproc

.byte "T4S-TOOL-KERNELS",0
vec_count: .word 16
vec_data:  .res 128         ; 16 x 8 B = [op(u16), a(u16), b(u16), rng(u16)]

.segment "HEADER"
    .byte "T4S TOOL KERNELS     "
    .byte $20, $00, $05, $00, $01, $00, $00
    .word 0, 0

.segment "VECTORS"
    .word 0, 0, rti_stub, rti_stub, rti_stub, rti_stub, 0, rti_stub
    .word 0, 0, rti_stub, 0, rti_stub, rti_stub, reset, rti_stub
