; Native T3/T4 construction and tiled projection. The only fixture data
; in ROM are a signed input vector and transposed, packed weight codes.
.p816
.smart
.include "ternary_build.inc"

DONE    = $0010
FAULT   = $0011
BANK    = $0014
CURSOR  = $0018
BIAS    = $001a
PART    = $001c
LANES   = $0020
LIMIT   = $0028
; Repeated builds have more stamps. Their buffer occupies $0200..$02bf.
STAMPS  = $0040 + REBUILD*$01c0
BEFORE  = $0090 + REBUILD*$0210
AFTER   = $0080 + REBUILD*$0200
; Saturate the mirror only in the width-192 T4 stress case. Interrupts
; remain off. The projection pays for long stores outside the mirror.
TIGHT   = (TABLE_BYTES > $1800)
VECTOR  = $0300 - TIGHT*$0260
STACK   = $01ff - TIGHT*$0060
TABLES  = $0800 - TIGHT*$0660

.assert REBUILD = 0 .or REBUILD = 1, error, "invalid rebuild flag"
.assert REBUILD + TIGHT <= 1, error, "stamps would overlap tight tables"
.assert PADDED*128 <= 32767, error, "unsafe projection width"
.assert TABLES + TABLE_BYTES <= $2000, error, "tables exceed WRAM mirror"
.assert VECTOR + PADDED + 3 <= STACK - 16 .or VECTOR > STACK, error, "no stack space"

.segment "CODE"
origin:
.proc rti_stub
    rti
.endproc

; Return A to 16 bits without touching either index. Each consecutive
; pair includes one latch's overhead. STAT78 resets the byte selectors.
.macro stamp index
    sep #$20
    .a8
    lda a:$213f
    sta a:BEFORE+index
    lda a:$2137
    lda a:$213c
    sta a:STAMPS+4*index
    lda a:$213c
    sta a:STAMPS+4*index+1
    lda a:$213d
    sta a:STAMPS+4*index+2
    lda a:$213d
    sta a:STAMPS+4*index+3
    lda a:$213f
    sta a:AFTER+index
    rep #$20
    .a16
.endmacro

; One signed activation byte becomes a word before taking its magnitude.
; The last 16-bit load reads one zero guard byte after the padded vector.
.macro read_lane lane
    .local positive, accumulate
    lda a:VECTOR+lane,y
    and #$00ff
    cmp #128
    bcc positive
    ora #$ff00
    sta z:LANES+lane*2
    eor #$ffff
    inc a
    bra accumulate
positive:
    sta z:LANES+lane*2
accumulate:
    clc
    adc z:PART
    sta z:PART
.endmacro

; X is the byte offset into the table area and Y is the input lane.
; One invocation builds a bounded number of whole groups between stamps.
.macro build lanes_per_group, stride, walk
    .local next, bounded, ready
    .a16
    .i16
next:
    stz z:PART
    .repeat lanes_per_group, lane
        read_lane lane
    .endrepeat
    lda z:PART
    clc
    adc z:BIAS
    cmp #$8000
    bcc bounded
    sec
    rts
bounded:
    sta z:BIAS
    ; Rank zero has all trits -1. Each Gray edge changes a single
    ; coefficient by one. Reset carry on each signed addition/subtraction.
    lda z:PART
    .repeat lanes_per_group, lane
        sec
        sbc z:LANES+lane*2
    .endrepeat
    sta a:TABLES,x
    walk
    txa
    clc
    adc #stride
    tax
    .repeat lanes_per_group
        iny
    .endrepeat
    cpy a:LIMIT
    beq ready
    jmp next
ready:
    clc
    rts
.endmacro

builders

.macro build_tile routine, stop_lane, stamp_id
    .local accepted
    lda #stop_lane
    sta z:LIMIT
    jsr routine
    bcc accepted
    jmp failed
accepted:
    stamp stamp_id
.endmacro

.macro start_projection first_row, stamp_base
    rep #$10
    .i16
    stz z:BIAS
    ldx #0
    ldy #0
    build_tiles stamp_base
    sep #$10
    .i8
    ldy #first_row
.endmacro

; Consecutive tiles share one set of tables and a continuous 8-bit Y.
; CURSOR is the low byte of the output offset, wrapping after 128 rows.
.macro project stop_row, page
    .local row, finished
    .a16
    .i8
row:
    lda #0
    clc
    lookup_row
    sec
    sbc z:BIAS
    ldx a:CURSOR
    .if ::TABLE_BYTES > $1800
        sta f:$7e2000+page*$100,x
    .else
        sta a:$0400+page*$100,x
    .endif
    inx
    inx
    stx z:CURSOR
    iny
    cpy #stop_row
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
    lda #0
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
    cpx #PADDED
    bne copy
    stz a:VECTOR+PADDED
    rep #$20
    .a16
    stamp 0
    stamp 1
    project_tiles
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

.byte "TOKENS4SNES-NATIVE-TERNARY",0
activation:
    vector_data
    .res (-(* - origin)) & $ff, 0
codes:
    packed_data
.assert * - codes = GROUPS*256, error, "wrong projection payload"

.segment "HEADER"
title:
    .byte "TERNARY BUILD"
    .res 21 - (* - title), $20
.ifdef FASTPATH
    .byte $30
.else
    .byte $20
.endif
    .byte $00, $05, $00, $01, $00, $00
    .word $0000, $0000

.segment "VECTORS"
    .word $0000, $0000
    .word rti_stub, rti_stub, rti_stub, rti_stub
    .word $0000, rti_stub
    .word $0000, $0000
    .word rti_stub, $0000, rti_stub, rti_stub
    .word reset, rti_stub
