; Native 65816 Machine-Checked Console Receipt Bench (#283).
; 32 KiB SlowROM LoROM ($20) with 8 KiB battery SRAM ($70:0000-$70:1FFF).
; Zero weight files required; exercises both the PPU Mode-7 multiplier ($211B/$211C)
; under D3 latch rules and the 5A22 multiplier/divider ($4202-$4206) with errata-safe
; waits, then writes a 64-byte tamper-evident T4SR receipt to battery SRAM with
; payload CRC-16 committed STRICTLY BEFORE the final "DONE" marker.
;
; Receipt layout at $70:0000..$70:003F (64 bytes, mirrored to WRAM $0200..$023F):
;   +0..3   : Magic "T4SR" ($54, $34, $53, $52)
;   +4..5   : Format version = 1 (u16 LE)
;   +6..7   : Receipt class flags = $0003 (bit0=CPU_EXACT, bit1=CPU_TIMING,
;             bit2=SPC_TIMING=0, bit3=FASTROM=0)
;   +8..15  : Build/format ROM tag "T4SCR01\0" (8 bytes)
;   +16..17 : Live ROM header checksum ($00:FFDE..$00:FFDF)
;   +18..19 : Live ROM header complement ($00:FFDC..$00:FFDD)
;   +20..21 : K0 CRC-16/CCITT-FALSE over 64-byte ROM test vector
;   +22..23 : K1 final LFSR-16 ($B400, seed $ACE1) after 256 steps
;   +24..25 : K1 CRC-16 over all 256 emitted LFSR low bytes
;   +26..27 : K2 PPU $211B/$211C signed 16x8 MAC sum low 16 bits (32 pairs)
;   +28..29 : K2 PPU $211B/$211C signed 16x8 MAC sum high 16 bits
;   +30..31 : K2 CRC-16 over all 32 x 3 = 96 raw product bytes ($2134..$2136)
;   +32..33 : K3 CRC-16 over 8 x 5A22 mul (16 B) + 8 x 5A22 div quot/rem (32 B)
;   +34..35 : K4 CRC-16 over 16 x 16-lane gate-net words + actions (48 B)
;   +36..37 : CPU timing hv_start (OPVCT scanline before K0..K4)
;   +38..39 : CPU timing hv_end   (OPVCT scanline after K0..K4)
;   +40..41 : CPU timing scanlines = (hv_end + 262 - hv_start) % 262
;   +42..43 : CPU timing nmi_fields (W_NMI_CNT)
;   +44..45 : SPC timing spc_ticks (0: SPC inactive)
;   +46..57 : Reserved zero bytes (12 B, strictly 0)
;   +58..59 : payload_crc16 = CRC-16/CCITT-FALSE over bytes 0..57 (written BEFORE DONE)
;   +60..63 : Commit marker "DONE" ($44, $4F, $4E, $45), written STRICTLY LAST

.p816
.smart
.include "hw.inc"
.include "ppu_init.inc"

RDNMI        = $4210
STAT78       = $213f
WRMPYA       = $4202
WRMPYB       = $4203
WRDIVL       = $4204
WRDIVH       = $4205
WRDIVB       = $4206
RDDIVL       = $4214
RDMPYL       = $4216

; Direct page ($20..$5F, D=$0000)
DP_CRC       = $20 ; u16 running CRC-16
DP_LFSR      = $22 ; u16 Galois LFSR ($B400)
DP_SUM_LO    = $24 ; u16 32-bit signed MAC sum low
DP_SUM_HI    = $26 ; u16 32-bit signed MAC sum high
DP_TMP0      = $28 ; u16 scratch
DP_TMP1      = $2a ; u16 scratch
DP_GATE_W    = $2c ; u16 16-lane gate word
DP_GATE_B    = $2e ; u16 rotated gate word
DP_CNT       = $30 ; u16 loop counter
DP_Y_SAVE    = $32 ; u16 saved Y inside crc16_update
DP_VOTES     = $34 ; 4 bytes: nibble popcounts

; WRAM diagnostic layout
W_DONE_CPU   = $0010 ; u8  = 1 when finished (cpu::Cpu exit flag)
W_CANARY     = $01b0 ; u16 = $AC35
W_NMI_CNT    = $01b2 ; u16 NMI count
W_Y_SAVE     = $01b4 ; u16 saved Y inside crc16_update
W_CNT_SAVE   = $01b6 ; u16 saved Y inside K4 loop
W_REC        = $0200 ; 64 B assembled receipt mirror ($0200..$023F)

; Battery SRAM destination ($70:0000..$70:003F)
SRAM_REC     = $700000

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

; Reset DP_CRC to $FFFF (A8/I16).
.proc crc16_init
    .a8
    .i16
    rep #$20
    .a16
    lda #$ffff
    sta z:DP_CRC
    sep #$20
    .a8
    rts
.endproc

; Fold byte A (A8) into DP_CRC using CRC-16/CCITT-FALSE (poly $1021).
; Preserves X and Y!
.proc crc16_update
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

; Latch vertical scanline counter OPVCT into DP_TMP0 (A8/I16).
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

; Evaluate 4-layer x 16-lane bit-sliced Logic-Gate Network (zero multiplies).
; Input: A (A8) = 8-bit probe. Output: A (A8) = argmax action 0..3, DP_GATE_W = word.
.proc eval_gate_net
    .a8
    .i16
    sta z:DP_GATE_W
    sta z:DP_GATE_W+1

    ldx #0
@lay_lp:
    rep #$20
    .a16
    lda z:DP_GATE_W
    sta z:DP_GATE_B
    sep #$20
    .a8
    lda a:vec_gate_layers+0,x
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
    lda a:vec_gate_layers+1,x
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
    lda z:DP_GATE_W
    eor #$ffff
    and a:DP_GATE_B
    bra @op_done
@op_and:
    lda z:DP_GATE_W
    and a:DP_GATE_B
    bra @op_done
@op_or:
    lda z:DP_GATE_W
    ora a:DP_GATE_B
    bra @op_done
@op_xor:
    lda z:DP_GATE_W
    eor a:DP_GATE_B
    bra @op_done
@op_xnor:
    lda z:DP_GATE_W
    eor a:DP_GATE_B
    eor #$ffff
    bra @op_done
@op_nand:
    lda z:DP_GATE_W
    and a:DP_GATE_B
    eor #$ffff
    bra @op_done
@op_nor:
    lda z:DP_GATE_W
    ora a:DP_GATE_B
    eor #$ffff
    bra @op_done
@op_anb:
    lda z:DP_GATE_B
    eor #$ffff
    and a:DP_GATE_W
@op_done:
    eor a:vec_gate_layers+2,x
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
    lda a:DP_VOTES,x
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
    stz a:W_NMI_CNT
    ldx #0
@clr:
    stz a:W_REC,x
    inx
    inx
    cpx #64
    bne @clr

    sep #$20
    .a8
    lda #$80
    sta INIDISP
    ppu_quiet
    stz BGMODE
    stz NMITIMEN
    stz HDMAEN

    ; Invalidate DONE marker in battery SRAM BEFORE writing any new receipt bytes!
    lda #0
    sta f:SRAM_REC+60
    sta f:SRAM_REC+61
    sta f:SRAM_REC+62
    sta f:SRAM_REC+63

    ; Enable display at brightness 0 (dark screen) so OPVCT advances cleanly on real SNES
    stz INIDISP

    ; --- Latch H/V start scanline ---
    jsr latch_vct
    rep #$20
    .a16
    lda z:DP_TMP0
    sta a:W_REC+36
    sep #$20
    .a8

    ; --- K0: CRC-16/CCITT-FALSE over 64-byte ROM vector ---
    jsr crc16_init
    ldx #0
@k0_lp:
    lda a:vec_crc64,x
    jsr crc16_update
    inx
    cpx #64
    bne @k0_lp
    rep #$20
    .a16
    lda z:DP_CRC
    sta a:W_REC+20
    sep #$20
    .a8

    ; --- K1: 256-step LFSR-16 ($B400, seed $ACE1) + CRC-16 ---
    rep #$20
    .a16
    lda #LFSR_SEED
    sta z:DP_LFSR
    sep #$20
    .a8
    jsr crc16_init
    ldx #0
@k1_lp:
    jsr next_lfsr
    jsr crc16_update
    inx
    cpx #256
    bne @k1_lp
    rep #$20
    .a16
    lda z:DP_LFSR
    sta a:W_REC+22
    lda z:DP_CRC
    sta a:W_REC+24
    sep #$20
    .a8

    ; --- K2: PPU Hardware Multiplier ($211B/$211C -> $2134..$2136) 32-pair MAC ---
    ; D3 latch rule: write M7A lo then M7A hi to $211B, then M7B to $211C;
    ; product is immediately readable at MPYL/MPYM/MPYH.
    rep #$20
    .a16
    stz z:DP_SUM_LO
    stz z:DP_SUM_HI
    sep #$20
    .a8
    jsr crc16_init
    ldx #0                  ; pair index 0..31
@k2_lp:
    rep #$20
    .a16
    txa
    asl a
    tay                     ; Y = 2 * pair
    sep #$20
    .a8
    lda a:vec_mac_a,y
    sta M7A                 ; M7A low byte
    lda a:vec_mac_a+1,y
    sta M7A                 ; M7A high byte
    lda a:vec_mac_b,x
    sta M7B                 ; M7B signed 8-bit multiplier

    ; Read all 3 signed 24-bit product bytes and fold into CRC-16 + 32-bit signed sum
    lda MPYL
    sta z:DP_TMP0
    jsr crc16_update
    lda MPYM
    sta z:DP_TMP0+1
    jsr crc16_update
    lda MPYH
    sta z:DP_TMP1
    jsr crc16_update

    ; Sign-extend 24-bit product (DP_TMP0, DP_TMP0+1, DP_TMP1) to 32-bit
    lda z:DP_TMP1
    bmi @k2_neg
    stz z:DP_TMP1+1
    bra @k2_add
@k2_neg:
    lda #$ff
    sta z:DP_TMP1+1
@k2_add:
    rep #$20
    .a16
    clc
    lda z:DP_SUM_LO
    adc z:DP_TMP0
    sta z:DP_SUM_LO
    lda z:DP_SUM_HI
    adc z:DP_TMP1
    sta z:DP_SUM_HI
    sep #$20
    .a8

    inx
    cpx #32
    bne @k2_lp
    rep #$20
    .a16
    lda z:DP_SUM_LO
    sta a:W_REC+26
    lda z:DP_SUM_HI
    sta a:W_REC+28
    lda z:DP_CRC
    sta a:W_REC+30
    sep #$20
    .a8

    ; --- K3: 5A22 Hardware Multiplier ($4202/$4203) & Divider ($4204-$4206) ---
    ; Errata-safe waits: >= 48 master clocks after $4203, >= 96 master clocks after $4206.
    jsr crc16_init
    ldx #0
@k3_mul:
    lda a:vec_math_mul,x
    sta WRMPYA
    lda a:vec_math_mul+1,x
    sta WRMPYB
    nop
    nop
    nop
    nop
    nop
    lda RDMPYL
    jsr crc16_update
    lda RDMPYL+1
    jsr crc16_update
    inx
    inx
    cpx #16
    bne @k3_mul

    ldx #0
@k3_div:
    lda a:vec_math_div,x
    sta WRDIVL
    lda a:vec_math_div+1,x
    sta WRDIVH
    lda a:vec_math_div+2,x
    sta WRDIVB
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    lda RDDIVL
    jsr crc16_update
    lda RDDIVL+1
    jsr crc16_update
    lda RDMPYL
    jsr crc16_update
    lda RDMPYL+1
    jsr crc16_update
    inx
    inx
    inx
    cpx #24
    bne @k3_div
    rep #$20
    .a16
    lda z:DP_CRC
    sta a:W_REC+32
    sep #$20
    .a8

    ; --- K4: 16-lane Bit-Sliced Logic-Gate Network + Argmax-4 (16 probes) ---
    jsr crc16_init
    ldy #0
@k4_lp:
    lda a:vec_gate_probes,y
    sty a:W_CNT_SAVE
    jsr eval_gate_net
    ldy a:W_CNT_SAVE
    sta z:DP_TMP0
    lda z:DP_GATE_W
    jsr crc16_update
    lda z:DP_GATE_W+1
    jsr crc16_update
    lda z:DP_TMP0
    jsr crc16_update
    iny
    cpy #16
    bne @k4_lp
    rep #$20
    .a16
    lda z:DP_CRC
    sta a:W_REC+34
    sep #$20
    .a8

    ; --- Latch H/V end scanline and compute wrap-safe NTSC 262-line delta ---
    jsr latch_vct
    rep #$20
    .a16
    lda z:DP_TMP0
    sta a:W_REC+38
    clc
    adc #262
    sec
    sbc a:W_REC+36
    cmp #262
    bcc @sl_ok
    sec
    sbc #262
@sl_ok:
    sta a:W_REC+40
    lda a:W_NMI_CNT
    sta a:W_REC+42
    stz a:W_REC+44                  ; spc_ticks = 0 (SPC inactive)

    ; --- Fill receipt header & live ROM identity fields ---
    ; Magic "T4SR" loaded from ROM constant (avoids $3454 literal in code)
    lda a:receipt_magic_bytes
    sta a:W_REC+0
    lda a:receipt_magic_bytes+2
    sta a:W_REC+2
    ; Format version = 1
    lda #$0001
    sta a:W_REC+4
    ; Class flags = $0003 (bit0=CPU_EXACT, bit1=CPU_TIMING)
    lda #$0003
    sta a:W_REC+6
    ; Live ROM internal checksum ($00:FFDE) and complement ($00:FFDC)
    lda a:$ffde
    sta a:W_REC+16
    lda a:$ffdc
    sta a:W_REC+18
    sep #$20
    .a8

    ; Copy 8-byte build/format ROM tag "T4SCR01\0" into W_REC+8..15
    ldx #0
@tag_lp:
    lda a:rom_tag,x
    sta a:W_REC+8,x
    inx
    cpx #8
    bne @tag_lp

    ; Compute payload CRC-16/CCITT-FALSE over W_REC[0..58) -> W_REC+58..59
    jsr crc16_init
    ldx #0
@rcrc_lp:
    lda a:W_REC,x
    jsr crc16_update
    inx
    cpx #58
    bne @rcrc_lp
    rep #$20
    .a16
    lda z:DP_CRC
    sta a:W_REC+58
    sep #$20
    .a8

    ; Copy bytes 0..59 (including payload_crc16!) to battery SRAM $70:0000..$70:003B
    ldx #0
@wr_sram:
    lda a:W_REC,x
    sta f:SRAM_REC,x
    inx
    cpx #60
    bne @wr_sram

    ; Commit-last DONE marker ("DONE" = $44, $4F, $4E, $45) written STRICTLY LAST!
    lda #'D'
    sta a:W_REC+60
    sta f:SRAM_REC+60
    lda #'O'
    sta a:W_REC+61
    sta f:SRAM_REC+61
    lda #'N'
    sta a:W_REC+62
    sta f:SRAM_REC+62
    lda #'E'
    sta a:W_REC+63
    sta f:SRAM_REC+63

    lda #1
    sta a:W_DONE_CPU
@halt:
    bra @halt
.endproc

; --- Fixed Deterministic Test Vectors (verified by independent Rust host reference) ---
.byte "T4S-CONSOLE-RECEIPT-V1", 0

receipt_magic_bytes:
    .byte "T4SR"

rom_tag:
    .byte "T4SCR01", 0

vec_crc64:
    .byte $54,$34,$53,$52,$01,$23,$45,$67,$89,$ab,$cd,$ef,$fe,$dc,$ba,$98
    .byte $76,$54,$32,$10,$00,$ff,$55,$aa,$11,$22,$33,$44,$7f,$80,$81,$fe
    .byte $de,$ad,$be,$ef,$ca,$fe,$ba,$be,$ac,$e1,$b4,$00,$10,$21,$ff,$ff
    .byte $01,$02,$04,$08,$10,$20,$40,$80,$13,$37,$42,$69,$9a,$bc,$de,$f0

; 32 signed 16-bit M7A operands (LE)
vec_mac_a:
    .word $0000, $0001, $ffff, $007f, $ff80, $0100, $ff00, $7fff
    .word $8000, $1234, $edc0, $4001, $bfff, $0080, $ff7f, $2545
    .word $dcba, $3556, $cba9, $5555, $aaaa, $0f0f, $f0f0, $00ff
    .word $ff01, $7f00, $80ff, $0abc, $f544, $1357, $eca9, $7ffe

; 32 signed 8-bit M7B operands
vec_mac_b:
    .byte $00, $01, $ff, $7f, $80, $02, $fe, $7f
    .byte $80, $55, $aa, $13, $ed, $40, $c0, $7e
    .byte $81, $33, $cc, $07, $f9, $1f, $e1, $7f
    .byte $80, $2a, $d6, $05, $fb, $61, $9f, $ff

; 8 x [WRMPYA, WRMPYB] unsigned 8x8 pairs
vec_math_mul:
    .byte $00,$00, $01,$01, $ff,$ff, $7f,$80
    .byte $12,$34, $ab,$cd, $55,$aa, $fe,$02

; 8 x [WRDIVL, WRDIVH, WRDIVB] unsigned 16/8 cases (including div-by-zero!)
vec_math_div:
    .byte $00,$00,$01, $ff,$ff,$01, $ff,$ff,$ff, $34,$12,$07
    .byte $00,$80,$10, $cd,$ab,$23, $fe,$ff,$00, $e1,$ac,$0d

; 4 x [rot_b, gate_op, c_mask_lo, c_mask_hi] for 16-lane bit-sliced gate network
vec_gate_layers:
    .byte 3, 2, $5a, $a5
    .byte 5, 4, $33, $cc
    .byte 7, 1, $0f, $f0
    .byte 1, 6, $19, $84

; 16 probe inputs for gate network
vec_gate_probes:
    .byte $00,$01,$02,$04,$08,$10,$20,$40
    .byte $80,$55,$aa,$3c,$c3,$7f,$fe,$ff

.segment "HEADER"
    .byte "T4S CONSOLE RECEIPT  "
    .byte $20, $02, $05, $03, $01, $00, $00
    .word 0, 0

.segment "VECTORS"
    .word 0, 0, rti_stub, rti_stub, rti_stub, nmi_handler, 0, rti_stub
    .word 0, 0, rti_stub, 0, rti_stub, nmi_handler, reset, rti_stub
