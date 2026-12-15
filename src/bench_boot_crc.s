; Cold-boot model-bank integrity check diagnostic over 13 LoROM banks (416 KiB).
;
; Compares four power-on verification modes against the exact same packed model
; banks (banks 1..13, 32 KiB each = 425,984 bytes):
;   1. BOOT_BITWISE            SlowROM blocking bitwise CRC-16/CCITT
;   2. BOOT_TABLE              SlowROM blocking 256-entry table CRC-16/CCITT
;   3. BOOT_TABLE + FASTROM    FastROM (3.58 MHz) blocking table CRC-16/CCITT
;   4. BOOT_TITLE_FIRST        Display title first, verify banks in background
;                              while NMI and joypad polling stay live (SlowROM/FastROM)
;
; WRAM mailbox ($0010-$001d):
;   $0010      DONE           1 once all configured model banks are checked
;   $0011      FAULT          0 if CRC matched expected, 1 on mismatch
;   $0012-13   GOT_CRC        computed CRC-16/CCITT-FALSE
;   $0014-15   WANT_CRC       embedded expected CRC-16/CCITT-FALSE
;   $0016-17   NMI_COUNT      VBlank NMIs observed during title-first check
;   $0018-19   PAD_SEEN       OR of JOY1L samples observed during check
;   $001a      BANKS_DONE     count of banks verified
;   $001b      FAST_FLAG      1 when executed from bank $80 with MEMSEL=1
;   $001c-1d   FIRST_VIS_NMI  NMI_COUNT when display was enabled

.p816
.smart
.include "hw.inc"
.include "ppu_init.inc"

CRC_L         = $00
CRC_H         = $01
CRC_END       = $02
CUR_BANK      = $04
BANKS_LEFT    = $05

DONE          = $10
FAULT         = $11
GOT_CRC       = $12
WANT_CRC      = $14
NMI_COUNT     = $16
PAD_SEEN      = $18
BANKS_DONE    = $1a
FAST_FLAG     = $1b
FIRST_VIS_NMI = $1c

.segment "CODE"

.proc rti_stub
    rti
.endproc

.proc boot_nmi
    rep #$30
    .a16
    .i16
    pha
    phx
    phy
    phb
    phd
    lda #0
    tcd
    sep #$20
    .a8
    phk
    plb
    lda f:$004210
    rep #$20
    .a16
    inc a:NMI_COUNT
    sep #$20
    .a8
@wait_start:
    lda f:$004212
    bmi :+
    bra @done
:
    and #1
    beq @wait_start
@wait_end:
    lda f:$004212
    and #1
    bne @wait_end
    rep #$20
    .a16
    lda f:$004218
    ora a:PAD_SEEN
    sta a:PAD_SEEN
@done:
    rep #$30
    .a16
    .i16
    pld
    plb
    ply
    plx
    pla
    rti
.endproc

.proc reset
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
    sep #$20
    .a8
    phk
    plb
    lda #$80
    sta INIDISP
    stz NMITIMEN
    stz HDMAEN
.ifdef FASTROM
    lda #1
    sta MEMSEL
    jml f:$800000 + fast_start
.endif
fast_start:
    phk
    plb
    rep #$30
    .a16
    .i16
    ; Clear low direct page and mailbox regardless of power-on RAM contents.
    lda #0
    ldx #$003e
@zero_dp:
    sta a:$0000,x
    dex
    dex
    bpl @zero_dp
    sep #$20
    .a8
    ppu_quiet
.ifdef FASTROM
    lda #1
    sta a:FAST_FLAG
.endif

.ifdef BOOT_TITLE_FIRST
    jsr show_title
    rep #$20
    .a16
    lda a:NMI_COUNT
    sta a:FIRST_VIS_NMI
    sep #$20
    .a8
    lda #$81
    sta NMITIMEN
    jsr verify_model_banks
    sep #$20
    .a8
    stz NMITIMEN
    lda #1
    sta a:DONE
.else
    jsr verify_model_banks
    jsr show_title
    rep #$20
    .a16
    lda a:NMI_COUNT
    sta a:FIRST_VIS_NMI
    sep #$20
    .a8
    lda #1
    sta a:DONE
.endif
forever:
    bra forever
.endproc

.proc verify_model_banks
    rep #$30
    .a16
    .i16
    lda #$ffff
    sta z:CRC_L
.ifdef FASTROM
    lda f:$800000 + meta_expected_crc
.else
    lda f:meta_expected_crc
.endif
    sta a:WANT_CRC
    sep #$20
    .a8
.ifdef FASTROM
    lda f:$800000 + meta_bank_first
    ora #$80
.else
    lda f:meta_bank_first
.endif
    sta z:CUR_BANK
.ifdef FASTROM
    lda f:$800000 + meta_bank_count
.else
    lda f:meta_bank_count
.endif
    sta z:BANKS_LEFT
    stz a:BANKS_DONE
@bank_loop:
    lda z:BANKS_LEFT
    beq @finished
    lda z:CUR_BANK
    pha
    plb
    rep #$10
    .i16
    ldy #$8000
    stz z:CRC_END
    stz z:CRC_END+1
.ifdef BOOT_BITWISE
    jsr model_crc_slice_bitwise
.else
    jsr model_crc_slice
.endif
    sep #$20
    .a8
    inc z:CUR_BANK
    inc a:BANKS_DONE
    dec z:BANKS_LEFT
    bra @bank_loop
@finished:
    phk
    plb
    rep #$20
    .a16
    lda z:CRC_L
    sta a:GOT_CRC
    cmp a:WANT_CRC
    beq @ok
    sep #$20
    .a8
    lda #1
    sta a:FAULT
    rts
@ok:
    sep #$20
    .a8
    stz a:FAULT
    rts
.endproc

; Render the period SNES blue field ($38C2) and cream "TOKENS4SNES" title ($433D).
.proc show_title
    sep #$20
    rep #$10
    .a8
    .i16
    lda #$80
    sta INIDISP
    stz OBJSEL
    stz OAMADDL
    stz OAMADDH
    stz BGMODE
    stz BG1SC
    stz BG2SC
    stz BG3SC
    stz BG4SC
    lda #$01
    sta BG12NBA
    stz BG34NBA
    lda #$04
    sta BG1HOFS
    stz BG1HOFS
    lda #$ff
    sta BG1VOFS
    sta BG1VOFS
    lda #$80
    sta VMAIN
    stz CGADD
    ; Color 0: period blue field $38C2. Color 1: cream ink $433D. Color 2: shadow $1840.
    lda #$c2
    sta CGDATA
    lda #$38
    sta CGDATA
    lda #$3d
    sta CGDATA
    lda #$43
    sta CGDATA
    lda #$40
    sta CGDATA
    lda #$18
    sta CGDATA
    stz CGDATA
    stz CGDATA

    stz VMADD
    stz VMADD+1
    ldx #$0000
@clear_map:
    stz VMDATAL
    stz VMDATAL+1
    inx
    cpx #$0400
    bne @clear_map

    lda #$ab
    sta VMADD
    lda #$01
    sta VMADD+1
    ldx #$0000
@write_name:
    lda a:name_tiles,x
    sta VMDATAL
    stz VMDATAL+1
    inx
    cpx #NAME_TILES
    bne @write_name

    lda #$00
    sta VMADD
    lda #$10
    sta VMADD+1
    ldx #$0000
@write_tiles:
    lda a:tiles,x
    sta VMDATAL
    inx
    lda a:tiles,x
    sta VMDATAL+1
    inx
    cpx #TILE_BYTES
    bne @write_tiles

    stz TS
    lda #$01
    sta TM
    lda #$0f
    sta INIDISP
    rts
.endproc

.include "model_crc.inc"

tiles:
    .repeat 16
        .byte $00
    .endrepeat
    .byte $7c,$00, $10,$6c, $10,$00, $10,$00, $10,$00, $10,$00, $10,$00, $00,$10
    .byte $38,$00, $44,$38, $44,$00, $44,$00, $44,$00, $44,$00, $38,$44, $00,$38
    .byte $44,$00, $48,$04, $50,$08, $60,$10, $50,$20, $48,$10, $44,$08, $00,$44
    .byte $7c,$00, $40,$3c, $40,$00, $78,$00, $40,$38, $40,$00, $7c,$00, $00,$7c
    .byte $44,$00, $64,$00, $54,$20, $4c,$10, $44,$08, $44,$00, $44,$00, $00,$44
    .byte $3c,$00, $40,$3c, $40,$00, $38,$40, $04,$38, $04,$00, $78,$04, $00,$78
    .byte $44,$00, $44,$00, $44,$00, $7c,$00, $04,$78, $04,$00, $04,$00, $00,$04
TILE_BYTES = * - tiles

name_tiles:
    .byte 1, 2, 3, 4, 5, 6, 7, 6, 5, 4, 6
NAME_TILES = * - name_tiles

meta_marker:
    .byte "BOOT-CRC-META", 0
meta_expected_crc:
    .word $ffff
meta_bank_first:
    .byte $01
meta_bank_count:
    .byte $0d

.segment "HEADER"
title:
    .byte "TOKENS4SNES BOOT CRC"
    .res 21 - (* - title), $20
.ifdef FASTROM
    .byte $30, $00, $09, $00, $01, $00, $00
.else
    .byte $20, $00, $09, $00, $01, $00, $00
.endif
    .word $0000
    .word $0000

.segment "VECTORS"
    .word $0000, $0000
    .word rti_stub, rti_stub, rti_stub
.ifdef BOOT_TITLE_FIRST
    .word boot_nmi
.else
    .word rti_stub
.endif
    .word $0000, rti_stub
    .word $0000, $0000
    .word rti_stub, $0000, rti_stub, rti_stub
    .word reset, rti_stub
