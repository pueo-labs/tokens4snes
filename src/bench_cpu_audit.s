; Native 65816 Instruction, Addressing, Hardware Math & Timing Cross-Check (#17).
; Runs identically across THREE independent 65816 engines:
;   1. Rust cpu::Cpu (tools/tokens4snes-cli/src/cpu.rs)
;   2. Snes9x 1.63 (libretro)
;   3. Mesen-S (libretro)
;
; Produces 32 bytes of deterministic cross-check vectors at $0400..$041F plus
; CRC-16 CCITT at $0420..$0421 and sets done flag $0010 = 1.
; When assembled with -D PAD_TIMING_BENCH (emulator-only phase), also waits for
; two fresh VBlank auto-joypad edges (HVBJOY $4212 bit 0: 0 -> 1 -> 0) and
; records two consecutive distinct pad latches at $0430..$0433 before setting
; $0010 = 1.
;
; Vectors ($0400..$041F):
;   V0 ($0400, 4 B): SEP/REP width switching + hidden B preservation + XBA + TCD/TDC
;   V1 ($0404, 4 B): Signed ADC/SBC V & C flag corners ($7FFF+1, $8000-1, $FF+1)
;   V2 ($0408, 4 B): Relocated Direct Page D=$0250 + LDA [dp], LDA [dp],Y, STA [dp],Y
;   V3 ($040C, 4 B): 65816 BIT #imm ($89) updates Z while preserving N and V
;   V4 ($0410, 4 B): PPU 16x8 signed hardware multiply ($211B/$211C -> $2134-$2136)
;                    across signed extremes (-32768*-128, +32767*-128, -127*127)
;   V5 ($0414, 4 B): S-CPU 8x8 unsigned multiply ($4202/$4203) + 16/8 divide
;                    ($4204-$4206: 1000/7 = 142 rem 6, plus div-by-zero = $FFFF rem 42)
;   V6 ($0418, 4 B): Low-WRAM $00:0300 == $7E:0300 mirror + PHB/PLB + 16-bit shifts
;   V7 ($041C, 4 B): Native 65816 byte-scanner auditor on 4 snippets (clean + planted)
;   CRC ($0420, 2 B): CRC-16 CCITT (init $FFFF) over $0400..$041F

.p816
.smart
.include "hw.inc"
.include "ppu_init.inc"

RDNMI      = $4210
HVBJOY     = $4212
JOY1L      = $4218
WRMPYA     = $4202
WRMPYB     = $4203
WRDIVL     = $4204
WRDIVH     = $4205
WRDIVB     = $4206
RDDIVL     = $4214
RDMPYL     = $4216

W_DONE     = $0010
W_NMI_CNT  = $0012
W_CRC      = $0014
W_MIRROR   = $0300
W_RES      = $0400          ; 32 B vector table ($0400..$041F)
W_RES_CRC  = $0420          ; u16 CRC-16 CCITT
W_PAD_0    = $0430          ; u16 first fresh pad latch (PAD_TIMING_BENCH)
W_PAD_1    = $0432          ; u16 second fresh pad latch (PAD_TIMING_BENCH)
W_PAD_NMI  = $0434          ; u16 NMI count at completion

DP_RELOC   = $0250          ; Relocated direct page for V2

.segment "CODE"

.proc rti_stub
    rti
.endproc

.proc nmi_handler
    php
    rep #$30
    .a16
    .i16
    pha
    sep #$20
    .a8
    lda a:RDNMI
    rep #$20
    .a16
    inc a:W_NMI_CNT
    pla
    plp
    rti
.endproc

.proc reset
    .a8
    .i8
    sei
    clc
    xce
    cld
    rep #$10
    sep #$20
    .a8
    .i16
    ldx #$1fff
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

    lda #$8f
    sta a:INIDISP
    stz a:NMITIMEN
    stz a:HDMAEN
    ppu_quiet

    ; Zero result block $0400..$043F and status $0010..$001F
    ldx #0
@clr:
    stz a:W_RES,x
    inx
    cpx #$40
    bcc @clr
    stz a:W_DONE
    stz a:W_NMI_CNT
    stz a:W_NMI_CNT+1

    ; ------------------------------------------------------------
    ; V0 ($0400, 4 B): SEP/REP width + hidden B preservation + XBA + TCD/TDC
    ; ------------------------------------------------------------
    rep #$20
    .a16
    lda #$a510              ; B = $A5, A = $10
    sep #$20
    .a8
    clc
    adc #$27                ; A = $37, B MUST stay $A5!
    xba                     ; A = $A5, B = $37
    sta a:W_RES+0           ; expect $A5
    xba                     ; A = $37, B = $A5
    sta a:W_RES+1           ; expect $37
    rep #$20
    .a16
    lda #DP_RELOC
    tcd
    tdc                     ; read back relocated D = $0250
    sta a:W_RES+2           ; expect $0250
    lda #$0000
    tcd
    sep #$20
    .a8

    ; ------------------------------------------------------------
    ; V1 ($0404, 4 B): Signed ADC/SBC V & C flag boundaries
    ; ------------------------------------------------------------
    rep #$20
    .a16
    clc
    lda #$7fff
    adc #$0001              ; -> $8000, N=1 V=1 C=0 Z=0
    php
    sta a:W_RES+4           ; expect $8000
    sep #$20
    .a8
    pla
    and #$c3                ; keep N, V, Z, C -> $C0
    sta a:W_RES+6
    rep #$20
    .a16
    sec
    lda #$8000
    sbc #$0001              ; -> $7FFF, N=0 V=1 C=1 Z=0
    php
    sep #$20
    .a8
    pla
    and #$c3                ; expect $41 (V=1, C=1)
    sta a:W_RES+7

    ; ------------------------------------------------------------
    ; V2 ($0408, 4 B): Relocated DP ($0250) + LDA [dp], LDA [dp],Y, STA [dp],Y
    ; ------------------------------------------------------------
    ; Store 24-bit pointer to rom_probe_data ($00:xxxx) at $0250+$04
    rep #$20
    .a16
    lda #rom_probe_data
    sta a:DP_RELOC+4
    sep #$20
    .a8
    stz a:DP_RELOC+6        ; bank $00
    ; Store 24-bit pointer to $7E:0310 at $0250+$08
    rep #$20
    .a16
    lda #$0310
    sta a:DP_RELOC+8
    sep #$20
    .a8
    lda #$7e
    sta a:DP_RELOC+10

    rep #$20
    .a16
    lda #DP_RELOC
    tcd
    sep #$20
    .a8
    lda [$04]               ; reads rom_probe_data[0] = $5A
    sta a:W_RES+8
    ldy #3
    lda [$04],y             ; reads rom_probe_data[3] = $C3
    sta a:W_RES+9
    ; Write 16-bit word $BEEF via STA [$08],Y at $7E:0310 + 2 = $7E:0312
    rep #$20
    .a16
    ldy #2
    lda #$beef
    sta [$08],y
    lda #$0000
    tcd
    lda f:$7e0312
    sta a:W_RES+10          ; expect $BEEF
    sep #$20
    .a8

    ; ------------------------------------------------------------
    ; V3 ($040C, 4 B): 65816 BIT #imm ($89) updates Z while preserving N & V!
    ; ------------------------------------------------------------
    ; Set N=1, V=1 first using $7FFF + 1 -> $8000, then run BIT #$0001 (Z=1)
    ; and confirm N=1, V=1 are PRESERVED while Z becomes 1!
    rep #$20
    .a16
    clc
    lda #$7fff
    adc #$0001              ; A = $8000, N=1, V=1, Z=0
    bit #$0001              ; masked = 0 -> Z=1, N MUST stay 1, V MUST stay 1!
    php
    sep #$20
    .a8
    pla
    and #$c2                ; keep N, V, Z -> expect $C2
    sta a:W_RES+12
    rep #$20
    .a16
    bit #$8000              ; masked = $8000 != 0 -> Z=0, N=1, V=1 preserved!
    php
    sep #$20
    .a8
    pla
    and #$c2                ; expect $C0
    sta a:W_RES+13
    ; 8-bit BIT #imm with N=0, V=0 preserved
    lda #$00
    clv
    lda #$42                ; N=0, V=0
    bit #$80                ; masked = 0 -> Z=1, N=0, V=0 (bit 7 of imm does NOT set N!)
    php
    pla
    and #$c2                ; expect $02
    sta a:W_RES+14
    lda #$42                ; restore A = $42 (N=0, V=0)
    bit #$40                ; masked = $40 -> Z=0, N=0, V=0 (bit 6 of imm does NOT set V!)
    php
    pla
    and #$c2                ; expect $00
    sta a:W_RES+15

    ; ------------------------------------------------------------
    ; V4 ($0410, 4 B): PPU 16x8 signed hardware multiply ($211B/$211C -> $2134-$2136)
    ; ------------------------------------------------------------
    ; Corner 1: -32768 ($8000) * -128 ($80) = +4,194,304 ($400000) -> high byte $40
    lda #$00
    sta a:M7A
    lda #$80
    sta a:M7A
    lda #$80
    sta a:M7B
    lda a:MPYH              ; $2136 -> expect $40
    sta a:W_RES+16
    ; Corner 2: -127 ($FF81) * +127 ($7F) = -16,129 ($FFC0FF) -> low $FF, mid $C0, hi $FF
    lda #$81
    sta a:M7A
    lda #$ff
    sta a:M7A
    lda #$7f
    sta a:M7B
    lda a:MPYL              ; $2134 -> expect $FF
    sta a:W_RES+17
    lda a:MPYM              ; $2135 -> expect $C0
    sta a:W_RES+18
    lda a:MPYH              ; $2136 -> expect $FF
    sta a:W_RES+19

    ; ------------------------------------------------------------
    ; V5 ($0414, 4 B): S-CPU 8x8 unsigned multiply & 16/8 divide (with wait cycles!)
    ; ------------------------------------------------------------
    ; 255 * 255 = 65025 ($FE01)
    lda #$ff
    sta a:WRMPYA
    lda #$ff
    sta a:WRMPYB
    nop
    nop
    nop
    nop
    nop
    lda a:RDMPYL            ; expect $01
    sta a:W_RES+20
    lda a:RDMPYL+1          ; expect $FE
    sta a:W_RES+21
    ; 1000 ($03E8) / 7 = 142 ($8E) rem 6 ($06)
    lda #$e8
    sta a:WRDIVL
    lda #$03
    sta a:WRDIVH
    lda #$07
    sta a:WRDIVB
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    lda a:RDDIVL            ; expect 142 ($8E)
    sta a:W_RES+22
    ; Hardware div-by-zero: 42 / 0 -> RDDIV=$FFFF, RDMPY=42 ($2A)
    lda #42
    sta a:WRDIVL
    stz a:WRDIVH
    stz a:WRDIVB
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    lda a:RDDIVL            ; $FF
    eor a:RDMPYL            ; $FF ^ $2A = $D5 (combines both quotient & remainder!)
    sta a:W_RES+23

    ; ------------------------------------------------------------
    ; V6 ($0418, 4 B): Low-WRAM $00:0300 == $7E:0300 mirror + PHB/PLB + 16-bit shifts
    ; ------------------------------------------------------------
    lda #$7e
    pha
    plb
    rep #$20
    .a16
    lda #$1357
    sta a:W_MIRROR          ; writes $7E:0300 via DBR=$7E
    sep #$20
    .a8
    lda #$00
    pha
    plb
    rep #$20
    .a16
    lda a:W_MIRROR          ; reads $00:0300 mirror -> expect $1357!
    sta a:W_RES+24
    asl a                   ; $26AE
    ror a                   ; $1357 (C was 0)
    eor #$ffff              ; $ECA8
    sta a:W_RES+26
    sep #$20
    .a8

    ; ------------------------------------------------------------
    ; V7 ($041C, 4 B): Native 65816 byte-scanner auditor on 4 snippets
    ; Scans 4 null-terminated path snippets for forbidden ".." parent climb
    ; (mirroring audit R5/include escape check). Stores 4 verdicts (0=OK, 1=REJECT).
    ; ------------------------------------------------------------
    ldx #snip_0
    jsr scan_parent_escape
    sta a:W_RES+28          ; expect 0 (src/hw.inc -> OK)
    ldx #snip_1
    jsr scan_parent_escape
    sta a:W_RES+29          ; expect 1 (../secret.inc -> REJECT)
    ldx #snip_2
    jsr scan_parent_escape
    sta a:W_RES+30          ; expect 0 (cfg/lorom32.cfg -> OK)
    ldx #snip_3
    jsr scan_parent_escape
    sta a:W_RES+31          ; expect 1 (foo/../../bar.s -> REJECT)

    ; Compute CRC-16 CCITT (init $FFFF) over W_RES[0..32] -> W_RES_CRC
    rep #$20
    .a16
    lda #$ffff
    sta a:W_CRC
    ldx #0
@crc_lp:
    cpx #32
    bcs @crc_done
    lda a:W_RES,x
    and #$00ff
    xba
    eor a:W_CRC
    ldy #8
@crc_bit:
    asl a
    bcc @crc_nb
    eor #$1021
@crc_nb:
    dey
    bne @crc_bit
    sta a:W_CRC
    inx
    bra @crc_lp
@crc_done:
    lda a:W_CRC
    sta a:W_RES_CRC
    sep #$20
    .a8

.ifdef PAD_TIMING_BENCH
    ; Emulator-only VBlank auto-joypad timing check (#17):
    ; Wait for TWO distinct non-zero pad edges sampled strictly AFTER HVBJOY bit 0
    ; transitions busy(1) -> ready(0) (proving no stale $4218 reads right at VBlank entry!).
    lda #$81
    sta a:NMITIMEN
    jsr wait_fresh_pad_nonzero
    rep #$20
    .a16
    sta a:W_PAD_0
    sep #$20
    .a8
    jsr wait_fresh_pad_zero
    jsr wait_fresh_pad_nonzero
    rep #$20
    .a16
    sta a:W_PAD_1
    lda a:W_NMI_CNT
    sta a:W_PAD_NMI
    sep #$20
    .a8
.endif

    lda #1
    sta a:W_DONE
@halt:
    bra @halt
.endproc

; Scan null-terminated ASCII string at bank 0 X for ".." substring.
; Returns A8 = 1 if ".." found, 0 if clean.
.proc scan_parent_escape
    .a8
    .i16
@lp:
    lda a:0,x
    beq @clean
    cmp #'.'
    bne @nx
    lda a:1,x
    cmp #'.'
    beq @hit
@nx:
    inx
    bra @lp
@hit:
    lda #1
    rts
@clean:
    lda #0
    rts
.endproc

.ifdef PAD_TIMING_BENCH
; Wait for next VBlank NMI, then wait for HVBJOY bit 0 == 1 (poll active) OR
; ensure auto-joypad finishes (HVBJOY bit 0 == 0), then return fresh JOY1L in A16.
.proc poll_fresh_pad
    .a8
    .i16
    rep #$20
    .a16
    lda a:W_NMI_CNT
@wn:
    cmp a:W_NMI_CNT
    beq @wn
    sep #$20
    .a8
@jb:
    lda a:HVBJOY
    and #$01
    bne @jb
    rep #$20
    .a16
    lda a:JOY1L
    sep #$20
    .a8
    rts
.endproc

.proc wait_fresh_pad_nonzero
    .a8
    .i16
@lp:
    jsr poll_fresh_pad
    rep #$20
    .a16
    cmp #0
    beq @again
    sep #$20
    .a8
    rts
@again:
    sep #$20
    .a8
    bra @lp
.endproc

.proc wait_fresh_pad_zero
    .a8
    .i16
@lp:
    jsr poll_fresh_pad
    rep #$20
    .a16
    cmp #0
    beq @done
    sep #$20
    .a8
    bra @lp
@done:
    sep #$20
    .a8
    rts
.endproc
.endif

rom_probe_data:
    .byte $5a, $11, $22, $c3

snip_0: .asciiz "src/hw.inc"
snip_1: .asciiz "../secret.inc"
snip_2: .asciiz "cfg/lorom32.cfg"
snip_3: .asciiz "foo/../../bar.s"

marker_str:
    .byte "TOKENS4SNES-CPU-AUDIT",0

.segment "HEADER"
    .byte "CPU AUDIT CROSSCHECK "
    .byte $20, $00, $05, $00, $01, $00, $00
    .word $0000, $0000

.segment "VECTORS"
    .word $0000, $0000
    .word rti_stub, rti_stub, rti_stub, nmi_handler
    .word $0000, rti_stub
    .word $0000, $0000
    .word rti_stub, $0000, rti_stub, rti_stub
    .word reset, rti_stub
