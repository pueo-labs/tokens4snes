; T0. Quantize signed WRAM bytes, select four-lane ROM tables, then
; compute 256 signed row dots on the original activation scale.
.p816
.smart
.include "ternary_q2.inc"

DONE   = $0010
BANK   = $0014
CURSOR = $0018
STAMPS = $0040
AFTER  = $0080
BEFORE = $0090
PTRS   = $0100
STACK  = $01ff
VECTOR = $0300
OUTPUT = $0400

.assert GROUPS = 16 .or GROUPS = 48, error, "unsupported Q2 width"
.assert PTRS + 3*GROUPS <= STACK-16, error, "pointer array reaches stack"
.assert GROUPS*12*32 <= 32767, error, "scaled Q2 dot would overflow"

.segment "CODE"
origin:
.proc rti_stub
    rti
.endproc

.include "bench_ternary_stamp.inc"

; M8 and X8. Each lookup supplies disjoint bits, so no addition
; carries. Every pointer byte is written even on a cold reset.
.macro select_tables first
    .repeat 16, j
        ldx a:VECTOR+(first+j)*4
        lda a:digits,x
        clc
        .repeat 3, lane
            ldx a:VECTOR+(first+j)*4+lane+1
            adc a:digits+(lane+1)*256,x
        .endrepeat
        tax
        .repeat 3, byte_id
            lda a:addresses+byte_id*256,x
            sta 3*(first+j)+byte_id
        .endrepeat
    .endrepeat
.endmacro

; X is the row and Y the byte offset within a selected table.
; The maximum sum is 24*48. One CLC suffices for all groups.
.macro project stop_row, page
    .local row, finished
    .a16
    .i8
row:
    lda #0
    clc
    .repeat ::GROUPS, g
        ldy a:codes+256*g,x
        adc [3*g],y
    .endrepeat
    sec
    sbc #12*GROUPS
    .repeat 5
        asl a
    .endrepeat
    ldy a:CURSOR
    sta a:OUTPUT+page*256,y
    iny
    iny
    sty a:CURSOR
    inx
    cpx #stop_row
    beq finished
    jmp row
finished:
.endmacro

.proc reset
    sei
    clc
    xce
    cld
    rep #$30
    .a16
    .i16
    ldx #STACK
    txs
    lda #PTRS
    tcd
    stz a:DONE
    stz a:CURSOR
    lda #$ac35
    sta a:STACK-16
    sep #$20
    .a8
    lda #$80
    sta a:$2100
    stz a:$4200
    stz a:$420c
    stz a:$2133
    sta a:$4201
    lda a:$213f
.ifdef FASTPATH
    lda #1
    sta a:$420d
    .byte $5c
    .word body
    .byte $80
.endif
body:
    phk
    plb
    phk
    pla
    sta a:BANK
    ldx #0
copy:
    lda a:activation,x
    sta a:VECTOR,x
    inx
    cpx #GROUPS*4
    bne copy
    stamp 0
    stamp 1
    sep #$10
    .i8
    .repeat ::GROUPS/16, tile
        sep #$20
        .a8
        select_tables tile*16
        stamp 2+tile
    .endrepeat
    ldx #0
    project_tiles
    sep #$20
    .a8
    lda #1
    sta a:DONE
done:
    bra done
.endproc

.byte "TOKENS4SNES-Q2-TERNARY",0
activation:
    vector_data
    .res (-(* - origin)) & $ff, 0
digits:
    digit_data
addresses:
    address_data
codes:
    packed_data
.assert addresses - digits = 4*256, error, "wrong digit table size"
.assert codes - addresses = 3*256, error, "wrong address table size"
.assert * - codes = GROUPS*256, error, "wrong code size"

.segment "HEADER"
title:
    .byte "TERNARY Q2"
    .res 21 - (* - title), $20
.ifdef FASTPATH
    .byte $30
.else
    .byte $20
.endif
    .byte $00, $07, $00, $01, $00, $00
    .word $0000, $0000

.segment "VECTORS"
    .word $0000, $0000
    .word rti_stub, rti_stub, rti_stub, rti_stub
    .word $0000, rti_stub
    .word $0000, $0000
    .word rti_stub, $0000, rti_stub, rti_stub
    .word reset, rti_stub

.segment "LOW"
    low_tables
.segment "HIGH"
    high_tables
