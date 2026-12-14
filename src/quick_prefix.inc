; Same layer addresses as rom_prefix.inc. This short prefix is transposed
; at pack time, so there is one contiguous DMA per layer. The live encoder
; owns the prompt. A mismatch or a short prompt costs a cold prefill.
.proc quick_restore
    .a16
    .i16
    phb
    phk
    plb
    lda quick_count
    beq @cold
    cmp #8
    bcs @cold
    cmp a:$1f4e
    bcs @cold
    asl a
    tax
@key:
    dex
    dex
    lda f:DRAFT_IDS,x
    cmp quick_key,x
    bne @cold
    cpx #0
    bne @key
    ; DMA channel zero advances the ROM source across the five layers.
    sep #$20
    .a8
    stz a:$4300
    lda #$80
    sta a:$4301
    lda #$0e
    sta a:$4304
    ldy #quick_kv
    sty a:$4302
@layer:
    rep #$20
    .a16
    lda targets,x
    sta a:$2181
    lda quick_stride
    sta a:$4305
    sep #$20
    .a8
    lda banks,x
    sta a:$2183
    lda #1
    sta a:$420b
    inx
    inx
    cpx #10
    bne @layer
    rep #$20
    .a16
    lda quick_count
    plb
    rtl
@cold:
    lda #0
    plb
    rtl
targets: .word $4000,$8400,$0000,$4400,$8800
banks: .word 0,0,1,1,1
.endproc

.byte "TOKENS4SNES-QUICK-KV",0
quick_count:  .word 0
quick_stride: .word 0
quick_key:    .res 7*2,0
quick_kv:     .res 7*340,0
