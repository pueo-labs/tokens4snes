; S-DSP hardware primitive truth diagnostic cartridge (#99, speech.md H2).
; 32 KiB SlowROM LoROM ($20). Uploads sdsp_prim.spcasm + two looped BRR waveforms
; to ARAM $0200 and lets the SPC700 execute all four hardware primitive phases.
.p816
.smart
.include "hw.inc"
.include "ppu_init.inc"

W_READY = $0200

.segment "CODE"

.proc rti_stub
    rti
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
    sep #$20
    .a8
    lda #$80
    sta INIDISP
    ppu_quiet
    stz NMITIMEN
    stz HDMAEN
    stz a:W_READY

    jsr install_station_audio
    beq @idle
    lda #1
    sta a:W_READY
    lda #$0f
    sta INIDISP
@idle:
    bra @idle
.endproc

.include "station_audio.inc"

.segment "HEADER"
    .byte "SDSP PRIMITIVE BENCH "
    .byte $20, $00, $05, $00, $01, $00, $00
    .word 0, 0

.segment "VECTORS"
    .word 0, 0, rti_stub, rti_stub, rti_stub, rti_stub, 0, rti_stub
    .word 0, 0, rti_stub, 0, rti_stub, rti_stub, reset, rti_stub
