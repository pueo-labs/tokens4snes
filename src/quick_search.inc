; Optional bank 14 quick pane. Read-only, no writes to KV or the neural draft.
; Input PROMPT is 0 for space and 1..26 for letters. The result and receipt
; are scratch in the existing editor page, below INSPECT_PAGE and STARTER_OFFSET.
Q_TEXT   = $0500
Q_KIND   = $0527
Q_CARD   = $0528
Q_MASK   = $0529
Q_END    = $0532
Q_TAIL   = $0534
Q_LIMIT  = $0536
Q_BUCKET = $0538
Q_SKIP   = $053a
Q_BITS   = $053c

; Resolve the word at X. On success X advances to the separator or limit.
; Input and output A8, I16. Carry clear means an unknown word.
.proc quick_word
    .a8
    .i16
    rep #$20
    .a16
    lda a:PROMPT,x
    and #255
    dec a
    asl a
    asl a
    asl a
    asl a
    asl a
    sta a:Q_BUCKET
    inx
    cpx a:Q_LIMIT
    beq @single
    lda a:PROMPT,x
    and #255
    beq @single
    clc
    adc a:Q_BUCKET
    sta a:Q_BUCKET
    inx
@single:
    stx a:Q_TAIL
    sep #$20
    .a8
@length:
    cpx a:Q_LIMIT
    beq @directory
    lda a:PROMPT,x
    beq @directory
    inx
    bra @length
@directory:
    stx a:Q_END
    rep #$20
    .a16
    lda a:Q_BUCKET
    asl a
    tay
    lda quick_directory,y
    tay
@record:
    ; Suffix length plus one, suffix, eight card bytes. Zero ends a bucket.
    lda quick_records,y
    and #255
    beq @missing
    clc
    adc #8
    sta a:Q_SKIP
    tya
    clc
    adc a:Q_SKIP
    sta a:Q_SKIP
    lda a:Q_END
    sec
    sbc a:Q_TAIL
    inc a
    sep #$20
    .a8
    cmp quick_records,y
    bne @next
    iny
    ldx a:Q_TAIL
@suffix:
    cpx a:Q_END
    beq @found
    lda a:PROMPT,x
    cmp quick_records,y
    bne @next
    iny
    inx
    bra @suffix
@next:
    rep #$20
    .a16
    ldy a:Q_SKIP
    bra @record
@missing:
    sep #$20
    .a8
    clc
    rts
@found:
    rep #$20
    .a16
    ldx #0
@intersect:
    lda quick_records,y
    and a:Q_MASK,x
    sta a:Q_MASK,x
    iny
    iny
    inx
    inx
    cpx #8
    bne @intersect
    sep #$20
    .a8
    ldx a:Q_END
    sec
    rts
.endproc

.proc quick_search
    .a8
    .i8
    rep #$30
    .a16
    .i16
    lda #$ffff
    sta a:Q_MASK
    sta a:Q_MASK+2
    sta a:Q_MASK+4
    sta a:Q_MASK+6
    lda a:PLEN
    and #255
    sta a:Q_LIMIT
    sep #$20
    .a8
    ldx #0
@scan:
    cpx a:Q_LIMIT
    beq @choose
    lda a:PROMPT,x
    bne @word
    inx
    bra @scan
@word:
    jsr quick_word
    bcs @scan
    ; An unknown term vetoes the entire lookup.
    rep #$20
    .a16
    stz a:Q_MASK
    stz a:Q_MASK+2
    stz a:Q_MASK+4
    stz a:Q_MASK+6
    sep #$30
    .a8
    .i8
    bra @miss
@choose:
    sep #$10
    .i8
    ldx #0
    ldy #0
@octet:
    lda #8
    sta a:Q_BITS
    lda a:Q_MASK,x
@bit:
    iny
    lsr a
    bcc @more
    pha
    lda a:Q_CARD
    bne @ambiguous
    sty a:Q_CARD
    pla
@more:
    dec a:Q_BITS
    bne @bit
    inx
    cpx #8
    bne @octet
    lda a:Q_CARD
    beq @miss
    ; 32-byte records keep the shift cheap. The first 30 tiles are visible.
    rep #$30
    .a16
    .i16
    and #255
    dec a
    asl a
    asl a
    asl a
    asl a
    asl a
    tay
    ldx #0
@copy:
    lda quick_cards,y
    sta a:Q_TEXT,x
    iny
    iny
    inx
    inx
    cpx #30
    bne @copy
    sep #$30
    .a8
    .i8
    lda #3
    rts
@ambiguous:
    pla
    stz a:Q_CARD
@miss:
    lda #4
    rts
.endproc

.proc quick_clear
    .a8
    .i8
    ldx #$3f
@again:
    stz a:Q_TEXT,x
    dex
    bpl @again
    rts
.endproc

.proc quick_reset
    sep #$30
    .a8
    .i8
    jsr quick_clear
    jmp quick_draw
.endproc

.proc quick_run
    .a8
    .i8
    jsr quick_clear
    jsr quick_math
    cmp #0
    bne @show
    jsr quick_search
@show:
    sta a:Q_KIND
    jmp quick_draw
.endproc

.proc quick_draw
    .a8
    .i8
    ldy #30
    lda a:Q_KIND
    beq @label
    ldy #60
    cmp #3
    bcc @label
    ldy #90
    cmp #3
    beq @label
    ldy #120
@label:
    ldx #0
@heading:
    lda quick_labels,y
    sta a:MAP+21*64+2,x
    lda #4
    sta a:MAP+21*64+3,x
    iny
    inx
    inx
    cpx #60
    bne @heading
    lda a:Q_CARD
    beq @content
    ldx #45
@tens:
    cmp #10
    bcc @ones
    sec
    sbc #10
    inx
    bra @tens
@ones:
    stx a:MAP+21*64+32
    clc
    adc #45
    sta a:MAP+21*64+34
@content:
    ldx #0
    ldy #0
@row:
    lda quick_labels,y
    sta a:MAP+19*64+2,x
    lda a:Q_KIND
    beq @help
    cmp #4
    beq @help
    lda a:Q_TEXT,y
    bra @store
@help:
    lda quick_labels+150,y
@store:
    sta a:MAP+23*64+2,x
    lda quick_labels+180,y
    sta a:MAP+25*64+2,x
    iny
    inx
    inx
    cpx #60
    bne @row
    rts
.endproc

; Patched by the checked Rust packer before the ROM checksum.
.byte "TOKENS4SNES-QUICK1",0
quick_labels:    .res 7*30,0
quick_cards:     .res 64*32,0
quick_directory: .res 26*32*2,0
quick_records:   .res 6000,0
