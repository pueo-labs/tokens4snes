; One attention head. No model and no bank map.
;
; The length-8 dot is the textbook PPU form: sign-extend q onto $211B,
; write k to $211C, add the low 16 bits at $2134. Direct page is $2100
; only inside that loop. This does not choose the packed-ROM kernel.
;
; Two fixed rows come first: eight 127s, then a single 1. Then one head
; at positions 1, 50, and 255. Each head reseeds the LFSR at 0. The byte
; order is 8 q, mantissa, exponent, and per key 8 k, mantissa, exponent,
; 8 v, mantissa, exponent. Exponents are (byte and 7) plus 6.
;
; Results are little-endian words at WRAM $1200. Scores, weights, probs,
; and V live in the low 8 KiB mirror. Word-sized K and V are not this bench.

.p816
.smart
.ifndef SEQUENCE
.include "hw.inc"
.endif

EXP_OFF = 2048

.segment "CODE"

.proc rti_stub
    rti
.endproc

.proc store16
    sep #$10
    .a16
    .i8
    ldx a:$0018
    sta a:$1200, x
    inx
    inx
    txa
    sep #$20
    .a8
    sta a:$0018
    rts
.endproc

.proc read_byte
    sep #$20
    .a8
    lda ($70)
    sta a:$003f
    rep #$20
    .a16
    inc a:$0070
    sep #$20
    .a8
    lda a:$003f
    rts
.endproc

.proc read_word
    jsr read_byte
    sta a:$005a
    jsr read_byte
    sta a:$005b
    rep #$20
    .a16
    lda a:$005a
    rts
.endproc

.proc lfsr_step
    .a8
    .i8
    rep #$20
    .a16
    lda a:$0002
    bne @nonzero
    lda #$ace1
@nonzero:
    lsr a
    bcc @noxor
    eor #$b400
@noxor:
    sta a:$0002
    sep #$20
    .a8
    rts
.endproc

.proc lfsr_byte
    jsr lfsr_step
    lda a:$0002
    rts
.endproc

.proc exp_byte
    jsr lfsr_byte
    and #$07
    clc
    adc #$06
    rts
.endproc

.proc clear_acc
    rep #$20
    .a16
    .i8
    lda #$0000
    sep #$20
    .a8
    stz a:$0012
    stz a:$0013
    rep #$20
    .a16
    rts
.endproc

.proc fix24
    .a16
    .i8
    pha
    sep #$20
    .a8
    xba
    bmi @neg
    dec a:$0012
    bra @join
@neg:
    .a8
    inc a:$0012
@join:
    .a8
    inc a:$0013
    rep #$20
    .a16
    pla
    rts
.endproc

; q at $00A0, k at $00B0, length at $001C. D is 0 on exit.
.proc mac8
    jsr clear_acc
    sep #$10
    .i8
    rep #$20
    .a16
    lda #$2100
    tcd
    sep #$20
    .a8
    stz a:$0016
    stz a:$0017
    rep #$20
    .a16
    lda #$0000
@mac:
    .a16
    pha
    sep #$20
    .a8
    .i8
    lda a:$0016
    cmp a:$001c
    bcc @body
    rep #$20
    .a16
    pla
    jmp @done
@body:
    .a8
    .i8
    lda a:$0016
    tax
    lda a:$00a0, x
    tay
    sty z:$1b
    bmi @neg
    ldx #0
    bra @sign
@neg:
    .a8
    .i8
    ldx #$ff
@sign:
    .a8
    .i8
    stx z:$1b
    lda a:$0016
    tax
    lda a:$00b0, x
    tay
    sty z:$1c
    rep #$20
    .a16
    pla
    clc
    adc z:$34
    bvc @nofix
    jsr fix24
@nofix:
    .a16
    sep #$20
    .a8
    inc a:$0016
    rep #$20
    .a16
    jmp @mac
@done:
    .a16
    pha
    lda #$0000
    tcd
    pla
    rts
.endproc

.proc split_acc
    rep #$20
    .a16
    sta a:$0040
    sep #$20
    .a8
    lda a:$0012
    sta a:$0042
    lda a:$0041
    bmi @lowneg
    stz a:$0046
    stz a:$0047
    bra @lowjoin
@lowneg:
    .a8
    lda #$ff
    sta a:$0046
    sta a:$0047
@lowjoin:
    .a8
    lda a:$0040
    sta a:$0044
    lda a:$0041
    sta a:$0045
    clc
    lda a:$0046
    adc a:$0042
    sta a:$0046
    lda a:$0042
    bmi @hineg
    lda #0
    bra @hiadd
@hineg:
    .a8
    lda #$ff
@hiadd:
    .a8
    adc a:$0047
    sta a:$0047
    lda a:$0047
    bmi @absneg
    stz a:$003e
    lda a:$0044
    sta a:$0048
    lda a:$0045
    sta a:$0049
    lda a:$0046
    sta a:$004a
    lda a:$0047
    sta a:$004b
    bra @wide
@absneg:
    .a8
    lda #1
    sta a:$003e
    lda a:$0044
    eor #$ff
    clc
    adc #1
    sta a:$0048
    lda a:$0045
    eor #$ff
    adc #0
    sta a:$0049
    lda a:$0046
    eor #$ff
    adc #0
    sta a:$004a
    lda a:$0047
    eor #$ff
    adc #0
    sta a:$004b
@wide:
    .a8
    rts
.endproc

.proc mul_u16
    sep #$30
    .a8
    .i8
    rep #$20
    .a16
    lda #0
    sta a:$0024
    sta a:$0026
    lda a:$0020
    sta a:$0028
    lda #0
    sta a:$002a
    sep #$20
    .a8
    ldx #16
@bit:
    .a8
    .i8
    lda a:$0022
    and #1
    beq @noadd
    clc
    lda a:$0024
    adc a:$0028
    sta a:$0024
    lda a:$0025
    adc a:$0029
    sta a:$0025
    lda a:$0026
    adc a:$002a
    sta a:$0026
    lda a:$0027
    adc a:$002b
    sta a:$0027
@noadd:
    .a8
    .i8
    lda a:$0028
    asl a
    sta a:$0028
    lda a:$0029
    rol a
    sta a:$0029
    lda a:$002a
    rol a
    sta a:$002a
    lda a:$002b
    rol a
    sta a:$002b
    lda a:$0023
    lsr a
    sta a:$0023
    lda a:$0022
    ror a
    sta a:$0022
    dex
    bne @bit
    rts
.endproc

.proc apply_shift
    rep #$20
    .a16
    lda a:$0032
    bne @nz
    jmp @done
@nz:
    .a16
    bpl @right
    jmp @left
@right:
    .a16
    sep #$20
    .a8
    lda a:$0032
    sta a:$0016
@rsh:
    .a8
    lda a:$0027
    lsr a
    sta a:$0027
    lda a:$0026
    ror a
    sta a:$0026
    lda a:$0025
    ror a
    sta a:$0025
    lda a:$0024
    ror a
    sta a:$0024
    dec a:$0016
    bne @rsh
    ; The final ROR leaves the half bit in carry. STA, DEC and BNE
    ; preserve it, even when the rounding bit was above bit 15.
    bcc @done8
    rep #$20
    .a16
    lda a:$0024
    adc #0
    sta a:$0024
    lda a:$0026
    adc #0
    sta a:$0026
    sep #$20
    .a8
    rts
@left:
    .a16
    eor #$ffff
    inc a
    sep #$20
    .a8
    sta a:$0016
@lsh:
    .a8
    lda a:$0016
    beq @done8
    lda a:$0024
    asl a
    sta a:$0024
    lda a:$0025
    rol a
    sta a:$0025
    lda a:$0026
    rol a
    sta a:$0026
    lda a:$0027
    rol a
    sta a:$0027
    bcs @bad
    dec a:$0016
    jmp @lsh
@bad:
    .a8
    lda #1
    sta a:$0011
    rts
@done:
    .a16
    sep #$20
    .a8
@done8:
    .a8
    rts
.endproc

; Clamped i16 comes back in A, 16-bit. $003E is the sign. $0024 is the magnitude.
.proc clamp_a
    sep #$20
    .a8
    lda a:$0026
    ora a:$0027
    bne @sat
    rep #$20
    .a16
    lda a:$0024
    cmp #$8000
    bcc @fits
    beq @edge
    jmp @sat16
@edge:
    .a16
    sep #$20
    .a8
    lda a:$003e
    bne @neg32
    jmp @sat16
@neg32:
    .a8
    rep #$20
    .a16
    lda #$8000
    rts
@fits:
    .a16
    sep #$20
    .a8
    lda a:$003e
    beq @pos
    rep #$20
    .a16
    lda a:$0024
    eor #$ffff
    inc a
    rts
@pos:
    .a8
    rep #$20
    .a16
    lda a:$0024
    rts
@sat:
    .a8
    jmp @sat8
@sat16:
    .a16
    sep #$20
    .a8
@sat8:
    .a8
    rep #$20
    .a16
    inc a:$003c
    sep #$20
    .a8
    lda a:$003e
    bne @satneg
    rep #$20
    .a16
    lda #32767
    rts
@satneg:
    .a8
    rep #$20
    .a16
    lda #$8000
    rts
.endproc

; Magnitude at $0048, scales at $00A8/$00A9 and $00B8/$00B9.
; Returns the Q6 score in A.
.proc score_value
    sep #$20
    .a8
    .i8
    lda a:$00a8
    bne @mqok
    jmp @zero
@mqok:
    .a8
    lda a:$00b8
    bne @mkok
    jmp @zero
@mkok:
    .a8
    sta a:$0022
    stz a:$0023
    lda a:$00a8
    sta a:$0020
    stz a:$0021
    jsr mul_u16
    clc
    lda a:$0024
    adc #128
    sta a:$0024
    lda a:$0025
    adc #0
    sta a:$0025
    lda a:$0025
    sta a:$0020
    stz a:$0021
    lda #181
    sta a:$0022
    stz a:$0023
    jsr mul_u16
    clc
    lda a:$0024
    adc #128
    sta a:$0024
    lda a:$0025
    adc #0
    sta a:$0025
    lda a:$0025
    sta a:$00be
    stz a:$0024
    stz a:$0025
    stz a:$0026
    stz a:$0027
    ldx #8
@madd:
    .a8
    .i8
    lda a:$00be
    and #1
    beq @noadd
    clc
    lda a:$0024
    adc a:$0048
    sta a:$0024
    lda a:$0025
    adc a:$0049
    sta a:$0025
    lda a:$0026
    adc a:$004a
    sta a:$0026
    lda a:$0027
    adc a:$004b
    sta a:$0027
@noadd:
    .a8
    lda a:$0048
    asl a
    sta a:$0048
    lda a:$0049
    rol a
    sta a:$0049
    lda a:$004a
    rol a
    sta a:$004a
    lda a:$004b
    rol a
    sta a:$004b
    lda a:$00be
    lsr a
    sta a:$00be
    dex
    bne @madd
@shifted:
    .a8
    lda a:$00a9
    sta a:$0032
    stz a:$0033
    lda a:$00b9
    sta a:$0034
    stz a:$0035
    rep #$20
    .a16
    clc
    lda a:$0032
    adc a:$0034
    sec
    sbc #13
    sta a:$0032
    jsr apply_shift
    jsr clamp_a
    rts
@zero:
    .a8
    rep #$20
    .a16
    lda #0
    rts
.endproc

.proc i16_gt_max
    .a16
    .i8
    pha
    sec
    sbc a:$0050
    beq @no
    bvs @flip
    bra @sign
@flip:
    eor #$8000
@sign:
    bmi @no
    pla
    sec
    rts
@no:
    pla
    clc
    rts
.endproc

.proc div32
    sep #$30
    .a8
    .i8
    rep #$20
    .a16
    lda #0
    sta a:$0038
    sta a:$003a
    sep #$20
    .a8
    ldx #32
@bit:
    lda a:$0030
    asl a
    sta a:$0030
    lda a:$0031
    rol a
    sta a:$0031
    lda a:$0032
    rol a
    sta a:$0032
    lda a:$0033
    rol a
    sta a:$0033
    lda a:$0038
    rol a
    sta a:$0038
    lda a:$0039
    rol a
    sta a:$0039
    lda a:$003a
    rol a
    sta a:$003a
    lda a:$003b
    rol a
    sta a:$003b
    lda a:$003b
    cmp a:$0037
    bcc @nosub
    bne @dosub
    lda a:$003a
    cmp a:$0036
    bcc @nosub
    bne @dosub
    lda a:$0039
    cmp a:$0035
    bcc @nosub
    bne @dosub
    lda a:$0038
    cmp a:$0034
    bcc @nosub
@dosub:
    sec
    lda a:$0038
    sbc a:$0034
    sta a:$0038
    lda a:$0039
    sbc a:$0035
    sta a:$0039
    lda a:$003a
    sbc a:$0036
    sta a:$003a
    lda a:$003b
    sbc a:$0037
    sta a:$003b
    lda a:$0030
    ora #1
    sta a:$0030
@nosub:
    dex
    beq @divdone
    jmp @bit
@divdone:
    rts
.endproc

.proc emit_dot_score
    jsr mac8
    jsr split_acc
    rep #$20
    .a16
    lda a:$0044
    jsr store16
    lda a:$0046
    jsr store16
    jsr score_value
    jsr store16
    rts
.endproc

.proc fixed_rows
    sep #$30
    .a8
    .i8
    lda #127
    ldx #0
@fill:
    cpx #8
    beq @scales
    sta a:$00a0, x
    sta a:$00b0, x
    inx
    bra @fill
@scales:
    .a8
    lda #128
    sta a:$00a8
    sta a:$00b8
    lda #8
    sta a:$00a9
    sta a:$00b9
    jsr emit_dot_score
    lda #0
    ldx #0
@zero:
    cpx #8
    beq @one
    sta a:$00a0, x
    sta a:$00b0, x
    inx
    bra @zero
@one:
    .a8
    lda #1
    sta a:$00a0
    sta a:$00b0
    jsr emit_dot_score
    rts
.endproc

.proc softmax_buf
    rep #$20
    .a16
    lda a:$0200
    sta a:$0050
    sep #$10
    .i8
    rep #$10
    .i16
    ldx #2
@scan:
    .i16
    rep #$20
    .a16
    txa
    lsr a
    cmp a:$0056
    bcs @scandone
    lda a:$0200, x
    jsr i16_gt_max
    bcc @keep
    sta a:$0050
@keep:
    .a16
    inx
    inx
    jmp @scan
@scandone:
    .a16
    lda #0
    sta a:$0060
    sta a:$0062
    ldx #0
@weight:
    .a16
    .i16
    txa
    lsr a
    cmp a:$0056
    bcs @weightdone
    lda a:$0050
    sec
    sbc a:$0200, x
    sta a:$0052
    cmp #768
    bcs @zerow
    asl a
    tay
.ifdef SEQUENCE
    phb
    sep #$20
    .a8
    lda #NL_BANK
    pha
    plb
    rep #$20
    .a16
    lda a:NL_ADDR + EXP_OFF,y
    plb
.else
    lda luts + EXP_OFF, y
.endif
    sta a:$0054
    bra @accw
@zerow:
    .a16
    lda #0
    sta a:$0054
@accw:
    .a16
    clc
    lda a:$0060
    adc a:$0054
    sta a:$0060
    lda a:$0062
    adc #0
    sta a:$0062
    lda a:$0054
    sta a:$0400, x
    inx
    inx
    jmp @weight
@weightdone:
    .a16
    lda a:$0060
    ora a:$0062
    bne @divide
    ldx #0
@zz:
    .a16
    txa
    cmp a:$0056
    bcc @zzbody
    jmp @softdone
@zzbody:
    .a16
    sep #$20
    .a8
    lda #0
    cpx #0
    bne @zstore
    lda #255
@zstore:
    .a8
    sta a:$0600, x
    rep #$20
    .a16
    inx
    jmp @zz
@divide:
    .a16
    sep #$20
    .a8
    lda a:$0063
    lsr a
    sta a:$0083
    lda a:$0062
    ror a
    sta a:$0082
    lda a:$0061
    ror a
    sta a:$0081
    lda a:$0060
    ror a
    sta a:$0080
    stz a:$001e
    stz a:$001f
@divw:
.ifdef KEYBOARD_MODEL
    check_edit
.endif
    .a8
    rep #$20
    .a16
    lda a:$001e
    cmp a:$0056
    bcc @divbody
    jmp @softdone
@divbody:
    .a16
    ; mul_u16 leaves X 8-bit. Key 128's weight word does not fit in that byte.
    rep #$10
    .i16
    asl a
    tax
    ; Compute 255*w as (w << 8) - w in two 16-bit halves.
    lda a:$0400,x
    sta a:$0020
    xba
    and #$00ff
    sta a:$0032
    lda a:$0020
    xba
    and #$ff00
    sec
    sbc a:$0020
    sta a:$0030
    lda a:$0032
    sbc #0
    sta a:$0032
    clc
    lda a:$0030
    adc a:$0080
    sta a:$0030
    lda a:$0032
    adc a:$0082
    sta a:$0032
.ifndef STUDY_ALWAYS_DIVIDE
    ; A rounded numerator below Z has quotient zero. Keep its original
    ; LUT weight in Z and its V exponent in the later alignment pass.
    cmp a:$0062
    bcc @zero_prob
    bne @nonzero_prob
    lda a:$0030
    cmp a:$0060
    bcs @nonzero_prob
@zero_prob:
    sep #$30
    .a8
    .i8
    lda #0
    bra @pbyte
@nonzero_prob:
.endif
    sep #$30
    .a8
    .i8
    lda a:$0060
    sta a:$0034
    lda a:$0061
    sta a:$0035
    lda a:$0062
    sta a:$0036
    lda a:$0063
    sta a:$0037
    jsr div32
    lda a:$0031
    ora a:$0032
    ora a:$0033
    bne @psat
    lda a:$0030
    cmp #255
    bcc @pbyte
    beq @pbyte
@psat:
    .a8
    lda #255
@pbyte:
    .a8
    rep #$20
    .a16
    ldx a:$001e
    sep #$20
    .a8
    sta a:$0600, x
    rep #$20
    .a16
    inc a:$001e
    jmp @divw
@softdone:
    .a16
    sep #$30
    .a8
    .i8
    rts
.endproc

.proc add_mag
    sep #$20
    .a8
    .i8
    lda a:$0016
    asl a
    asl a
    tax
    lda a:$00c1
    bmi @sub
    clc
    lda a:$1400, x
    adc a:$0024
    sta a:$1400, x
    lda a:$1401, x
    adc a:$0025
    sta a:$1401, x
    lda a:$1402, x
    adc a:$0026
    sta a:$1402, x
    lda a:$1403, x
    adc a:$0027
    sta a:$1403, x
    rts
@sub:
    .a8
    sec
    lda a:$1400, x
    sbc a:$0024
    sta a:$1400, x
    lda a:$1401, x
    sbc a:$0025
    sta a:$1401, x
    lda a:$1402, x
    sbc a:$0026
    sta a:$1402, x
    lda a:$1403, x
    sbc a:$0027
    sta a:$1403, x
    rts
.endproc

.proc av_mix
    sep #$20
    .a8
    lda #255
    sta a:$00c0
    rep #$10
    .i16
    ldx #0
@min:
    .i16
    rep #$20
    .a16
    txa
    cmp a:$0056
    bcs @mindone
    sep #$20
    .a8
    lda a:$0f00, x
    beq @minnext
    lda a:$1000, x
    cmp a:$00c0
    bcs @minnext
    sta a:$00c0
@minnext:
    .a8
    inx
    jmp @min
@mindone:
    .a16
    sep #$20
    .a8
    lda a:$00c0
    cmp #255
    bne @mix
    rep #$20
    .a16
    lda #0
    ldy #8
@zout:
    .a16
    jsr store16
    dey
    bne @zout
    rts
@mix:
    .a8
    rep #$30
    .a16
    .i16
    ldx #0
    lda #0
@clr:
    .a16
    cpx #32
    beq @clrdone
    sta a:$1400, x
    inx
    inx
    jmp @clr
@clrdone:
    .a16
    lda #0
    sta a:$001a
@key:
.ifdef KEYBOARD_MODEL
    check_edit
    rep #$20
.endif
    .a16
    lda a:$001a
    cmp a:$0056
    bcc @keybody
    jmp @keysdone
@keybody:
    .a16
    sep #$20
    .a8
    rep #$10
    .i16
    ldx a:$001a
    lda a:$0600, x
    bne @hasp
    jmp @keynext
@hasp:
    .a8
    sta a:$0020
    stz a:$0021
    lda a:$0f00, x
    bne @hasm
    jmp @keynext
@hasm:
    .a8
    sta a:$0022
    stz a:$0023
    lda a:$1000, x
    sec
    sbc a:$00c0
    ; 255*255 is below the first rounding threshold for gap 9.
.ifdef STUDY_GAP_SIXTEEN
    cmp #16
.else
    cmp #9
.endif
    bcc @live
    jmp @keynext
@live:
    .a8
    sta a:$00bf
    jsr mul_u16
    lda #1
    sta a:$0028
    stz a:$0029
    stz a:$002a
    stz a:$002b
    lda a:$00bf
    clc
    adc #7
    tax
@shl:
    .a8
    .i8
    cpx #0
    beq @shldone
    lda a:$0028
    asl a
    sta a:$0028
    lda a:$0029
    rol a
    sta a:$0029
    lda a:$002a
    rol a
    sta a:$002a
    lda a:$002b
    rol a
    sta a:$002b
    dex
    jmp @shl
@shldone:
    .a8
    clc
    lda a:$0024
    adc a:$0028
    sta a:$0024
    lda a:$0025
    adc a:$0029
    sta a:$0025
    lda a:$0026
    adc a:$002a
    sta a:$0026
    lda a:$0027
    adc a:$002b
    sta a:$0027
    lda a:$00bf
    clc
    adc #8
    tax
@shr:
    .a8
    cpx #0
    beq @pwready
    lda a:$0027
    lsr a
    sta a:$0027
    lda a:$0026
    ror a
    sta a:$0026
    lda a:$0025
    ror a
    sta a:$0025
    lda a:$0024
    ror a
    sta a:$0024
    dex
    jmp @shr
@pwready:
    .a8
    lda a:$0024
    sta a:$00bc
    lda a:$0025
    sta a:$00bd
    ora a:$00bc
    beq @keynext
    stz a:$0016
    stz a:$0017
@dim:
    .a8
    lda a:$0016
    cmp #8
    beq @keynext
    rep #$20
    .a16
    lda a:$001a
    asl a
    asl a
    asl a
    clc
    adc a:$0016
    rep #$10
    .i16
    tax
    sep #$20
    .a8
    lda a:$0700, x
    sta a:$00c1
    bpl @absv
    eor #$ff
    inc a
@absv:
    .a8
    sta a:$0022
    stz a:$0023
    lda a:$00bc
    sta a:$0020
    lda a:$00bd
    sta a:$0021
    jsr mul_u16
    jsr add_mag
    inc a:$0016
    jmp @dim
@keynext:
    .a8
    rep #$20
    .a16
    inc a:$001a
    jmp @key
@keysdone:
    .a16
    sep #$20
    .a8
    lda a:$00c0
    sta a:$0032
    stz a:$0033
    rep #$20
    .a16
    lda a:$0032
    sec
    sbc #11
    sta a:$0032
    sep #$30
    .a8
    .i8
    ; apply_shift reuses $0016, so the lane index lives at $00C2.
    stz a:$00c2
@lane:
    .a8
    lda a:$00c2
    cmp #8
    beq @lanedone
    asl a
    asl a
    tax
    lda a:$1400, x
    sta a:$0024
    lda a:$1401, x
    sta a:$0025
    lda a:$1402, x
    sta a:$0026
    lda a:$1403, x
    sta a:$0027
    bmi @neglane
    stz a:$003e
    bra @doshift
@neglane:
    .a8
    lda #1
    sta a:$003e
    lda a:$0024
    eor #$ff
    clc
    adc #1
    sta a:$0024
    lda a:$0025
    eor #$ff
    adc #0
    sta a:$0025
    lda a:$0026
    eor #$ff
    adc #0
    sta a:$0026
    lda a:$0027
    eor #$ff
    adc #0
    sta a:$0027
@doshift:
    .a8
    jsr apply_shift
    jsr clamp_a
    jsr store16
    inc a:$00c2
    jmp @lane
@lanedone:
    .a8
    rts
.endproc

.ifdef CACHE_REPLAY
.include "attention_replay.inc"
.endif

.proc one_head
.ifdef CACHE_REPLAY
    jsr load_replay_query
.else
    rep #$20
    .a16
    lda #0
    sta a:$0002
    sep #$30
    .a8
    .i8
    ldx #0
@q:
    cpx #8
    beq @mq
    jsr lfsr_byte
    sta a:$00a0, x
    inx
    jmp @q
@mq:
    .a8
    jsr lfsr_byte
    sta a:$00a8
    jsr exp_byte
    sta a:$00a9
.endif
    rep #$20
    .a16
    lda #0
    sta a:$001a
@key:
.ifdef KEYBOARD_MODEL
    check_edit
    rep #$20
.endif
    .a16
    lda a:$001a
    cmp a:$0056
    bcc @keybody
    jmp @keysdone
@keybody:
.ifdef CACHE_REPLAY
    jsr load_replay_slot
.else
    .a16
    sep #$30
    .a8
    .i8
    ldx #0
@kb:
    cpx #8
    beq @mk
    jsr lfsr_byte
    sta a:$00b0, x
    inx
    jmp @kb
@mk:
    .a8
    jsr lfsr_byte
    sta a:$00b8
    jsr exp_byte
    sta a:$00b9
    rep #$20
    .a16
    sep #$10
    .i8
    lda a:$001a
    asl a
    asl a
    asl a
    rep #$10
    .i16
    tax
    sep #$20
    .a8
    ldy #0
@vb:
    .a8
    .i16
    cpy #8
    beq @mv
    jsr lfsr_byte
    sta a:$0700, x
    inx
    iny
    jmp @vb
@mv:
    .a8
    rep #$20
    .a16
    lda a:$001a
    rep #$10
    .i16
    tax
    sep #$20
    .a8
    jsr lfsr_byte
    sta a:$0f00, x
    jsr exp_byte
    sta a:$1000, x
.endif
    jsr mac8
    ; The dot is in A. Test the fault byte only after saving A.
    pha
    sep #$20
    .a8
    lda a:$0011
    beq @keep
    rep #$20
    .a16
    pla
    rts
@keep:
    .a8
    rep #$20
    .a16
    pla
    jsr split_acc
    jsr score_value
    pha
    rep #$30
    .a16
    .i16
    lda a:$001a
    asl a
    tax
    pla
    sta a:$0200, x
    inc a:$001a
    jmp @key
@keysdone:
    .a16
    jsr softmax_buf
    jsr av_mix
    rts
.endproc

.ifndef SEQUENCE
.proc run_heads
    rep #$20
    .a16
    lda #dir
    sta a:$0070
    sep #$20
    .a8
    jsr read_byte
    sta a:$0014
@case:
    .a8
    lda a:$0014
    beq @done
    jsr read_word
    inc a
    sta a:$0056
    jsr one_head
    sep #$30
    .a8
    .i8
    lda a:$0011
    bne @done
    dec a:$0014
    jmp @case
@done:
    .a8
    rts
.endproc

; A position with probability zero still sets the alignment exponent.
; Then exercise a legal 256-key row whose positive accumulator exceeds i16.
.proc mix_controls
    rep #$30
    .a16
    .i16
    lda #2
    sta a:$0056
    stz a:$0200
    lda #768
    sta a:$0202
    lda #$8280
    sta a:$0f00
    lda #$0b0a
    sta a:$1000
    ldx #0
    sep #$20
    .a8
@small:
    lda #0
    sta a:$0700,x
    lda #1
    sta a:$0708,x
    inx
    cpx #8
    bne @small
    jsr softmax_buf
    jsr av_mix
    rep #$30
    .a16
    .i16
    lda #256
    sta a:$0056
    ldx #0
    lda #$fe9e
@scores:
    sta a:$0200,x
    inx
    inx
    cpx #512
    bne @scores
    stz a:$0200
    ldx #0
    sep #$20
    .a8
@scales:
    lda #255
    sta a:$0f00,x
    lda #12
    sta a:$1000,x
    inx
    cpx #256
    bne @scales
    ldx #0
    lda #127
@values:
    sta a:$0700,x
    inx
    cpx #2048
    bne @values
    jsr softmax_buf
    jsr av_mix
    sep #$30
    .a8
    .i8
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
    ldx #$01ff
    txs
    ldx #$00ff
    lda #0
    tcd
    sep #$30
    .a8
    .i8
    phk
    plb
    stz a:$0010
    stz a:$0011
    stz a:$0018
    stz a:$003c
    stz a:$003d
    lda #8
    sta a:$001c
.ifdef CACHE_REPLAY
    jsr stage_cache
    jsr one_head
    sep #$30
    .a8
    .i8
    bra @finished
.endif
    lda mix_mode
    beq @heads
    jsr mix_controls
    bra @finished
@heads:
    jsr fixed_rows
    lda a:$0011
    bne @stop
    jsr run_heads
    lda a:$0011
    bne @stop
@finished:
    lda #1
    sta a:$0010
@stop:
    .a8
    bra @stop
.endproc

marker:
    .byte "TOKENS4SNES-ATTN", 0
mix_mode: .byte 0

dir:
    .byte 3
    .word 1
    .word 50
    .word 255

.include "attn_luts.inc"
.ifdef CACHE_REPLAY
    .byte "5A22-CACHE-HEAD", 0
cache_count: .word 0
cache_head: .byte 0
cache_query: .res 66
cache_records: .res 256 * 68
.endif

.assert * < $ffc0, error, "attn bench overflowed the header"

.segment "HEADER"
title:
    .byte "ATTN"
    .res 21 - (* - title), $20
    .byte $20, $00, $05, $00, $01, $00, $00
    .word $0000
    .word $0000

.segment "VECTORS"
    .word $0000, $0000
    .word rti_stub, rti_stub, rti_stub, rti_stub
    .word $0000, rti_stub
    .word $0000, $0000
    .word rti_stub, $0000, rti_stub, rti_stub
    .word reset, rti_stub

.endif
