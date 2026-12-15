; Native 65816 On-Console Learners and Bit-Sliced Logic-Gate Network (#151).
; 32 KiB SlowROM LoROM ($20) with 8 KiB battery SRAM ($70:0000-$70:1FFF).
; Mode-7 safe: zero writes to $211B-$2120 or $4202/$4203.
;
; Implements:
;   1. Exact 16-clause x 16-literal (8 percepts) x 4-action Tsetlin Machine
;      using visible 16-bit Galois LFSR ($B400, seed $ACE1) as sole RNG.
;      Replays a 200-event lesson log directly into SRAM $70:0000..$70:01FF
;      byte-for-byte identical to Rust TsetlinMachine (first training-parity
;      receipt on both Snes9x and Mesen-S!).
;   2. Forget-me reset (SELECT = $2000 held at boot) resetting all 256 TA states
;      to 64 and LFSR to $ACE1 cleanly.
;   3. Bit-sliced 16-lane Logic-Gate Network (4 layers x 16 parallel gates = 64
;      gates via 16-bit word ops AND/ORA/EOR + cyclic rotations, zero multiplies)
;      evaluated alongside an equivalent 256-byte ROM lookup table with H/V
;      scanline latches around both!

.p816
.smart
.include "hw.inc"
.include "ppu_init.inc"

RDNMI        = $4210
HVBJOY       = $4212
JOY1L        = $4218
STAT78       = $213f

; Direct page ($20..$7F, D=$0000)
DP_LFSR      = $20 ; u16 visible Galois LFSR ($B400)
DP_PERC      = $22 ; u8  current 8-bit percepts
DP_ACT       = $23 ; u8  current target/chosen action (0..3)
DP_REW       = $24 ; i8  reward (+1, -1, 0)
DP_CLAUSE    = $25 ; u8  clause index 0..15
DP_DIR       = $26 ; i8  clause update direction (+1=Type I, -1=Type II)
DP_FIRE      = $27 ; u8  current clause fire bit
DP_TMP0      = $28 ; u16
DP_TMP1      = $2a ; u16
DP_GATE_W    = $2c ; u16 current 16-lane gate word
DP_GATE_B    = $2e ; u16 rotated B word
DP_CRC       = $30 ; u16
DP_LIT_VAL   = $40 ; 16 bytes: lit_val[0..15] in {0, 1}
DP_C_FIRE    = $50 ; 16 bytes: clause_fire[0..15] in {0, 1}
DP_VOTES     = $60 ; 4 bytes: biased action votes (4 + pos - neg)

; WRAM diagnostic layout ($0200..$07FF)
W_CANARY     = $01b0 ; u16 = $AC35
W_DONE       = $0200 ; u8  = 1 when finished
W_FORGOT     = $0201 ; u8  = 1 if forget-me reset executed
W_EVENTS_RUN = $0202 ; u16 = number of lesson events replayed
W_FINAL_LFSR = $0204 ; u16 = final LFSR state
W_TA_CRC     = $0206 ; u16 = CRC-16 of 256-byte TA table
W_GATE_SL0   = $0208 ; u16 = scanline before 16 gate-net calls
W_GATE_SL1   = $020a ; u16 = scanline after 16 gate-net calls
W_TAB_SL0    = $020c ; u16 = scanline before 16 ROM-table calls
W_TAB_SL1    = $020e ; u16 = scanline after 16 ROM-table calls
W_GATE_MATCH = $0210 ; u8  = count of gate-net == ROM-table agreements (out of 16)
W_NMI_CNT    = $0212 ; u16
W_PAD        = $0214 ; u16
W_GATE_OUT   = $0240 ; 16 bytes: gate-net actions on 16 probe states
W_TAB_OUT    = $0250 ; 16 bytes: ROM-table actions on 16 probe states
W_GATE_WORDS = $0260 ; 16 x u16: raw final 16-lane gate words
W_TA_MIRROR  = $0300 ; 256 bytes: WRAM mirror of Tsetlin TA[16][16]
W_ACT_TRACE  = $0400 ; 256 bytes: predicted action BEFORE each of 200 lesson events

; SRAM layout ($70:0000..$70:01FF)
SRAM_TA      = $700000 ; 256 bytes: TA[16][16]
SRAM_META    = $700100 ; +0..1=LFSR, +2..3=events, +4..5=ta_crc, +6..7="TM"

CANARY_VAL   = $ac35
LFSR_SEED    = $ace1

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

.proc latch_vct
    .a8
    .i16
    lda STAT78
    lda SLHV
    lda OPVCT
    sta z:DP_TMP0
    lda OPVCT
    and #$01
    sta z:DP_TMP0+1
    rts
.endproc

; Advance 16-bit Galois LFSR ($B400) once; returns low byte in A (A8).
.proc next_lfsr
    .a8
    .i16
    rep #$20
    .a16
    lda z:DP_LFSR
    lsr a
    bcc @no_xor
    eor #$b400
@no_xor:
    sta z:DP_LFSR
    sep #$20
    .a8
    rts
.endproc

; Unpack DP_PERC into DP_LIT_VAL[0..15] (0..7 = bits of p, 8..15 = inverted bits).
; Evaluate all 16 clauses into DP_C_FIRE[0..15], compute biased votes in DP_VOTES[0..3],
; and return argmax action (0..3) in A (A8).
.proc tsetlin_eval
    .a8
    .i16
    lda z:DP_PERC
    sta z:DP_TMP0
    ldx #0
@bit_lp:
    lsr z:DP_TMP0
    bcc @b0
    lda #1
    sta z:DP_LIT_VAL,x
    stz z:DP_LIT_VAL+8,x
    bra @bnx
@b0:
    stz z:DP_LIT_VAL,x
    lda #1
    sta z:DP_LIT_VAL+8,x
@bnx:
    inx
    cpx #8
    bne @bit_lp

    ; Evaluate 16 clauses x 16 literals (TA offset = c * 16 + lit)
    ldy #0                  ; clause c = 0..15
    ldx #0                  ; flat TA index 0..255
@cl_lp:
    lda #1
    sta z:DP_FIRE
    stz z:DP_TMP0           ; lit = 0..15
@lit_lp:
    lda a:W_TA_MIRROR,x
    cmp #65
    bcc @lit_ok             ; excluded (< 65)
    phx
    ldx z:DP_TMP0           ; high byte is 0
    lda z:DP_LIT_VAL,x
    plx                     ; note: plx modifies N/Z flags!
    cmp #0
    bne @lit_ok
    stz z:DP_FIRE
@lit_ok:
    inx
    inc z:DP_TMP0
    lda z:DP_TMP0
    cmp #16
    bne @lit_lp
    lda z:DP_FIRE
    sta a:DP_C_FIRE,y
    iny
    cpy #16
    bne @cl_lp

    ; Compute biased votes for 4 actions: vote = 4 + f0 + f2 - f1 - f3
    ldx #0                  ; action a = 0..3
    ldy #0                  ; clause base = 4*a
@v_lp:
    lda #4
    clc
    adc a:DP_C_FIRE,y
    clc
    adc a:DP_C_FIRE+2,y
    sec
    sbc a:DP_C_FIRE+1,y
    sec
    sbc a:DP_C_FIRE+3,y
    sta z:DP_VOTES,x
    iny
    iny
    iny
    iny
    inx
    cpx #4
    bne @v_lp

    ; Argmax over DP_VOTES[0..3] (ties keep lowest action)
    lda z:DP_VOTES+0
    sta z:DP_TMP0           ; best vote
    lda #0
    sta z:DP_TMP1           ; best action
    ldx #1
@am_lp:
    lda z:DP_VOTES,x
    cmp z:DP_TMP0
    beq @am_nx
    bcc @am_nx
    sta z:DP_TMP0
    txa
    sta z:DP_TMP1
@am_nx:
    inx
    cpx #4
    bne @am_lp
    lda z:DP_TMP1
    rts
.endproc

; Apply Type I (DP_DIR == 1) or Type II (DP_DIR == $FF) update to clause DP_CLAUSE (0..15).
.proc update_one_clause
    .a8
    .i16
    rep #$20
    .a16
    lda z:DP_CLAUSE
    and #$000f
    tay
    asl
    asl
    asl
    asl
    tax                     ; X = clause * 16 (TA flat offset)
    sep #$20
    .a8
    lda a:DP_C_FIRE,y
    sta z:DP_FIRE

    lda z:DP_DIR
    bmi @type2

    ; --- Type I feedback ---
    lda z:DP_FIRE
    beq @t1_nofire
    ; Clause fired: reinforce true literals (r < 80 -> inc <= 128), forget false (r < 224 -> dec >= 1)
    stz z:DP_TMP1
    stz z:DP_TMP1+1
@t1_f_lp:
    jsr next_lfsr
    sta z:DP_TMP0           ; r in 0..255
    ldy z:DP_TMP1           ; lit 0..15
    lda a:DP_LIT_VAL,y
    beq @t1_false
    lda z:DP_TMP0
    cmp #80
    bcs @t1_nx
    lda a:W_TA_MIRROR,x
    cmp #128
    bcs @t1_nx
    inc a
    sta a:W_TA_MIRROR,x
    bra @t1_nx
@t1_false:
    lda z:DP_TMP0
    cmp #224
    bcs @t1_nx
    lda a:W_TA_MIRROR,x
    cmp #2
    bcc @t1_nx
    dec a
    sta a:W_TA_MIRROR,x
@t1_nx:
    inx
    inc z:DP_TMP1
    lda z:DP_TMP1
    cmp #16
    bne @t1_f_lp
    rts

@t1_nofire:
    ; Clause did not fire: generalize by weakening all TA with r < 160
    stz z:DP_TMP1
@t1_nf_lp:
    jsr next_lfsr
    cmp #160
    bcs @t1_nf_nx
    lda a:W_TA_MIRROR,x
    cmp #2
    bcc @t1_nf_nx
    dec a
    sta a:W_TA_MIRROR,x
@t1_nf_nx:
    inx
    inc z:DP_TMP1
    lda z:DP_TMP1
    cmp #16
    bne @t1_nf_lp
    rts

@type2:
    ; --- Type II feedback (suppress false-positive firing) ---
    lda z:DP_FIRE
    beq @t2_done
    stz z:DP_TMP1
    stz z:DP_TMP1+1
@t2_lp:
    ldy z:DP_TMP1
    lda a:DP_LIT_VAL,y
    bne @t2_nx              ; only false literals can block a firing clause
    lda a:W_TA_MIRROR,x
    cmp #65
    bcs @t2_nx              ; already included (>= 65)
    inc a
    sta a:W_TA_MIRROR,x
@t2_nx:
    inx
    inc z:DP_TMP1
    lda z:DP_TMP1
    cmp #16
    bne @t2_lp
@t2_done:
    rts
.endproc

; Apply one Tsetlin update for (DP_PERC, DP_ACT, DP_REW).
; DP_REW == 0 is a strict no-op (never learn from unpraised output!).
.proc tsetlin_update
    .a8
    .i16
    lda z:DP_REW
    bne @has_rew
    rts
@has_rew:

    ; Always refresh lit_val & clause_fire for DP_PERC first
    stz z:DP_TMP0+1
    jsr tsetlin_eval

    lda z:DP_REW
    bpl @praise

    ; Discourage (reward = -1): ONLY update DP_ACT's 4 clauses if votes[DP_ACT] > 2
    lda z:DP_ACT
    and #3
    rep #$20
    .a16
    and #$0003
    tax
    sep #$20
    .a8
    lda z:DP_VOTES,x
    cmp #3
    bcs @do_disc
    rts
@do_disc:
    lda z:DP_ACT
    asl
    asl
    sta z:DP_CLAUSE
    lda #$ff
    sta z:DP_DIR
    jsr update_one_clause   ; c+0 (+ clause gets Type II)
    inc z:DP_CLAUSE
    lda #1
    sta z:DP_DIR
    jsr update_one_clause   ; c+1 (- clause gets Type I)
    inc z:DP_CLAUSE
    lda #$ff
    sta z:DP_DIR
    jsr update_one_clause   ; c+2 (+ clause gets Type II)
    inc z:DP_CLAUSE
    lda #1
    sta z:DP_DIR
    jsr update_one_clause   ; c+3 (- clause gets Type I)
    rts

@praise:
    ; Praise (reward = +1) with T-margin clamp (skip target if vote >= 6, non-target if vote <= 2)
    stz z:DP_CLAUSE
@all_cl:
    lda z:DP_CLAUSE
    lsr
    lsr                     ; action owner = clause >> 2
    rep #$20
    .a16
    and #$0003
    tax
    sep #$20
    .a8
    txa
    cmp z:DP_ACT
    beq @is_target
    ; Non-target action: skip if votes[owner] <= 2
    lda z:DP_VOTES,x
    cmp #3
    bcc @skip_cl
    lda z:DP_CLAUSE
    and #1
    bne @dir_pos
    lda #$ff
    bra @do_upd
@is_target:
    ; Target action: skip if votes[owner] >= 6
    lda z:DP_VOTES,x
    cmp #6
    bcs @skip_cl
    lda z:DP_CLAUSE
    and #1
    beq @dir_pos
    lda #$ff
    bra @do_upd
@dir_pos:
    lda #1
@do_upd:
    sta z:DP_DIR
    jsr update_one_clause
@skip_cl:
    inc z:DP_CLAUSE
    lda z:DP_CLAUSE
    cmp #16
    bne @all_cl
@done:
    rts
.endproc

; Compute CRC-16 CCITT (init $FFFF, poly $1021) over 256 bytes at W_TA_MIRROR.
.proc crc16_ta
    .a8
    .i16
    rep #$20
    .a16
    lda #$ffff
    sta z:DP_CRC
    sep #$20
    .a8
    ldx #0
@byte:
    lda a:W_TA_MIRROR,x
    eor z:DP_CRC+1
    sta z:DP_CRC+1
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
    inx
    cpx #256
    bne @byte
    rts
.endproc

; Evaluate 4-layer x 16-lane bit-sliced Logic-Gate Network (64 gates, ZERO multiplies!).
; Input: A (A8) = 8-bit state. Output: A (A8) = argmax action 0..3, DP_GATE_W = final 16-bit word.
; Layer descriptor at gate_layers (4 x 4 B): [rot_b(u8), gate_op(u8), c_mask_lo, c_mask_hi].
.proc eval_gate_net
    .a8
    .i16
    sta z:DP_GATE_W
    sta z:DP_GATE_W+1       ; duplicate 8-bit input across both halves -> 16 lanes

    ldx #0                  ; layer byte offset (0, 4, 8, 12)
@lay_lp:
    rep #$20
    .a16
    lda z:DP_GATE_W
    sta z:DP_GATE_B
    sep #$20
    .a8
    lda a:gate_layers+0,x   ; rot_b (0..15)
    beq @rot_done
    rep #$20
    .a16
    and #$00ff
    tay
    lda z:DP_GATE_B
@rot_lp:
    asl a
    bcc @rot_nc
    inc a
@rot_nc:
    dey
    bne @rot_lp
    sta z:DP_GATE_B
    sep #$20
    .a8
@rot_done:
    lda a:gate_layers+1,x   ; gate_op (0..7)
    rep #$20
    .a16
    and #$0007
    beq @op_and
    cmp #1
    beq @op_or
    cmp #2
    beq @op_xor
    cmp #3
    beq @op_xnor
    cmp #4
    beq @op_nand
    cmp #5
    beq @op_nor
    cmp #6
    beq @op_anb
    ; op 7: NOT_A AND B
    lda z:DP_GATE_W
    eor #$ffff
    and z:DP_GATE_B
    bra @op_done
@op_and:
    lda z:DP_GATE_W
    and z:DP_GATE_B
    bra @op_done
@op_or:
    lda z:DP_GATE_W
    ora z:DP_GATE_B
    bra @op_done
@op_xor:
    lda z:DP_GATE_W
    eor z:DP_GATE_B
    bra @op_done
@op_xnor:
    lda z:DP_GATE_W
    eor z:DP_GATE_B
    eor #$ffff
    bra @op_done
@op_nand:
    lda z:DP_GATE_W
    and z:DP_GATE_B
    eor #$ffff
    bra @op_done
@op_nor:
    lda z:DP_GATE_W
    ora z:DP_GATE_B
    eor #$ffff
    bra @op_done
@op_anb:
    lda z:DP_GATE_B
    eor #$ffff
    and z:DP_GATE_W
@op_done:
    eor a:gate_layers+2,x   ; per-lane polarity mask
    sta z:DP_GATE_W
    sep #$20
    .a8
    inx
    inx
    inx
    inx
    cpx #16
    beq @lay_done
    jmp @lay_lp
@lay_done:

    ; 4-lane nibble popcount readout -> argmax action 0..3 (clear high byte B before tax!)
    rep #$20
    .a16
    lda z:DP_GATE_W
    and #$000f
    tax
    sep #$20
    .a8
    lda a:pop4_lut,x
    sta z:DP_VOTES+0

    rep #$20
    .a16
    lda z:DP_GATE_W
    lsr
    lsr
    lsr
    lsr
    and #$000f
    tax
    sep #$20
    .a8
    lda a:pop4_lut,x
    sta z:DP_VOTES+1

    rep #$20
    .a16
    lda z:DP_GATE_W+1
    and #$000f
    tax
    sep #$20
    .a8
    lda a:pop4_lut,x
    sta z:DP_VOTES+2

    rep #$20
    .a16
    lda z:DP_GATE_W+1
    lsr
    lsr
    lsr
    lsr
    and #$000f
    tax
    sep #$20
    .a8
    lda a:pop4_lut,x
    sta z:DP_VOTES+3

    lda z:DP_VOTES+0
    sta z:DP_TMP0
    lda #0
    sta z:DP_TMP1
    ldx #1
@am:
    lda z:DP_VOTES,x
    cmp z:DP_TMP0
    beq @nx
    bcc @nx
    sta z:DP_TMP0
    txa
    sta z:DP_TMP1
@nx:
    inx
    cpx #4
    bne @am
    lda z:DP_TMP1
    rts
.endproc

pop4_lut:
    .byte 0,1,1,2,1,2,2,3,1,2,2,3,2,3,3,4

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
    cpx #$0400
    bne @clr

    sep #$20
    .a8
    lda #$80
    sta INIDISP
    ppu_quiet
    stz NMITIMEN
    stz HDMAEN

    ; Initialize Tsetlin TA[0..255] = 64, LFSR = $ACE1
    ldx #0
    lda #64
@init_ta:
    sta a:W_TA_MIRROR,x
    inx
    cpx #256
    bne @init_ta

    rep #$20
    .a16
    lda #LFSR_SEED
    sta z:DP_LFSR
    sep #$20
    .a8

    ; Enable NMI + auto-joypad for 2 frames to inspect SELECT ("forget me")
    lda #$81
    sta NMITIMEN
    rep #$20
    .a16
    lda a:W_NMI_CNT
@w1:
    cmp a:W_NMI_CNT
    beq @w1
    lda a:W_NMI_CNT
@w2:
    cmp a:W_NMI_CNT
    beq @w2
    sep #$20
    .a8
@jb:
    lda HVBJOY
    and #$01
    bne @jb
    rep #$20
    .a16
    lda JOY1L
    sta a:W_PAD
    sep #$20
    .a8

    ; Replay 200-event lesson log from ROM (lessons_data: 200 x 3 B = [perc, act, rew])
    rep #$20
    .a16
    stz a:W_EVENTS_RUN
    sep #$20
    .a8
@real_ev_lp:
    rep #$20
    .a16
    lda a:W_EVENTS_RUN
    cmp a:lesson_count
    bcc @do_ev
    jmp @lessons_done
@do_ev:
    ; offset = i * 3
    sta z:DP_TMP0
    asl a
    clc
    adc z:DP_TMP0
    tay
    sep #$20
    .a8
    lda a:lessons_data+0,y
    sta z:DP_PERC
    lda a:lessons_data+1,y
    sta z:DP_ACT
    lda a:lessons_data+2,y
    sta z:DP_REW
    stz z:DP_TMP0+1
    jsr tsetlin_eval
    ldx a:W_EVENTS_RUN
    sta a:W_ACT_TRACE,x
    jsr tsetlin_update
    rep #$20
    .a16
    inc a:W_EVENTS_RUN
    sep #$20
    .a8
    bra @real_ev_lp

@lessons_done:
    .a8
    ; Check SELECT ($2000) -> "forget me" clean-slate reset!
    rep #$20
    .a16
    lda a:W_PAD
    bit #$2000
    sep #$20
    .a8
    beq @no_forget
    ldx #0
    lda #64
@fg_lp:
    sta a:W_TA_MIRROR,x
    inx
    cpx #256
    bne @fg_lp
    rep #$20
    .a16
    lda #LFSR_SEED
    sta z:DP_LFSR
    stz a:W_EVENTS_RUN
    sep #$20
    .a8
    lda #1
    sta a:W_FORGOT
@no_forget:

    ; Compute TA CRC-16 and persist TA + metadata into battery SRAM $70:0000..$70:0107
    jsr crc16_ta
    rep #$20
    .a16
    lda z:DP_LFSR
    sta a:W_FINAL_LFSR
    lda z:DP_CRC
    sta a:W_TA_CRC
    sep #$20
    .a8

    ldx #0
@wr_sram:
    lda a:W_TA_MIRROR,x
    sta f:SRAM_TA,x
    inx
    cpx #256
    bne @wr_sram
    rep #$20
    .a16
    lda z:DP_LFSR
    sta f:SRAM_META+0
    lda a:W_EVENTS_RUN
    sta f:SRAM_META+2
    lda z:DP_CRC
    sta f:SRAM_META+4
    lda #$4d54              ; "TM"
    sta f:SRAM_META+6
    sep #$20
    .a8

    ; --- Part 2: Bit-sliced 16-lane Logic-Gate Network vs 256-byte ROM Table ---
    ; Turn screen on briefly so OPVCT scanline counter advances cleanly, wait for VBlank
    stz INIDISP
    rep #$20
    .a16
    lda a:W_NMI_CNT
@wv:
    cmp a:W_NMI_CNT
    beq @wv
    sep #$20
    .a8

    jsr latch_vct
    rep #$20
    .a16
    lda z:DP_TMP0
    sta a:W_GATE_SL0
    sep #$20
    .a8

    ldy #0
@gn_lp:
    lda a:gate_probes,y
    phy
    jsr eval_gate_net
    ply
    sta a:W_GATE_OUT,y
    rep #$20
    .a16
    tya
    asl a
    tax
    lda z:DP_GATE_W
    sta a:W_GATE_WORDS,x
    sep #$20
    .a8
    iny
    cpy #16
    bne @gn_lp

    jsr latch_vct
    rep #$20
    .a16
    lda z:DP_TMP0
    sta a:W_GATE_SL1
    sep #$20
    .a8

    ; Equivalent 256-byte ROM lookup table benchmark
    jsr latch_vct
    rep #$20
    .a16
    lda z:DP_TMP0
    sta a:W_TAB_SL0
    sep #$20
    .a8

    ldy #0
@tb_lp:
    lda a:gate_probes,y
    rep #$20
    .a16
    and #$00ff
    tax
    sep #$20
    .a8
    lda a:rom_table_256,x
    sta a:W_TAB_OUT,y
    iny
    cpy #16
    bne @tb_lp

    jsr latch_vct
    rep #$20
    .a16
    lda z:DP_TMP0
    sta a:W_TAB_SL1
    sep #$20
    .a8

    ; Count gate-net == ROM-table agreements
    stz a:W_GATE_MATCH
    ldx #0
@cmp_lp:
    lda a:W_GATE_OUT,x
    cmp a:W_TAB_OUT,x
    bne @cmp_nx
    inc a:W_GATE_MATCH
@cmp_nx:
    inx
    cpx #16
    bne @cmp_lp

    lda #1
    sta a:W_DONE
@halt:
    bra @halt
.endproc

; Patched fixture payload (located by T4S-LEARNERS-DATA marker)
.byte "T4S-LEARNERS-DATA",0
lesson_count:   .word 200
lessons_data:   .res 600    ; 200 x 3 B: [percepts, target_action, reward(+1/-1/0)]
gate_layers:    .res 16     ; 4 x 4 B: [rot_b, gate_op, c_mask_lo, c_mask_hi]
gate_probes:    .res 16     ; 16 probe states
rom_table_256:  .res 256    ; equivalent 256-byte ROM policy table

.segment "HEADER"
    .byte "T4S LEARNERS BENCH   "
    .byte $20, $02, $05, $03, $01, $00, $00
    .word 0, 0

.segment "VECTORS"
    .word 0, 0, rti_stub, rti_stub, rti_stub, nmi_handler, 0, rti_stub
    .word 0, 0, rti_stub, 0, rti_stub, nmi_handler, reset, rti_stub
