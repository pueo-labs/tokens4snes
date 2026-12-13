; T3 and T4 row parity using host-prebuilt, biased unsigned tables.
; CODE and tables are fixtures. The native path stages tables and runs
; the packed lookup row with a 16-bit accumulator and 8-bit X and Y.
.p816
.smart
.include "ternary_fixture.inc"

DONE = $0010
FAULT = $0011
CURSOR = $0018
RESULTS = $0400
TABLES = $0800

.segment "CODE"

.proc rti_stub
    rti
.endproc

; C set means a vector exceeds the unsigned accumulation bound.
.proc check_bias
    .a16
    cmp #$8000
    rts
.endproc

.macro run_case groups, entries, bias, codes, stage_data
    .local accepted, copy, row, finished
    .assert TABLES + groups*entries*2 <= $2000, error, "ternary tables exceed the WRAM mirror"
    .a16
    .i16
    lda #bias
    jsr check_bias
    bcc accepted
    jmp failed
accepted:
    sep #$20
    .a8
    ldx #0
copy:
    lda a:stage_data,x
    sta a:TABLES,x
    inx
    cpx #groups*entries*2
    bne copy

    rep #$20
    .a16
    sep #$10
    .i8
    ldy #0
row:
    lda #0
    clc
    .repeat groups, group
        ldx a:codes+group*ROWS,y
        adc a:TABLES+group*entries*2,x
    .endrepeat
    sec
    sbc #bias
    ldx a:CURSOR
    sta a:RESULTS,x
    inx
    inx
    stx a:CURSOR
    iny
    cpy #ROWS
    beq finished
    jmp row
finished:
    rep #$10
    .i16
.endmacro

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
    phk
    plb
    stz a:DONE
    stz a:CURSOR
    sep #$20
    .a8
    lda #$80
    sta a:$2100
    stz a:$4200
    rep #$20
    .a16

    lda #$7fff
    jsr check_bias
    bcc :+
    jmp failed
:
    lda #$8000
    jsr check_bias
    bcs :+
    jmp failed
:

    run_fixtures
    sep #$20
    .a8
    bra finish
failed:
    sep #$20
    .a8
    lda #1
    sta a:FAULT
finish:
    lda #1
    sta a:DONE
done:
    bra done
.endproc

.byte "TOKENS4SNES-TERNARY",0
fixture_data
.assert ROWS*CASE_COUNT*2 < 256, error, "ternary bench cursor overflow"

.segment "HEADER"
title:
    .byte "TERNARY ROWS"
    .res 21 - (* - title), $20
    .byte $20, $00, $05, $00, $01, $00, $00
    .word $0000, $0000

.segment "VECTORS"
    .word $0000, $0000
    .word rti_stub, rti_stub, rti_stub, rti_stub
    .word $0000, rti_stub
    .word $0000, $0000
    .word rti_stub, $0000, rti_stub, rti_stub
    .word reset, rti_stub
