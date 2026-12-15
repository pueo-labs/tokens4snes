; Weighted turtle movement: crisp 1-px step on a fresh tap, eased first stride,
; calm 1-px every 3 frames while held, instant stop on release, and brisk R-hold
; once a path or encounter is familiar.
    lda a:POS
    cmp #41
    bcc @fork
    cmp #215
    bcc @horizontal
@fork:
    lda a:LAST_PAD
    and #$0c00
    cmp #$0800
    beq @upper
    cmp #$0400
    bne @horizontal
    lda #1
    bra @route
@upper:
    lda #0
@route:
    sta a:ROUTE
@horizontal:
    lda a:LAST_PAD
    and #$0300
    beq @idle
    cmp #$0300
    beq @idle
    ldx a:COOLDOWN
    beq @move
    dec a:COOLDOWN
    brl @body
@idle:
    stz a:STRIDE
    stz a:COOLDOWN
    brl @body
@move:
    cmp #$0200
    beq @left
    cmp #$0100
    beq @right
    brl @body
@right:
    stz a:FACE
    lda a:POS
    cmp #232
    bcs @stop_edge
    inc a
    bra @step
@left:
    lda #$40
    sta a:FACE
    lda a:POS
    cmp #24
    bcc @stop_edge
    beq @stop_edge
    dec a
@step:
    sta a:POS
    cmp #54
    bcc :+
    cmp #200
    bcs :+
    lda a:ROUTE
    sta a:ARRIVAL
:
    inc a:STEPS
    lda a:STRIDE
    bne @steady
    ; First step from rest moves immediately, then eases into the stride.
    lda #1
    sta a:STRIDE
    lda #3
    sta a:COOLDOWN
    bra @body
@steady:
    cmp #255
    bcs :+
    inc a
    sta a:STRIDE
:
    ; Allow brisker pace with R held once familiar (saved visit or discovery),
    ; never when browsing the journal.
    lda #2
    ldx a:STATUS
    cpx #3
    beq @set_cool
    ldx a:LAST_PAD
    txa
    and #$0010
    beq @normal_cool
    lda a:DAY
    ora a:CALM_VISITS
    bne @brisk
    lda a:BIRD_CAUSE
    and #$ff00
    cmp #$0200
    bcc @normal_cool
@brisk:
    lda #1
    bra @set_cool
@normal_cool:
    lda #2
@set_cool:
    sta a:COOLDOWN
    bra @body
@stop_edge:
    stz a:STRIDE
    stz a:COOLDOWN
