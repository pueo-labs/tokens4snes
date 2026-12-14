; Sparse four-class intent scoring from raw ASCII or host-supplied feature IDs.
; WRAM records scores, chosen IDs and (for raw requests) the feature bitmap.
.p816
.smart
.include "intent_fixture.inc"

DONE    = $0010
FAULT   = $0011
CURSOR  = $0012
LEFT    = $0014
OUT     = $0016
CASES   = $0018
TEMP    = $001a
TIED    = $001c
SUMS    = $0020
RESULTS = $0400
STRIDE  = 2049

.assert REQUESTS >= 1 .and REQUESTS <= 128, error, "invalid intent fixture count"

.segment "CODE"
.ifdef INTENT_TEXT
.include "intent_features.inc"
.endif

.proc rti_stub
    rti
.endproc

; Read one signed coefficient and add its sign-extended value to a word pair.
; X holds the feature ID. Y is scratch. TYA leaves the low-word carry intact.
.macro add_weight class_id
    ldy #0
    lda a:weights+class_id*STRIDE,x
    and #$00ff
    eor #$0080
    sec
    sbc #$0080
    bpl :+
    dey
:
    clc
    adc z:SUMS+class_id*4
    sta z:SUMS+class_id*4
    tya
    adc z:SUMS+class_id*4+2
    sta z:SUMS+class_id*4+2
.endmacro

.proc score_feature
    .a16
    .i16
    .repeat 4, cls
        add_weight cls
    .endrepeat
    rts
.endproc

.proc fixture_word
    .a16
    .i16
    ldy z:CURSOR
    lda a:requests,y
    iny
    iny
    sty z:CURSOR
    rts
.endproc

.proc choose
    .a16
    .i16
    ldx #4
    ldy #0
    stz z:TIED
next:
    lda a:SUMS+2,x
    eor #$8000
    sta z:TEMP
    lda a:SUMS+2,y
    eor #$8000
    cmp z:TEMP
    bcc take
    bne skip
    lda a:SUMS,y
    cmp a:SUMS,x
    bcc take
    bne skip
    inc z:TIED
    bra skip
take:
    txy
    stz z:TIED
skip:
    inx
    inx
    inx
    inx
    cpx #16
    bne next
    lda z:TIED
    bne abstain
    tya
    lsr a
    lsr a
    rts
abstain:
    lda #0
    rts
.endproc

.proc reset
    sei
    clc
    xce
    cld
    rep #$30
    .a16
    .i16
    lda #0
    tcd
    ldx #$01ff
    txs
    phk
    plb
    stz z:DONE
    stz z:CURSOR
    stz z:OUT
    stz z:CASES
.ifdef INTENT_TEXT
    stz z:BIT_OUT
.endif
    sep #$20
    .a8
    lda #$80
    sta a:$2100
    stz a:$4200
    stz a:$420c
    rep #$20
    .a16
request:
    jsr fixture_word
    cmp #0
    beq bad_length
.ifdef INTENT_TEXT
    cmp #257
.else
    cmp #769
.endif
    bcc valid_length
bad_length:
    jmp fail
valid_length:
    sta z:LEFT
    .repeat 8, w
        stz z:SUMS+w*2
    .endrepeat
.ifdef INTENT_TEXT
    jsr text_features
    bcc result
    jmp fail
.else
feature:
    jsr fixture_word
    cmp #STRIDE
    bcc valid_feature
    jmp fail
valid_feature:
    tax
    jsr score_feature
    dec z:LEFT
    beq result
    jmp feature
.endif
result:
    ldx z:OUT
    .repeat 8, w
        lda z:SUMS+w*2
        sta a:RESULTS+w*2,x
    .endrepeat
    jsr choose
    ldx z:OUT
    sta a:RESULTS+16,x
    txa
    clc
    adc #18
    sta z:OUT
    inc z:CASES
    lda z:CASES
    cmp #REQUESTS
    beq finish
    jmp request
fail:
    sep #$20
    .a8
    lda #1
    sta z:FAULT
finish:
    sep #$20
    .a8
    lda #1
    sta z:DONE
done:
    bra done
.endproc

.byte "TOKENS4SNES-INTENT-SCORE",0
weights:
    intent_weights
.assert *-weights = 4*STRIDE, error, "invalid intent weights length"
requests:
    intent_requests

.segment "HEADER"
title:
    .byte "INTENT SCORE"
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
