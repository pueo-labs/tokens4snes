; 4 MiB HiROM ($31), 6 MiB ExHiROM ($35, D24) and FastROM packed-weight fetch diagnostic (#105).
; Original 65816 assembly. Assemble with one of:
;   BOARD_HIROM4M   (cfg/hirom4m.cfg)   : 4 MiB FastROM HiROM bank/mirror + 32 KiB SRAM probe
;   BOARD_EXHIROM6M (cfg/exhirom6m.cfg) : 6 MiB FastROM ExHiROM lower/upper + 32 KiB SRAM probe
;   FETCH_MODE=1    (cfg/hirom4m.cfg)   : 48 KiB HiROM FastROM linear bank ($C1:0000) fetch
;   FETCH_MODE=2    (cfg/lorom256.cfg)  : 48 KiB LoROM FastROM bank-switched ($81/$82:8000) fetch
;   FETCH_MODE=3    (cfg/lorom256.cfg)  : 48 KiB LoROM FastROM long-indexed ($81/$82:8000) fetch
;   FETCH_MODE=4    (cfg/exhirom6m.cfg) : 48 KiB ExHiROM SlowROM upper-2MiB ($41:0000) fetch

.p816
.smart
.include "hw.inc"
.include "ppu_init.inc"

.ifndef FETCH_MODE
FETCH_MODE = 0
.endif

.segment "CODE"

.proc rti_stub
    rti
.endproc

; NMI fires at VBlank in bank $00 while DBR may point at a ROM data bank ($C1/$41/$81/$82).
; Save/restore DBR and 16-bit A so the frame counter and RDNMI read always hit system bank $00.
.proc nmi_handler
    rep #$20
    .a16
    pha
    phb
    sep #$20
    .a8
    lda #$00
    pha
    plb
    lda a:$4210
    rep #$20
    .a16
    inc a:$0020
    plb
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
.if .defined(BOARD_EXHIROM6M) .or (::FETCH_MODE = 4)
    jml f:fast_entry
.else
    jml f:fast_entry + $800000
.endif
.endproc

.if .defined(BOARD_EXHIROM6M) .or (::FETCH_MODE = 4)
.segment "FASTCODE"
.endif

; Atomic NMI-counter + H/V + STAT78 stamp stored at $0030+X (7 bytes).
; Caller must hold DBR=$80, A8, X16, D=$0000.
.proc record_mark
    .a8
    .i16
@retry:
    lda a:$0020
    sta z:$00
    lda a:$0021
    sta z:$01
    lda a:$213f         ; reset $213C/$213D low/high latch
    lda a:$2137         ; latch H/V counters
    lda a:$213c
    sta a:$0032,x
    lda a:$213c
    sta a:$0033,x
    lda a:$213d
    sta a:$0034,x
    lda a:$213d
    sta a:$0035,x
    lda a:$213f
    sta a:$0036,x
    lda a:$0020
    cmp z:$00
    bne @retry
    lda a:$0021
    cmp z:$01
    bne @retry
    lda z:$00
    sta a:$0030,x
    lda z:$01
    sta a:$0031,x
    rts
.endproc

.proc fast_entry
    rep #$30
    .a16
    .i16
    ldx #$01ff
    txs
    lda #$0000
    tcd
    sep #$20
    .a8
    phk
    plb                 ; DBR = $80 (FastROM system mirror)
    stz NMITIMEN
    stz HDMAEN
    lda #$80
    sta INIDISP
    ppu_quiet

    ; Clear status and timing area ($0010..$003F).
    rep #$20
    .a16
    stz a:$0010
    stz a:$0012
    stz a:$0014
    stz a:$0016
    stz a:$0020
    sep #$20
    .a8
    phk
    pla
    sta a:$0012         ; record live FastROM PBR ($80)

.ifdef BOARD_HIROM4M
    lda #$01
    sta a:$0014
    rep #$20
    .a16
    ; Read 10 ROM probes spanning bank 0 low/high, SlowROM/FastROM mirrors, 2 MiB and 4 MiB ceiling.
    lda f:$c00000
    sta a:$0400
    lda f:$400000       ; SlowROM mirror of $C0:0000
    sta a:$0402
    lda f:$c19000       ; bank 1 upper half (file 0x019000)
    sta a:$0404
    lda f:$819000       ; FastROM system mirror of $C1:9000
    sta a:$0406
    lda f:$019000       ; SlowROM system mirror of $C1:9000
    sta a:$0408
    lda f:$df0000       ; 2 MiB boundary low (file 0x1F0000)
    sta a:$040a
    lda f:$9f8000       ; FastROM system mirror of $DF:8000 (file 0x1F8000)
    sta a:$040c
    lda f:$7d0000       ; SlowROM mirror of $FD:0000 (file 0x3D0000)
    sta a:$040e
    lda f:$ff0000       ; top bank low (file 0x3F0000)
    sta a:$0410
    lda f:$fff000       ; top of 4 MiB (file 0x3FF000)
    sta a:$0412

    ; Write distinct 16-bit tags to all four 8 KiB banks of 32 KiB battery SRAM ($B0-$B3:6000-$7FFF).
    lda #$a001
    sta f:$b06000
    lda #$a002
    sta f:$b07ffe
    lda #$a101
    sta f:$b16000
    lda #$a102
    sta f:$b17ffe
    lda #$a201
    sta f:$b26000
    lda #$a202
    sta f:$b27ffe
    lda #$a301
    sta f:$b36000
    lda #$a302
    sta f:$b37ffe

    ; Read all 8 SRAM slots back after every write to verify zero aliasing across 32 KiB.
    lda f:$b06000
    sta a:$0420
    lda f:$b07ffe
    sta a:$0422
    lda f:$b16000
    sta a:$0424
    lda f:$b17ffe
    sta a:$0426
    lda f:$b26000
    sta a:$0428
    lda f:$b27ffe
    sta a:$042a
    lda f:$b36000
    sta a:$042c
    lda f:$b37ffe
    sta a:$042e
    ; Verify SlowROM SRAM mirror ($30-$33:6000) and 32 KiB wrap-around ($B4:6000 == $B0:6000).
    lda f:$306000
    sta a:$0430
    lda f:$316000
    sta a:$0432
    lda f:$326000
    sta a:$0434
    lda f:$336000
    sta a:$0436
    lda f:$b46000
    sta a:$0438

    sep #$20
    .a8
    lda #$01
    sta a:$0010
@halt_hi:
    bra @halt_hi
.endif

.ifdef BOARD_EXHIROM6M
    lda #$02
    sta a:$0014
    rep #$20
    .a16
    ; Read 15 ROM probes proving lower 4 MiB FastROM ($80-$FF) vs upper 2 MiB SlowROM ($00-$7D).
    lda f:$c00000       ; file 0x000000 (lower 4 MiB low)
    sta a:$0400
    lda f:$c19000       ; file 0x019000 (lower 4 MiB bank 1 high)
    sta a:$0402
    lda f:$819000       ; FastROM system mirror of $C1:9000 -> file 0x019000
    sta a:$0404
    lda f:$df0000       ; file 0x1F0000
    sta a:$0406
    lda f:$ff0000       ; file 0x3F0000
    sta a:$0408
    lda f:$fff000       ; file 0x3FF000
    sta a:$040a
    lda f:$bff000       ; FastROM system mirror of $FF:F000 -> file 0x3FF000
    sta a:$040c
    lda f:$400000       ; file 0x400000 (start of upper 2 MiB SlowROM)
    sta a:$040e
    lda f:$600000       ; 2 MiB mirror of $40:0000 in $60-$7D -> file 0x400000
    sta a:$0410
    lda f:$419000       ; file 0x419000 (upper 2 MiB bank 1 high)
    sta a:$0412
    lda f:$019000       ; SlowROM system mirror of $41:9000 -> file 0x419000 (differs from $81:9000!)
    sta a:$0414
    lda f:$4f0000       ; file 0x4F0000 (5 MiB boundary)
    sta a:$0416
    lda f:$5f0000       ; file 0x5F0000 (last bank low)
    sta a:$0418
    lda f:$5ff000       ; file 0x5FF000 (top of 6 MiB)
    sta a:$041a
    lda f:$1ff000       ; SlowROM system mirror of $5F:F000 -> file 0x5FF000
    sta a:$041c

    ; Write and read back all four 8 KiB banks of 32 KiB battery SRAM ($B0-$B3:6000-$7FFF).
    lda #$b001
    sta f:$b06000
    lda #$b002
    sta f:$b07ffe
    lda #$b101
    sta f:$b16000
    lda #$b102
    sta f:$b17ffe
    lda #$b201
    sta f:$b26000
    lda #$b202
    sta f:$b27ffe
    lda #$b301
    sta f:$b36000
    lda #$b302
    sta f:$b37ffe

    lda f:$b06000
    sta a:$0420
    lda f:$b07ffe
    sta a:$0422
    lda f:$b16000
    sta a:$0424
    lda f:$b17ffe
    sta a:$0426
    lda f:$b26000
    sta a:$0428
    lda f:$b27ffe
    sta a:$042a
    lda f:$b36000
    sta a:$042c
    lda f:$b37ffe
    sta a:$042e
    lda f:$b46000       ; 32 KiB wrap-around check == $B0:6000
    sta a:$0430

    sep #$20
    .a8
    lda #$01
    sta a:$0010
@halt_ex:
    bra @halt_ex
.endif

.if ::FETCH_MODE > 0
    lda #(10 + ::FETCH_MODE)
    sta a:$0014

    ; Enable VBlank NMI and sync past VBlank start so the start stamp sits cleanly in active scan.
    lda a:$4210
    lda #$80
    sta NMITIMEN
@wait_nmi:
    lda a:$0020
    beq @wait_nmi
@wait_active:
    lda a:$4212
    bmi @wait_active
    ldx #$0400
@settle:
    dex
    bne @settle

    ; Start timing stamp (stored at $0030..$0036).
    ldx #$0000
    jsr record_mark

    ; 256 rows x 192 column-major packed weight bytes = 49,152 bytes ($C000, 48 KiB).
    ; Page-aligned columns ($xx00) indexed by 8-bit X (SEP #$10) matching bench_ternary.s:
    ; zero page crossings, zero data-dependent branches, exact 4-cycle abs,X vs 5-cycle long,X.
    sep #$30
    .a8
    .i8
.if ::FETCH_MODE = 1 .or ::FETCH_MODE = 4
    ; Linear 64 KiB bank: HiROM FastROM ($C1:0000) or ExHiROM SlowROM upper 2 MiB ($41:0000).
.if ::FETCH_MODE = 1
    lda #$c1
.else
    lda #$41
.endif
    pha
    plb
    ldx #$00
@lin_row:
    lda #$00
    clc
    .repeat 96, pair
        adc a:$0200 * (pair + 32),x
        eor a:$0200 * (pair + 32) + $0100,x
    .endrepeat
    sta f:$7e0500,x
    inx
    beq :+
    jmp @lin_row
:
    lda #$80
    pha
    plb
.elseif ::FETCH_MODE = 2
    ; LoROM FastROM bank-switched: cols 0..127 in $81:8000-$FFFF, cols 128..191 in $82:8000-$BFFF.
    ; Crossing the 32 KiB LoROM boundary requires two DBR reloads per row (512 switches / 256 rows).
    ldx #$00
@lo_row:
    lda #$81
    pha
    plb
    lda #$00
    clc
    .repeat 64, pair
        adc a:$0200 * (pair + 64),x
        eor a:$0200 * (pair + 64) + $0100,x
    .endrepeat
    pha
    lda #$82
    pha
    plb
    pla
    .repeat 32, pair
        adc a:$0200 * (pair + 64),x
        eor a:$0200 * (pair + 64) + $0100,x
    .endrepeat
    sta f:$7e0500,x
    inx
    beq :+
    jmp @lo_row
:
    lda #$80
    pha
    plb
.elseif ::FETCH_MODE = 3
    ; LoROM FastROM long-indexed ($81:8000 cols 0..127, $82:8000 cols 128..191), DBR=$80.
    ldx #$00
@long_row:
    lda #$00
    clc
    .repeat 64, pair
        adc f:$810000 + $0200 * (pair + 64),x
        eor f:$810100 + $0200 * (pair + 64),x
    .endrepeat
    .repeat 32, pair
        adc f:$820000 + $0200 * (pair + 64),x
        eor f:$820100 + $0200 * (pair + 64),x
    .endrepeat
    sta f:$7e0500,x
    inx
    beq :+
    jmp @long_row
:
.endif

    rep #$10
    .i16
    ; End timing stamp (stored at $0037..$003D).
    ldx #$0007
    jsr record_mark

    ; Compute 16-bit sum of the 256 row digests at $0016..$0017.
    rep #$20
    .a16
    stz z:$08
    ldx #$0000
@sum_loop:
    lda a:$0500,x
    and #$00ff
    clc
    adc z:$08
    sta z:$08
    inx
    cpx #$0100
    bne @sum_loop
    lda z:$08
    sta a:$0016

    sep #$20
    .a8
    lda #$01
    sta a:$0010
@halt_fetch:
    bra @halt_fetch
.endif
.endproc

.segment "CODE"
marker:
    .byte "TOKENS4SNES-BOARDS", 0

.segment "HEADER"
.ifdef BOARD_HIROM4M
    .byte "HIROM 4M BOARD BENCH "
    .byte $31, $02, $0c, $05, $01, $00, $00
.elseif .defined(BOARD_EXHIROM6M)
    .byte "EXHIROM 6M BOARD     "
    .byte $35, $02, $0d, $05, $01, $00, $00
.elseif FETCH_MODE = 1
    .byte "FETCH HIROM LINEAR   "
    .byte $31, $02, $0c, $05, $01, $00, $00
.elseif FETCH_MODE = 4
    .byte "FETCH EXHIROM UPPER  "
    .byte $35, $02, $0d, $05, $01, $00, $00
.else
    .byte "FETCH LOROM FASTROM  "
    .byte $30, $00, $08, $00, $01, $00, $00
.endif
    .word $0000, $0000

.segment "VECTORS"
    .word $0000, $0000
    .word rti_stub, rti_stub, rti_stub, nmi_handler
    .word $0000, rti_stub
    .word $0000, $0000
    .word rti_stub, $0000, rti_stub, rti_stub
    .word reset, rti_stub

; Mirror the 64-byte ExHiROM header at $80:FFC0 (file 0x00FFC0) so emulators that score
; file offset 0 before detecting ExHiROM never misclassify unheadered images as 512-byte SMC.
.if .defined(BOARD_EXHIROM6M) .or (::FETCH_MODE = 4)
.segment "FASTHEADER"
.ifdef BOARD_EXHIROM6M
    .byte "EXHIROM 6M BOARD     "
    .byte $35, $02, $0d, $05, $01, $00, $00
.else
    .byte "FETCH EXHIROM UPPER  "
    .byte $35, $02, $0d, $05, $01, $00, $00
.endif
    .word $0000, $0000
.segment "FASTVECTORS"
    .word $0000, $0000
    .word rti_stub, rti_stub, rti_stub, nmi_handler
    .word $0000, rti_stub
    .word $0000, $0000
    .word rti_stub, $0000, rti_stub, rti_stub
    .word reset, rti_stub
.endif
