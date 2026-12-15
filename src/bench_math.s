; Scalar math bench. No model and no ROM bank map.
;
; Direct page stays at $0000. Results are little-endian words at WRAM $0400.
; The directory after the marker is the only copy of the inputs. The host
; reads that same byte stream.
;
; Division, the 16-by-16 product, and the round-half-up shift are software.
; They prove softmax, SwiGLU, RoPE, RMSNorm, and the sampler. They are not the production
; matrix product. That stays the PPU multiplier in the matrix bench.
;
; LUT bytes are produced by the host converter and included from a temp file.
; Offsets match luts.bin: squares at 0, rsqrt at 512, exp at 2048, sigmoid
; at 3584, RoPE cos at 5632, RoPE sin at 9728, recip and scale pairs at 13824.

.p816
.smart
.include "hw.inc"

RSQRT_OFF = 512
EXP_OFF = 2048
SIG_OFF = 3584
COS_OFF = 5632
SIN_OFF = 9728
RECIP_OFF = 13824

.segment "CODE"

.proc rti_stub
    rti
.endproc

; Enter with A 16-bit and X 8-bit. The word in A is stored and the 16-bit cursor moves.
.proc store16
    rep #$10
    .a16
    .i16
    ldx a:$0018
    sta a:$0400, x
    inx
    inx
    stx a:$0018
    sep #$30
    .a8
    .i8
    rts
.endproc

.proc advance
    rep #$20
    .a16
    inc a:$0012
    sep #$20
    .a8
    rts
.endproc

; Returns the next directory word in A, with A 16-bit.
.proc read_word_a
    rep #$20
    .a16
    lda ($12)
    inc a:$0012
    inc a:$0012
    rts
.endproc

; X is the destination. Four bytes, pointer advances.
.proc load4
    sep #$30
    .a8
    .i8
    ldy #4
@loop:
    lda ($12)
    sta a:$0000, x
    jsr advance
    inx
    dey
    bne @loop
    rts
.endproc

.proc move30_to_24
    sep #$30
    .a8
    .i8
    ldx #0
@copy:
    lda a:$0030, x
    sta a:$0024, x
    inx
    cpx #4
    bne @copy
    rts
.endproc

.proc move24_to_a0
    sep #$30
    .a8
    .i8
    ldx #0
@copy:
    lda a:$0024, x
    sta a:$00a0, x
    inx
    cpx #4
    bne @copy
    rts
.endproc

.proc store32
    rep #$20
    .a16
    lda a:$0024
    jsr store16
    rep #$20
    .a16
    lda a:$0026
    jsr store16
    sep #$20
    .a8
    rts
.endproc

; Two's complement of the 16-bit word at X.
.proc neg16_x
    sep #$30
    .a8
    .i8
    lda a:$0000, x
    eor #$ff
    clc
    adc #1
    sta a:$0000, x
    inx
    lda a:$0000, x
    eor #$ff
    adc #0
    sta a:$0000, x
    rts
.endproc

.proc neg32_24
    sep #$30
    .a8
    .i8
    ldx #0
@inv:
    lda a:$0024, x
    eor #$ff
    sta a:$0024, x
    inx
    cpx #4
    bne @inv
    clc
    lda a:$0024
    adc #1
    sta a:$0024
    lda a:$0025
    adc #0
    sta a:$0025
    lda a:$0026
    adc #0
    sta a:$0026
    lda a:$0027
    adc #0
    sta a:$0027
    rts
.endproc

.proc abs32_24
    sep #$30
    .a8
    .i8
    lda a:$0027
    bpl @pos
    jsr neg32_24
@pos:
    rts
.endproc

; Unsigned 32/32 restoring division. Numerator at $30 becomes the quotient.
; Denominator at $34. Remainder at $38. Denominator 0 is not called.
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

; Signed 16-by-16. $20 and $22 are the factors. The product is the i32 at $24.
.proc mul_i16
    sep #$30
    .a8
    .i8
    lda a:$0021
    eor a:$0023
    and #$80
    sta a:$002e
    lda a:$0021
    bpl @apos
    ldx #$20
    jsr neg16_x
@apos:
    lda a:$0023
    bpl @bpos
    ldx #$22
    jsr neg16_x
@bpos:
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
    lda a:$002e
    beq @done
    jsr neg32_24
@done:
    rts
.endproc

; Round-half-up shift of the i32 at $24. The shift is the signed byte at $1A.
; A negative shift is a left shift. Zero leaves the value alone.
.proc rshift_round
    sep #$30
    .a8
    .i8
    lda a:$001A
    bne @nonzero
    rts
@nonzero:
    bpl @positive
    jmp @left
@positive:
    lda a:$0027
    and #$80
    sta a:$002e
    jsr abs32_24
    lda #1
    sta a:$0028
    stz a:$0029
    stz a:$002a
    stz a:$002b
    lda a:$001A
    sec
    sbc #1
    beq @added
    tax
@build:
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
    bne @build
@added:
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
    ldx a:$001A
@right:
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
    bne @right
    lda a:$002e
    beq @done
    jsr neg32_24
@done:
    rts
@left:
    lda a:$001A
    eor #$ff
    clc
    adc #1
    tax
@lshift:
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
    dex
    bne @lshift
    rts
.endproc

; A 16-bit, candidate in A, max at $50. Carry set means the candidate is greater.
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

.proc run_divs
    sep #$30
    .a8
    .i8
    lda ($12)
    sta a:$001c
    jsr advance
@case:
    lda a:$001c
    beq @done
    ldx #$30
    jsr load4
    ldx #$34
    jsr load4
    jsr div32
    jsr move30_to_24
    jsr store32
    dec a:$001c
    bra @case
@done:
    rts
.endproc

.proc run_muls
    sep #$30
    .a8
    .i8
    lda ($12)
    sta a:$001c
    jsr advance
@case:
    lda a:$001c
    beq @done
    jsr read_word_a
    .a16
    sta a:$0020
    sep #$20
    .a8
    jsr read_word_a
    .a16
    sta a:$0022
    sep #$20
    .a8
    jsr mul_i16
    jsr store32
    dec a:$001c
    bra @case
@done:
    rts
.endproc

.proc run_rshifts
    sep #$30
    .a8
    .i8
    lda ($12)
    sta a:$001c
    jsr advance
@case:
    lda a:$001c
    beq @done
    ldx #$24
    jsr load4
    lda ($12)
    sta a:$001a
    jsr advance
    jsr rshift_round
    jsr store32
    dec a:$001c
    bra @case
@done:
    rts
.endproc

.proc softmax_max
    sep #$30
    .a8
    .i8
    rep #$20
    .a16
    lda a:$0080
    sta a:$0050
    sep #$20
    .a8
    lda a:$001e
    cmp #1
    beq @done
    tay
    dey
    ldx #2
@scan:
    cpy #0
    beq @done
    rep #$20
    .a16
    lda a:$0080, x
    jsr i16_gt_max
    bcc @keep
    sta a:$0050
@keep:
    sep #$20
    .a8
    inx
    inx
    dey
    bra @scan
@done:
    rts
.endproc

.proc softmax_zero_z
    sep #$30
    .a8
    .i8
    ldy a:$001e
    ldx #0
@out:
    cpy #0
    beq @done
    rep #$20
    .a16
    lda #0
    cpx #0
    bne @store
    lda #255
@store:
    jsr store16
    sep #$20
    .a8
    inx
    dey
    bra @out
@done:
    rts
.endproc

.proc half_z
    sep #$30
    .a8
    .i8
    lda a:$0063
    lsr a
    sta a:$002b
    lda a:$0062
    ror a
    sta a:$002a
    lda a:$0061
    ror a
    sta a:$0029
    lda a:$0060
    ror a
    sta a:$0028
    rts
.endproc

.proc copy_z_to_den
    sep #$30
    .a8
    .i8
    ldx #0
@copy:
    lda a:$0060, x
    sta a:$0034, x
    inx
    cpx #4
    bne @copy
    rts
.endproc

.proc div_one_weight
    sep #$30
    .a8
    .i8
    ldx a:$0016
    lda #0
    sta a:$0030
    sta a:$0033
    lda a:$0070, x
    sta a:$0031
    lda a:$0071, x
    sta a:$0032
    sec
    lda a:$0030
    sbc a:$0070, x
    sta a:$0030
    lda a:$0031
    sbc a:$0071, x
    sta a:$0031
    lda a:$0032
    sbc #0
    sta a:$0032
    lda a:$0033
    sbc #0
    sta a:$0033
    clc
    lda a:$0030
    adc a:$0028
    sta a:$0030
    lda a:$0031
    adc a:$0029
    sta a:$0031
    lda a:$0032
    adc a:$002a
    sta a:$0032
    lda a:$0033
    adc a:$002b
    sta a:$0033
    jsr div32
    lda a:$0031
    ora a:$0032
    ora a:$0033
    bne @sat
    lda a:$0030
    cmp #255
    bcc @byte
    beq @byte
@sat:
    lda #255
@byte:
    rep #$20
    .a16
    and #$00ff
    jsr store16
    sep #$20
    .a8
    rts
.endproc

.proc softmax_one
    sep #$30
    .a8
    .i8
    jsr softmax_max
    rep #$20
    .a16
    lda #0
    sta a:$0060
    sta a:$0062
    sep #$20
    .a8
    stz a:$0016
    ldy a:$001e
@weight:
    cpy #0
    beq @weightdone
    ldx a:$0016
    rep #$20
    .a16
    lda a:$0050
    sec
    sbc a:$0080, x
    sta a:$0052
    cmp #768
    bcs @zerow
    asl a
    rep #$10
    .i16
    tax
    lda luts + EXP_OFF, x
    sta a:$0054
    sep #$10
    .i8
    bra @acc
@zerow:
    lda #0
    sta a:$0054
@acc:
    clc
    lda a:$0060
    adc a:$0054
    sta a:$0060
    lda a:$0062
    adc #0
    sta a:$0062
    ldx a:$0016
    lda a:$0054
    sta a:$0070, x
    sep #$20
    .a8
    inc a:$0016
    inc a:$0016
    dey
    bra @weight
@weightdone:
    lda a:$0060
    ora a:$0061
    ora a:$0062
    ora a:$0063
    bne @divide
    jmp softmax_zero_z
@divide:
    jsr half_z
    jsr copy_z_to_den
    stz a:$0016
    ldy a:$001e
@divw:
    cpy #0
    beq @done
    jsr div_one_weight
    inc a:$0016
    inc a:$0016
    dey
    bra @divw
@done:
    rts
.endproc

.proc run_softmax
    sep #$30
    .a8
    .i8
    lda ($12)
    sta a:$001c
    jsr advance
@case:
    lda a:$001c
    beq @done
    lda ($12)
    sta a:$001e
    jsr advance
    ldy a:$001e
    ldx #0
@copy:
    cpy #0
    beq @go
    rep #$20
    .a16
    lda ($12)
    sta a:$0080, x
    inc a:$0012
    inc a:$0012
    sep #$20
    .a8
    inx
    inx
    dey
    bra @copy
@go:
    jsr softmax_one
    dec a:$001c
    bra @case
@done:
    rts
.endproc

.proc max_abs_hb
    sep #$30
    .a8
    .i8
    stz a:$0050
    stz a:$0051
    ldy a:$001e
    ldx #0
@loop:
    cpy #0
    beq @done
    rep #$20
    .a16
    lda a:$0090, x
    bpl @pos
    eor #$ffff
    inc a
@pos:
    cmp a:$0050
    bcc @keep
    sta a:$0050
@keep:
    sep #$20
    .a8
    inx
    inx
    dey
    bra @loop
@done:
    rts
.endproc

; e at $1D. Shift max_abs until it fits, at most 7 steps, matching swiglu_q11.
.proc find_e
    sep #$30
    .a8
    .i8
    stz a:$001d
@again:
    lda a:$001d
    cmp #7
    bcs @done
    rep #$20
    .a16
    lda a:$0050
    ldx a:$001d
    inx
    inx
    inx
    inx
@sh:
    lsr a
    dex
    bne @sh
    cmp #128
    sep #$20
    .a8
    bcs @bump
    rts
@bump:
    inc a:$001d
    bra @again
@done:
    rts
.endproc

; i32 at $24 clamped to an i8 bit pattern in A.
.proc clamp_i8
    sep #$30
    .a8
    .i8
    lda a:$0027
    bmi @neg
    lda a:$0025
    ora a:$0026
    ora a:$0027
    bne @satpos
    lda a:$0024
    cmp #128
    bcs @satpos
    rts
@satpos:
    lda #127
    rts
@neg:
    lda a:$0025
    and a:$0026
    and a:$0027
    cmp #$ff
    bne @satneg
    lda a:$0024
    cmp #$80
    bcc @satneg
    rts
@satneg:
    lda #$80
    rts
.endproc

.proc load_sig
    rep #$20
    .a16
    lda a:$001d
    and #$00ff
    xba
    sta a:$0022
    lda a:$001f
    and #$00ff
    ora a:$0022
    rep #$10
    .i16
    tax
    sep #$20
    .a8
    lda luts + SIG_OFF, x
    sta a:$0022
    stz a:$0023
    sep #$10
    .i8
    rts
.endproc

.proc clamp_i16_store
    rep #$20
    .a16
    lda a:$0026
    beq @pos
    cmp #$ffff
    beq @negfit
    lda a:$0026
    bmi @satneg
    bra @satpos
@pos:
    lda a:$0024
    cmp #$8000
    bcs @satpos
    jsr store16
    sep #$20
    .a8
    rts
@negfit:
    .a16
    lda a:$0024
    cmp #$8000
    bcc @satneg
    jsr store16
    sep #$20
    .a8
    rts
@satpos:
    .a16
    lda #32767
    jsr store16
    sep #$20
    .a8
    rts
@satneg:
    .a16
    lda #$8000
    jsr store16
    sep #$20
    .a8
    rts
.endproc

.proc swiglu_one
    sep #$30
    .a8
    .i8
    jsr max_abs_hb
    jsr find_e
    stz a:$0016
    ldy a:$001e
@el:
    cpy #0
    beq @done
    ldx a:$0016
    rep #$20
    .a16
    lda a:$0090, x
    sta a:$0024
    sep #$20
    .a8
    lda a:$0025
    bpl @pos
    lda #$ff
    sta a:$0026
    sta a:$0027
    bra @shift
@pos:
    stz a:$0026
    stz a:$0027
@shift:
    lda a:$001d
    clc
    adc #4
    sta a:$001a
    jsr rshift_round
    jsr clamp_i8
    sta a:$001f
    jsr load_sig
    ldx a:$0016
    rep #$20
    .a16
    lda a:$0090, x
    sta a:$0020
    sep #$20
    .a8
    jsr mul_i16
    lda #8
    sta a:$001a
    jsr rshift_round
    rep #$20
    .a16
    lda a:$0024
    sta a:$0020
    ldx a:$0016
    lda a:$00a0, x
    sta a:$0022
    sep #$20
    .a8
    jsr mul_i16
    lda #11
    sta a:$001a
    jsr rshift_round
    jsr clamp_i16_store
    inc a:$0016
    inc a:$0016
    dey
    bra @el
@done:
    rts
.endproc

.proc run_swiglu
    sep #$30
    .a8
    .i8
    lda ($12)
    sta a:$001c
    jsr advance
@case:
    lda a:$001c
    beq @done
    lda ($12)
    sta a:$001e
    jsr advance
    ldx #0
    ldy a:$001e
@hb:
    cpy #0
    beq @hb2
    rep #$20
    .a16
    lda ($12)
    sta a:$0090, x
    inc a:$0012
    inc a:$0012
    sep #$20
    .a8
    inx
    inx
    dey
    bra @hb
@hb2:
    ldx #0
    ldy a:$001e
@h2:
    cpy #0
    beq @go
    rep #$20
    .a16
    lda ($12)
    sta a:$00a0, x
    inc a:$0012
    inc a:$0012
    sep #$20
    .a8
    inx
    inx
    dey
    bra @h2
@go:
    jsr swiglu_one
    dec a:$001c
    bra @case
@done:
    rts
.endproc

.proc sub_saved_minus_24
    sep #$30
    .a8
    .i8
    sec
    lda a:$00a0
    sbc a:$0024
    sta a:$0024
    lda a:$00a1
    sbc a:$0025
    sta a:$0025
    lda a:$00a2
    sbc a:$0026
    sta a:$0026
    lda a:$00a3
    sbc a:$0027
    sta a:$0027
    rts
.endproc

.proc add_saved_plus_24
    sep #$30
    .a8
    .i8
    clc
    lda a:$00a0
    adc a:$0024
    sta a:$0024
    lda a:$00a1
    adc a:$0025
    sta a:$0025
    lda a:$00a2
    adc a:$0026
    sta a:$0026
    lda a:$00a3
    adc a:$0027
    sta a:$0027
    rts
.endproc

; One head. The eight i16 values are at $B0. Position is at $50.
.proc rope_head
    sep #$30
    .a8
    .i8
    stz a:$001f
@pair:
    lda a:$001f
    cmp #4
    bcc @body
    jmp @done
@body:
    rep #$20
    .a16
    lda a:$001f
    and #$00ff
    sta a:$0020
    lda a:$0050
    asl a
    asl a
    clc
    adc a:$0020
    asl a
    rep #$10
    .i16
    tax
    lda luts + COS_OFF, x
    sta a:$0094
    lda luts + SIN_OFF, x
    sta a:$0096
    sep #$30
    .a8
    .i8
    lda a:$001f
    asl a
    asl a
    tax
    rep #$20
    .a16
    lda a:$00b0, x
    sta a:$0090
    lda a:$00b2, x
    sta a:$0092
    lda a:$0090
    sta a:$0020
    lda a:$0094
    sta a:$0022
    sep #$20
    .a8
    jsr mul_i16
    jsr move24_to_a0
    rep #$20
    .a16
    lda a:$0092
    sta a:$0020
    lda a:$0096
    sta a:$0022
    sep #$20
    .a8
    jsr mul_i16
    jsr sub_saved_minus_24
    lda #14
    sta a:$001a
    jsr rshift_round
    jsr clamp_i16_store
    rep #$20
    .a16
    lda a:$0090
    sta a:$0020
    lda a:$0096
    sta a:$0022
    sep #$20
    .a8
    jsr mul_i16
    jsr move24_to_a0
    rep #$20
    .a16
    lda a:$0092
    sta a:$0020
    lda a:$0094
    sta a:$0022
    sep #$20
    .a8
    jsr mul_i16
    jsr add_saved_plus_24
    lda #14
    sta a:$001a
    jsr rshift_round
    jsr clamp_i16_store
    inc a:$001f
    jmp @pair
@done:
    rts
.endproc

.proc run_rope
    sep #$30
    .a8
    .i8
    lda ($12)
    sta a:$001c
    jsr advance
@case:
    lda a:$001c
    beq @done
    jsr read_word_a
    .a16
    sta a:$0050
    sep #$20
    .a8
    lda ($12)
    sta a:$001e
    jsr advance
@head:
    lda a:$001e
    beq @next
    ldy #8
    ldx #0
@copy:
    cpy #0
    beq @go
    rep #$20
    .a16
    lda ($12)
    sta a:$00b0, x
    inc a:$0012
    inc a:$0012
    sep #$20
    .a8
    inx
    inx
    dey
    bra @copy
@go:
    jsr rope_head
    dec a:$001e
    bra @head
@next:
    dec a:$001c
    bra @case
@done:
    rts
.endproc

; Absolute value of count Y words at absolute base X. The peak is a u16 at $50.
; 0x8000 stays 0x8000. Vectors in this bench are at most 8 words.
.proc max_abs_at
    sep #$30
    .a8
    .i8
    stz a:$0050
    stz a:$0051
@loop:
    cpy #0
    beq @done
    rep #$20
    .a16
    lda a:$0000, x
    bpl @pos
    eor #$ffff
    inc a
@pos:
    .a16
    cmp a:$0050
    bcc @keep
    sta a:$0050
@keep:
    sep #$20
    .a8
    inx
    inx
    dey
    bra @loop
@done:
    sep #$20
    .a8
    rts
.endproc

; n zero q bytes, then mantissa 0 and exponent 0. Each q byte is a zero-extended word.
.proc store_q_zeros
    sep #$30
    .a8
    .i8
    ldy a:$001e
@z:
    cpy #0
    beq @scale
    rep #$20
    .a16
    lda #0
    jsr store16
    sep #$20
    .a8
    dey
    bra @z
@scale:
    rep #$20
    .a16
    lda #0
    jsr store16
    rep #$20
    .a16
    lda #0
    jsr store16
    sep #$20
    .a8
    rts
.endproc

; sh_u for rmsnorm_quant. max_abs is at $50. The signed shift byte is left at $1A.
; 8-bit inc and dec, so $1B stays untouched. Stop the left shift when sh_u is -8.
.proc find_sh_u
    sep #$30
    .a8
    .i8
    stz a:$001a
@ge:
    rep #$20
    .a16
    lda a:$0050
    cmp #128
    bcc @lt
    lsr a
    sta a:$0050
    sep #$20
    .a8
    inc a:$001a
    jmp @ge
@lt:
    sep #$20
    .a8
@small:
    rep #$20
    .a16
    lda a:$0050
    cmp #64
    bcs @done
    sep #$20
    .a8
    lda a:$001a
    clc
    adc #8
    beq @done
    bmi @done
    rep #$20
    .a16
    lda a:$0050
    asl a
    sta a:$0050
    sep #$20
    .a8
    dec a:$001a
    jmp @small
@done:
    sep #$20
    .a8
    rts
.endproc

; The i16 at $24/$25 becomes an i32. High bytes are the sign.
.proc sext_24
    sep #$20
    .a8
    lda a:$0025
    bpl @pos
    lda #$ff
    sta a:$0026
    sta a:$0027
    rts
@pos:
    .a8
    stz a:$0026
    stz a:$0027
    rts
.endproc

; i32 at $24 clamped to -127..127. -128 becomes -127. The byte is returned in A.
.proc clamp_q7
    sep #$30
    .a8
    .i8
    lda a:$0027
    bmi @neg
    lda a:$0025
    ora a:$0026
    ora a:$0027
    bne @satpos
    lda a:$0024
    cmp #128
    bcs @satpos
    rts
@satpos:
    lda #127
    rts
@neg:
    lda a:$0025
    and a:$0026
    and a:$0027
    cmp #$ff
    bne @satneg
    lda a:$0024
    cmp #$81
    bcc @satneg
    rts
@satneg:
    lda #$81
    rts
.endproc

; Write the clamped byte at $1F as an i16 at $80 plus the offset in $16.
.proc store_u
    sep #$30
    .a8
    .i8
    ldx a:$0016
    lda a:$001f
    sta a:$0080, x
    bpl @hi
    lda #$ff
    bra @st
@hi:
    lda #0
@st:
    sta a:$0081, x
    rts
.endproc

; sq256[abs(u)] added into the u32 at $60. abs(u) is 0..127, so the byte index fits in X.
.proc add_square
    sep #$30
    .a8
    .i8
    lda a:$001f
    bpl @pos
    eor #$ff
    clc
    adc #1
@pos:
    asl a
    tax
    rep #$20
    .a16
    lda luts, x
    clc
    adc a:$0060
    sta a:$0060
    lda a:$0062
    adc #0
    sta a:$0062
    sep #$20
    .a8
    rts
.endproc

; Bring the sum at $60 into [256, 1023] by shifts of 2. k, a signed byte, is left at $1D.
.proc scale_sum
    sep #$30
    .a8
    .i8
    stz a:$001d
@ge:
    lda a:$0062
    ora a:$0063
    bne @shr
    rep #$20
    .a16
    lda a:$0060
    cmp #1024
    sep #$20
    .a8
    bcc @lt
@shr:
    ldx #2
@bit:
    lda a:$0063
    lsr a
    sta a:$0063
    lda a:$0062
    ror a
    sta a:$0062
    lda a:$0061
    ror a
    sta a:$0061
    lda a:$0060
    ror a
    sta a:$0060
    dex
    bne @bit
    inc a:$001d
    jmp @ge
@lt:
    lda a:$0061
    ora a:$0062
    ora a:$0063
    bne @done
    ldx #2
@lbit:
    lda a:$0060
    asl a
    sta a:$0060
    lda a:$0061
    rol a
    sta a:$0061
    lda a:$0062
    rol a
    sta a:$0062
    lda a:$0063
    rol a
    sta a:$0063
    dex
    bne @lbit
    dec a:$001d
    jmp @lt
@done:
    rts
.endproc

; rsqrt[m - 256] as a u16 at $54. m is the scaled sum, in 256..1023.
.proc load_rsqrt
    rep #$20
    .a16
    lda a:$0060
    sec
    sbc #256
    asl a
    rep #$10
    .i16
    tax
    lda luts + RSQRT_OFF, x
    sta a:$0054
    sep #$30
    .a8
    .i8
    rts
.endproc

; i32 at $24 clamped to i16 and stored at $B0 plus the offset in $16.
.proc clamp_i16_at_x
    sep #$10
    .i8
    ldx a:$0016
    rep #$20
    .a16
    lda a:$0026
    beq @pos
    cmp #$ffff
    beq @negfit
    lda a:$0026
    bmi @satneg
    bra @satpos
@pos:
    .a16
    lda a:$0024
    cmp #$8000
    bcs @satpos
    sta a:$00b0, x
    sep #$20
    .a8
    rts
@negfit:
    .a16
    lda a:$0024
    cmp #$8000
    bcc @satneg
    sta a:$00b0, x
    sep #$20
    .a8
    rts
@satpos:
    .a16
    lda #32767
    sta a:$00b0, x
    sep #$20
    .a8
    rts
@satneg:
    .a16
    lda #$8000
    sta a:$00b0, x
    sep #$20
    .a8
    rts
.endproc

; One RMSNorm row of y values at $B0. u is at $80, gains at $90, r at $54, k at $1D.
.proc norm_row
    sep #$30
    .a8
    .i8
    stz a:$0016
    ldy a:$001e
@el:
    cpy #0
    beq @done
    ldx a:$0016
    rep #$20
    .a16
    lda a:$0080, x
    sta a:$0020
    lda a:$0054
    sta a:$0022
    sep #$20
    .a8
    jsr mul_i16
    lda a:$001d
    clc
    adc #1
    sta a:$001a
    jsr rshift_round
    ldx a:$0016
    rep #$20
    .a16
    lda a:$0024
    sta a:$0020
    lda a:$0090, x
    sta a:$0022
    sep #$20
    .a8
    jsr mul_i16
    lda #11
    sta a:$001a
    jsr rshift_round
    jsr clamp_i16_at_x
    inc a:$0016
    inc a:$0016
    dey
    jmp @el
@done:
    rts
.endproc

; Quantize shift. max_abs at $50 ends in 128..255. The signed shift byte is at $1A.
.proc find_sh_q
    sep #$30
    .a8
    .i8
    stz a:$001a
@ge:
    rep #$20
    .a16
    lda a:$0050
    cmp #256
    bcc @lt
    lsr a
    sta a:$0050
    sep #$20
    .a8
    inc a:$001a
    jmp @ge
@lt:
    sep #$20
    .a8
@small:
    rep #$20
    .a16
    lda a:$0050
    cmp #128
    bcs @done
    asl a
    sta a:$0050
    sep #$20
    .a8
    dec a:$001a
    jmp @small
@done:
    sep #$20
    .a8
    rts
.endproc

; recip128 and scale_m128 for idx = nm - 128. The bytes land at $52 and $54.
.proc load_recip_scale
    sep #$30
    .a8
    .i8
    lda a:$0050
    sec
    sbc #128
    asl a
    tax
    lda luts + RECIP_OFF, x
    sta a:$0052
    stz a:$0053
    inx
    lda luts + RECIP_OFF, x
    sta a:$0054
    stz a:$0055
    rts
.endproc

; quantize_vec_i16 of the y row at $B0, with Q_RES = 11 (single-rounding #94).
; Each q byte is stored zero-extended, then the mantissa, then the exponent.
.proc quantize_y
    sep #$30
    .a8
    .i8
    ldx #$b0
    ldy a:$001e
    jsr max_abs_at
    lda a:$0050
    ora a:$0051
    bne @go
    jsr store_q_zeros
    rts
@go:
    jsr find_sh_q
    jsr load_recip_scale
    lda a:$001a
    sta a:$001d
    ; shift_left = 8 - sh in 0..=15 stored in $24.
    lda #8
    sec
    sbc a:$001d
    sta a:$0024
    stz a:$0016
    ldy a:$001e
@el:
    cpy #0
    beq @scale
    ldx a:$0016
    stz a:$0025
    rep #$20
    .a16
    lda a:$00b0, x
    bpl @pos
    eor #$ffff
    inc a
    sep #$20
    .a8
    inc a:$0025
    rep #$20
    .a16
@pos:
    ldx a:$0024
    beq @div_go
@shl:
    asl a
    dex
    bne @shl
@div_go:
    sta f:$004204
    sep #$20
    .a8
    lda a:$0054
    sta f:$004206
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    rep #$20
    .a16
    lda f:$004214
    inc a
    lsr a
    cmp #128
    bcc @clamped
    lda #127
@clamped:
    ldx a:$0025
    beq @store
    eor #$ffff
    inc a
@store:
    and #$00ff
    jsr store16
    sep #$20
    .a8
    inc a:$0016
    inc a:$0016
    dey
    jmp @el
@scale:
    lda a:$0054
    sta a:$0020
    stz a:$0021
    rep #$20
    .a16
    lda a:$0020
    and #$00ff
    jsr store16
    sep #$20
    .a8
    lda #18
    sec
    sbc a:$001d
    sta a:$0020
    stz a:$0021
    rep #$20
    .a16
    lda a:$0020
    and #$00ff
    jsr store16
    sep #$20
    .a8
    rts
.endproc

; Direct single-rounding quantize_vec_i16 cases (#94): count, then n and n signed words.
.proc run_quant
    sep #$30
    .a8
    .i8
    lda ($12)
    sta a:$001c
    jsr advance
@case:
    lda a:$001c
    beq @done
    lda ($12)
    sta a:$001e
    jsr advance
    ldx #0
    ldy a:$001e
@load:
    cpy #0
    beq @go
    jsr read_word_a
    .a16
    sta a:$00b0, x
    sep #$20
    .a8
    inx
    inx
    dey
    bra @load
@go:
    jsr quantize_y
    dec a:$001c
    bra @case
@done:
    rts
.endproc

; One directory case. x is at $80, gains at $90, n at $1E. sh_u stays at $1A for every element.
.proc rms_one
    sep #$30
    .a8
    .i8
    ldx #$80
    ldy a:$001e
    jsr max_abs_at
    lda a:$0050
    ora a:$0051
    bne @go
    jsr store_q_zeros
    rts
@go:
    jsr find_sh_u
    stz a:$0060
    stz a:$0061
    stz a:$0062
    stz a:$0063
    stz a:$0016
    ldy a:$001e
@u:
    cpy #0
    beq @sum
    ldx a:$0016
    rep #$20
    .a16
    lda a:$0080, x
    sta a:$0024
    sep #$20
    .a8
    jsr sext_24
    jsr rshift_round
    jsr clamp_q7
    sta a:$001f
    jsr store_u
    jsr add_square
    inc a:$0016
    inc a:$0016
    dey
    jmp @u
@sum:
    lda a:$0060
    ora a:$0061
    ora a:$0062
    ora a:$0063
    bne @sc
    jsr store_q_zeros
    rts
@sc:
    jsr scale_sum
    jsr load_rsqrt
    jsr norm_row
    jsr quantize_y
    rts
.endproc

; Directory: count, then cases of n, n x words, n gain words. n is at most 8.
.proc run_rms
    sep #$30
    .a8
    .i8
    lda ($12)
    sta a:$001c
    jsr advance
@case:
    lda a:$001c
    beq @done
    lda ($12)
    sta a:$001e
    jsr advance
    ldx #0
    ldy a:$001e
@x:
    cpy #0
    beq @gains
    jsr read_word_a
    .a16
    sta a:$0080, x
    sep #$20
    .a8
    inx
    inx
    dey
    bra @x
@gains:
    ldx #0
    ldy a:$001e
@g:
    cpy #0
    beq @go
    jsr read_word_a
    .a16
    sta a:$0090, x
    sep #$20
    .a8
    inx
    inx
    dey
    bra @g
@go:
    jsr rms_one
    dec a:$001c
    bra @case
@done:
    rts
.endproc

; Unsigned 16-by-16. $20 and $22 are the factors. The product is the u32 at $24.
; $22 is consumed. $20 is kept.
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

; LFSR-16 at $32. A zero state is reseeded with $ACE1 before the step.
.proc lfsr_next
    rep #$20
    .a16
    lda a:$0032
    bne @nz
    lda #$ace1
@nz:
    .a16
    lsr a
    bcc @nos
    eor #$b400
@nos:
    .a16
    sta a:$0032
    sep #$20
    .a8
    rts
.endproc

; Index byte in A, then the LFSR word. Both are result words.
.proc store_pick
    sep #$20
    .a8
    sta a:$0020
    stz a:$0021
    rep #$20
    .a16
    lda a:$0020
    and #$00ff
    jsr store16
    rep #$20
    .a16
    lda a:$0032
    jsr store16
    sep #$20
    .a8
    rts
.endproc

; (u * m) >> 8 as an i16 in A. u is the u16 at $20. m is the u16 at $22.
.proc mul_shift8
    sep #$30
    .a8
    .i8
    jsr mul_u16
    rep #$20
    .a16
    lda a:$0025
    sep #$20
    .a8
    rts
.endproc

; Repetition penalty in place on the logits at $80. Seen tokens are penalized once.
.proc apply_rep
    sep #$30
    .a8
    .i8
    lda a:$001b
    bne @on
    jmp @done
@on:
    lda a:$0034
    bne @has
    jmp @done
@has:
    stz a:$0036
    stz a:$0016
    ldy a:$0034
@tid:
    cpy #0
    bne @body
    jmp @done
@body:
    ldx a:$0016
    lda a:$0070, x
    cmp a:$001e
    bcc @use
    jmp @next
@use:
    sta a:$0038
    lda #1
    ldx a:$0038
    beq @mask
@bit:
    asl a
    dex
    bne @bit
@mask:
    and a:$0036
    bne @next
    lda #1
    ldx a:$0038
    beq @setm
@bit2:
    asl a
    dex
    bne @bit2
@setm:
    ora a:$0036
    sta a:$0036
    lda a:$0038
    asl a
    tax
    rep #$20
    .a16
    lda a:$0080, x
    beq @zero
    bmi @neg
    sta a:$0020
    sep #$20
    .a8
    lda #213
    sta a:$0022
    stz a:$0023
    jsr mul_shift8
    ldx a:$0038
    rep #$20
    .a16
    sta a:$0020
    txa
    asl a
    tax
    lda a:$0020
    sta a:$0080, x
    sep #$20
    .a8
    bra @next
@neg:
    .a16
    eor #$ffff
    inc a
    sta a:$0020
    sep #$20
    .a8
    rep #$20
    .a16
    lda #307
    sta a:$0022
    sep #$20
    .a8
    jsr mul_shift8
    ldx a:$0038
    rep #$20
    .a16
    sta a:$0020
    txa
    asl a
    tax
    lda a:$0020
    ; A negative repetition penalty may exceed the signed magnitude range.
    cmp #$8000
    bcc :+
    lda #$8000
:
    eor #$ffff
    inc a
    sta a:$0080, x
    sep #$20
    .a8
    bra @next
@zero:
    sep #$20
    .a8
@next:
    inc a:$0016
    dey
    jmp @tid
@done:
    rts
.endproc

; Greedy pick. Ties keep the lower index. The LFSR is not stepped.
.proc greedy
    sep #$30
    .a8
    .i8
    rep #$20
    .a16
    lda a:$0080
    sta a:$0050
    sep #$20
    .a8
    stz a:$0052
    lda #1
    sta a:$0016
@scan:
    lda a:$0016
    cmp a:$001e
    bcs @out
    lda a:$0016
    asl a
    tax
    rep #$20
    .a16
    lda a:$0080, x
    jsr i16_gt_max
    bcc @keep
    sta a:$0050
    sep #$20
    .a8
    lda a:$0016
    sta a:$0052
    bra @step
@keep:
    sep #$20
    .a8
@step:
    inc a:$0016
    jmp @scan
@out:
    lda a:$0052
    jsr store_pick
    rts
.endproc

; Fill up to k entries. k is at $1D. A later value replaces the current minimum.
; On a value tie the larger id is the minimum, so the smaller id stays.
.proc topk_fill
    sep #$30
    .a8
    .i8
    stz a:$001f
    stz a:$0016
@el:
    lda a:$0016
    cmp a:$001e
    bcc @more
    jmp @done
@more:
    lda a:$001f
    cmp a:$001d
    bcs @full
    lda a:$001f
    tax
    lda a:$0016
    sta a:$0090, x
    lda a:$0016
    asl a
    tax
    rep #$20
    .a16
    lda a:$0080, x
    pha
    sep #$20
    .a8
    lda a:$001f
    asl a
    tax
    rep #$20
    .a16
    pla
    sta a:$00a0, x
    sep #$20
    .a8
    inc a:$001f
    jmp @step
@full:
    stz a:$0038
    lda #1
    sta a:$003a
@min:
    lda a:$003a
    cmp a:$001d
    bcs @have
    lda a:$003a
    asl a
    tax
    rep #$20
    .a16
    lda a:$00a0, x
    pha
    lda a:$0038
    and #$00ff
    asl a
    tax
    lda a:$00a0, x
    sta a:$0050
    pla
    cmp a:$0050
    beq @idtie
    jsr i16_gt_max
    bcs @notmin
    bra @takemin
@idtie:
    sep #$20
    .a8
    ldx a:$003a
    lda a:$0090, x
    ldx a:$0038
    cmp a:$0090, x
    bcc @notmin8
    beq @notmin8
@takemin:
    sep #$20
    .a8
    lda a:$003a
    sta a:$0038
    bra @nextj
@notmin:
    sep #$20
    .a8
@notmin8:
@nextj:
    inc a:$003a
    jmp @min
@have:
    lda a:$0016
    asl a
    tax
    rep #$20
    .a16
    lda a:$0080, x
    pha
    lda a:$0038
    and #$00ff
    asl a
    tax
    lda a:$00a0, x
    sta a:$0050
    pla
    jsr i16_gt_max
    bcc @step16
    pha
    sep #$20
    .a8
    ldx a:$0038
    lda a:$0016
    sta a:$0090, x
    lda a:$0038
    asl a
    tax
    rep #$20
    .a16
    pla
    sta a:$00a0, x
    sep #$20
    .a8
    bra @step
@step16:
    sep #$20
    .a8
@step:
    inc a:$0016
    jmp @el
@done:
    rts
.endproc

; Bubble the top list into value order, highest first. Equal values keep the smaller id first.
.proc sort_top
    sep #$30
    .a8
    .i8
    lda a:$001f
    cmp #2
    bcs @pass
    jmp @done
@pass:
    stz a:$0038
    stz a:$0016
@pair:
    lda a:$0016
    inc a
    cmp a:$001f
    bcs @passdone
    lda a:$0016
    asl a
    tax
    rep #$20
    .a16
    lda a:$00a0, x
    pha
    lda a:$0016
    and #$00ff
    inc a
    asl a
    tax
    lda a:$00a0, x
    sta a:$0050
    pla
    cmp a:$0050
    beq @ids
    jsr i16_gt_max
    bcs @noswap
    bra @swap
@ids:
    sep #$20
    .a8
    ldx a:$0016
    lda a:$0090, x
    inx
    cmp a:$0090, x
    bcc @noswap8
    beq @noswap8
@swap:
    sep #$20
    .a8
    ldx a:$0016
    lda a:$0090, x
    sta a:$003c
    inx
    lda a:$0090, x
    sta a:$003b
    lda a:$003c
    sta a:$0090, x
    dex
    lda a:$003b
    sta a:$0090, x
    txa
    asl a
    tax
    rep #$20
    .a16
    lda a:$00a0, x
    pha
    lda a:$00a2, x
    sta a:$00a0, x
    pla
    sta a:$00a2, x
    sep #$20
    .a8
    lda #1
    sta a:$0038
    bra @nextp
@noswap:
    sep #$20
    .a8
@noswap8:
@nextp:
    inc a:$0016
    jmp @pair
@passdone:
    lda a:$0038
    beq @done
    jmp @pass
@done:
    rts
.endproc

; exp weights for the sorted top list. z, a u32, is left at $60.
.proc sample_weights
    sep #$30
    .a8
    .i8
    stz a:$0060
    stz a:$0061
    stz a:$0062
    stz a:$0063
    stz a:$0016
@el:
    lda a:$0016
    cmp a:$001f
    bcc @body
    jmp @done
@body:
    lda a:$0016
    asl a
    tax
    rep #$20
    .a16
    lda a:$00a0
    sec
    sbc a:$00a0, x
    sta a:$0020
    lda a:$0030
    sta a:$0022
    sep #$20
    .a8
    jsr mul_u16
    clc
    lda a:$0024
    adc #64
    sta a:$0024
    lda a:$0025
    adc #0
    sta a:$0025
    lda a:$0026
    adc #0
    sta a:$0026
    lda a:$0027
    adc #0
    sta a:$0027
    ldx #7
@sh:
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
    bne @sh
    lda a:$0026
    ora a:$0027
    bne @zero
    rep #$20
    .a16
    lda a:$0024
    cmp #768
    bcs @zero16
    asl a
    rep #$10
    .i16
    tax
    lda luts + EXP_OFF, x
    sta a:$0054
    sep #$30
    .a8
    .i8
    bra @store
@zero16:
    sep #$30
    .a8
    .i8
@zero:
    stz a:$0054
    stz a:$0055
@store:
    lda a:$0016
    asl a
    tax
    rep #$20
    .a16
    lda a:$0054
    sta a:$00b0, x
    clc
    adc a:$0060
    sta a:$0060
    lda a:$0062
    adc #0
    sta a:$0062
    sep #$20
    .a8
    inc a:$0016
    jmp @el
@done:
    rts
.endproc

; thresh = (lfsr * z) >> 16, as a u32 at $64.
.proc sample_thresh
    sep #$30
    .a8
    .i8
    rep #$20
    .a16
    lda a:$0032
    sta a:$0020
    lda a:$0060
    sta a:$0022
    sep #$20
    .a8
    jsr mul_u16
    rep #$20
    .a16
    lda a:$0026
    sta a:$0064
    sep #$20
    .a8
    rep #$20
    .a16
    lda a:$0032
    sta a:$0020
    lda a:$0062
    sta a:$0022
    sep #$20
    .a8
    jsr mul_u16
    rep #$20
    .a16
    clc
    lda a:$0064
    adc a:$0024
    sta a:$0064
    lda a:$0026
    adc #0
    sta a:$0066
    sep #$20
    .a8
    rts
.endproc

; Draw from the weights. z == 0 keeps the first sorted id. The LFSR was already stepped.
.proc sample_draw
    sep #$30
    .a8
    .i8
    lda a:$0060
    ora a:$0061
    ora a:$0062
    ora a:$0063
    bne @nz
    lda a:$0090
    jsr store_pick
    rts
@nz:
    jsr sample_thresh
    stz a:$0068
    stz a:$0069
    stz a:$006a
    stz a:$006b
    stz a:$0016
@el:
    lda a:$0016
    cmp a:$001f
    bcs @last
    lda a:$0016
    asl a
    tax
    rep #$20
    .a16
    lda a:$00b0, x
    clc
    adc a:$0068
    sta a:$0068
    lda a:$006a
    adc #0
    sta a:$006a
    sec
    lda a:$0064
    sbc a:$0068
    lda a:$0066
    sbc a:$006a
    sep #$20
    .a8
    bcs @next
    ldx a:$0016
    lda a:$0090, x
    jsr store_pick
    rts
@next:
    inc a:$0016
    jmp @el
@last:
    ldx a:$001f
    dex
    lda a:$0090, x
    jsr store_pick
    rts
.endproc

.proc sample_one
    sep #$30
    .a8
    .i8
    jsr apply_rep
    lda a:$001d
    cmp a:$001e
    bcc @keepk
    lda a:$001e
@keepk:
    sta a:$001d
    cmp #2
    bcs @stoch
    jsr greedy
    rts
@stoch:
    jsr topk_fill
    jsr sort_top
    jsr sample_weights
    jsr lfsr_next
    jsr sample_draw
    rts
.endproc

; Directory: count, then cases of n, top_k, inv_temp, lfsr, rep, n_recent,
; n_recent ids, and n logit words. n and n_recent are at most 8.
; The result cursor is one byte. These cases stay inside that byte.
.proc run_sample
    sep #$30
    .a8
    .i8
    lda ($12)
    sta a:$001c
    jsr advance
@case:
    lda a:$001c
    beq @done
    lda ($12)
    sta a:$001e
    jsr advance
    lda ($12)
    sta a:$001d
    jsr advance
    jsr read_word_a
    .a16
    sta a:$0030
    sep #$20
    .a8
    jsr read_word_a
    .a16
    sta a:$0032
    sep #$20
    .a8
    lda ($12)
    sta a:$001b
    jsr advance
    lda ($12)
    sta a:$0034
    jsr advance
    ldx #0
    ldy a:$0034
@recent:
    cpy #0
    beq @logits
    lda ($12)
    sta a:$0070, x
    jsr advance
    inx
    dey
    bra @recent
@logits:
    ldx #0
    ldy a:$001e
@lg:
    cpy #0
    beq @go
    jsr read_word_a
    .a16
    sta a:$0080, x
    sep #$20
    .a8
    inx
    inx
    dey
    bra @lg
@go:
    jsr sample_one
    dec a:$001c
    bra @case
@done:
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
    stz a:$0018
    stz a:$0019
    rep #$20
    .a16
    lda #dir
    sta a:$0012
    sep #$20
    .a8
    jsr run_divs
    jsr run_muls
    jsr run_rshifts
    jsr run_softmax
    jsr run_swiglu
    jsr run_rope
    jsr run_rms
    jsr run_sample
    jsr run_quant
    lda #$01
    sta a:$0010
@forever:
    bra @forever
.endproc

marker:
    .byte "TOKENS4SNES-MATHBENCH", 0

dir:
    .byte 6
    .dword 100, 4
    .dword 0, 5
    .dword 1000, 7
    .dword $00ffffff, 3
    .dword 100000, 1
    .dword 10, 3
    .byte 7
    .word 7, 6
    .word $fffb, 3
    .word 5, $fffd
    .word $fffc, $fffa
    .word 100, 100
    .word 300, 200
    .word $8000, 2
    .byte 7
    .dword 100
    .byte 1
    .dword 5
    .byte 1
    .dword $fffffffb
    .byte 1
    .dword 42
    .byte 0
    .dword 5
    .byte $ff
    .dword 16384
    .byte 14
    .dword $fffffffb
    .byte $ff
    .byte 4
    .byte 2
    .word 0, 0
    .byte 1
    .word 0
    .byte 3
    .word 0, 100, $ffce
    .byte 2
    .word 0, 800
    .byte 3
    .byte 2
    .word 0, 100
    .word 1, 1
    .byte 2
    .word 2000, $ff9c
    .word 500, 100
    .byte 2
    .word 3000, 0
    .word 100, 0
    .byte 2
    .word 0
    .byte 1
    .word 100, 50, $ffec, 30, 0, 1, $ffff, 7
    .word 1
    .byte 2
    .word 1, 2, 3, 4, 5, 6, 7, 8
    .word 8, 7, 6, 5, 4, 3, 2, 1
    .byte 5
    .byte 4
    .word 0, 0, 0, 0
    .word 2048, 2048, 2048, 2048
    .byte 4
    .word 100, $ff9c, 50, 0
    .word 2048, 1024, 4096, 2048
    .byte 4
    .word 1, 2, 3, 4
    .word 2048, 2048, 2048, 2048
    .byte 4
    .word 3000, $f448, 1000, 0
    .word 2048, 2048, 2048, 2048
    .byte 1
    .word 100
    .word 0
    .byte 7
    .byte 3
    .byte 0
    .word 16
    .word $ace1
    .byte 0
    .byte 0
    .word 5, 5, 3
    .byte 3
    .byte 1
    .word 16
    .word 1
    .byte 0
    .byte 0
    .word 10, 30, 20
    .byte 2
    .byte 1
    .word 16
    .word $ace1
    .byte 1
    .byte 1
    .byte 0
    .word 100, 90
    .byte 2
    .byte 1
    .word 16
    .word $ace1
    .byte 1
    .byte 2
    .byte 0, 0
    .word 100, 80
    .byte 2
    .byte 1
    .word 16
    .word 1
    .byte 1
    .byte 1
    .byte 0
    .word $ff9c, $ff92
    .byte 3
    .byte 2
    .word 16
    .word 1
    .byte 0
    .byte 0
    .word 10, 30, 20
    .byte 3
    .byte 8
    .word 16
    .word $ace1
    .byte 0
    .byte 0
    .word 1, 2, 3
    ; Single-rounding quantize_vec_i16 boundary, tie, and i16::MIN vectors (#94).
    .byte 5
    .byte 4
    .word 32767, $8001, 16384, $c000
    .byte 4
    .word $8000, 32767, 129, $ff7f
    .byte 4
    .word 1, $ffff, 0, 1
    .byte 4
    .word 511, 255, 191, $ff41
    .byte 4
    .word 1000, 333, $feb3, 667

.include "math_luts.inc"

.assert * < $ffc0, error, "math bench overflowed the header"

.segment "HEADER"
title:
    .byte "MATH BENCH"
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
