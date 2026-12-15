; Bank-15 callbacks shared with the five native inference banks.
LIVE_FINISHED = $7e3520
LIVE_PAIR = $7e3522
LIVE_END = $7e3524
LIVE_STACK = $7e3528
LIVE_IDS = $7e352a
LIVE_PROMPT = $7e3540
LIVE_GAME = $7e3580
RADIO_FONT_WORD = $4000

.proc setup_radio
    .a16
    .i16
    lda #0
    sta f:LIVE_FINISHED
    sep #$20
    .a8
    lda #$80
    sta VMAIN
    ldx #RADIO_FONT_WORD
    stx VMADD
    ldx #0
@font:
    lda font,x
    sta VMDATAL
    lda font+1,x
    sta VMDATAL+1
    inx
    inx
    cpx #27*32
    bne @font
    ldx #$2400
    stx VMADD
    ldx #1024
@blank:
    stz VMDATAL
    stz VMDATAL+1
    dex
    bne @blank
    stz VMAIN
    rep #$20
    .a16
    rts
.endproc

; Install the waiting card in a Mode 1 map independent of the orbital chart.
; The inference kernel owns M7A/B throughout its exclusive interval, so the
; chart cannot stay on screen. The card keeps the heading and the flight
; result in view while the radio listens.
.proc waiting
    .a16
    sep #$20
    .a8
    vblank_edge
    lda #$80
    sta INIDISP
    stz HDMAEN
    lda #1
    sta BGMODE
    sta a:VIDEO_MODE
    lda #$24
    sta BG1SC
    lda #4
    sta BG12NBA
    lda #$80
    sta VMAIN
    stz BG1HOFS
    stz BG1HOFS
    lda #$ff
    sta BG1VOFS
    stz BG1VOFS
    ldy #$2400+2*32+2
    ldx #card_title
    jsr card_line
    ldy #$2400+4*32+2
    ldx #card_watch
    jsr card_line
    rep #$20
    .a16
    lda a:SAVES
    asl
    tax
    lda card_results,x
    tax
    sep #$20
    .a8
    ldy #$2400+9*32+2
    jsr card_line
    ldy #$2400+12*32+2
    ldx #working
    jsr card_line
    ldy #$2400+14*32+2
    ldx #card_hold
    jsr card_line
    show_in_vblank 15
    rep #$20
    .a16
    rts
.endproc

; Y is the card's VRAM word address. X is a zero-terminated caption.
.proc card_line
    .a8
    sty VMADD
@write:
    lda a:0,x
    beq @done
    inx
    cmp #32
    bne :+
    lda #64
:
    sec
    sbc #64
    sta VMDATAL
    stz VMDATAL+1
    bra @write
@done:
    rts
.endproc

.proc comet_request
    .a16
    lda #0
    jsr tone
    stz a:BEEP
    stz a:CADENCE
    jsr waiting
    lda #0
    sta f:LIVE_FINISHED
    sta f:LIVE_IDS
    sta f:LIVE_IDS+2
    ldx #0
    lda a:MISSES
    beq :+
    ldx #34
:
    txa
    sta f:LIVE_PAIR
    lda prompts,x
    sta a:$1f4e
    inc a
    sta f:LIVE_END
    ldy #0
@prompt:
    lda prompts+2,x
    phx
    tyx
    sta f:LIVE_PROMPT,x
    plx
    inx
    inx
    iny
    iny
    cpy #32
    bne @prompt
    ldx #0
@snapshot:
    lda a:PHASE,x
    sta f:LIVE_GAME,x
    inx
    inx
    cpx #COMET_LAST+2-PHASE
    bne @snapshot
    tsc
    sta f:LIVE_STACK
    stz a:$1f46
    stz a:$1f4a
    stz a:$0004
    lda #1
    sta a:$1f48
    lda #$ffff
    sta a:$1f4c
    lda #$0080
    sta f:$7e3204
    lda #$2100
    tcd
    phk
    plb
    sep #$20
    .a8
    lda #$81
    sta NMITIMEN
    jml f:$808000
.endproc

.include "scene_live_choose.inc"

comet_cancel:
    rep #$30
    .a16
    .i16
    lda #0
    sta f:LIVE_IDS
    sta f:LIVE_IDS+2
    lda #3
    bra comet_restore
comet_done:
    rep #$30
    .a16
    .i16
    lda #2
comet_restore:
    sta f:LIVE_FINISHED
    ; The inference banks may leave any data bank. NMITIMEN is an absolute
    ; store, so restore the program bank before touching it.
    phk
    plb
    sep #$20
    .a8
    lda #1
    sta NMITIMEN
    lda f:$7e3205
    beq :+
    rep #$20
    .a16
    lda #0
    sta f:LIVE_IDS
    sta f:LIVE_IDS+2
    lda #3
    sta f:LIVE_FINISHED
    sep #$20
    .a8
:
    vblank_edge
    lda #$80
    sta INIDISP
    rep #$30
    .a16
    .i16
    lda f:LIVE_STACK
    tcs
    lda #0
    tcd
    ldx #0
@restore:
    lda f:LIVE_GAME,x
    sta a:PHASE,x
    inx
    inx
    cpx #COMET_LAST+2-PHASE
    bne @restore
    lda #$ffff
    sta a:LAST_PAD
    sep #$20
    .a8
    lda #7
    sta BGMODE
    sta a:VIDEO_MODE
    ; A word MAC can touch M7SEL as well as the signed coefficients.
    stz M7SEL
    ; Mode 1 used a nine-bit -1 vertical scroll. Mode 7 sign-extends 13 bits.
    stz BG1HOFS
    stz BG1HOFS
    lda #$ff
    sta BG1VOFS
    sta BG1VOFS
    stz VMAIN
    stz M7B
    stz M7B
    stz M7C
    stz M7C
    jsr normal_scale
    rep #$20
    .a16
    jsr paint
    lda #25*128+2
    sta VMADD
    lda f:LIVE_FINISHED
    cmp #2
    beq @line
    ldx #cancelled
    bra @show
@line:
    ldy #0
    lda f:LIVE_IDS
    cmp live_vocab
    beq :+
    iny
    iny
    iny
    iny
:
    lda f:LIVE_IDS+2
    cmp live_vocab+4
    beq :+
    iny
    iny
:
    lda replies,y
    tax
@show:
    jsr chart_line
    sep #$20
    .a8
    show_in_vblank 15
    rep #$20
    .a16
    rts

radio_hint: .asciiz "A RETRY   X RADIO SIGN OFF"
working: .asciiz "RADIO LISTENING   B CANCEL"
card_title: .asciiz "SUPER COMET DISPATCH"
card_watch: .asciiz "NIGHT WATCH"
card_hold: .asciiz "STAY ON THE LINE"
card_results: .word none_safe,one_safe,two_safe,all_safe,four_safe,five_safe,six_safe
none_safe: .asciiz "NONE OF THREE SAVED"
one_safe: .asciiz "ONE OF THREE SAVED"
two_safe: .asciiz "TWO OF THREE SAVED"
all_safe: .asciiz "ALL THREE COMETS SAFE"
four_safe: .asciiz "FOUR OF SIX SAVED"
five_safe: .asciiz "FIVE OF SIX SAVED"
six_safe: .asciiz "ALL SIX CONVOYS SAFE"
cancelled: .asciiz "RADIO STOPPED   A RETRY"
replies: .word i_saw,i_had,we_saw,we_had
i_saw: .asciiz "RADIO   I SAW THE SIGNAL"
i_had: .asciiz "RADIO   I HAD THE SIGNAL"
we_saw: .asciiz "RADIO   WE SAW THE SIGNAL"
we_had: .asciiz "RADIO   WE HAD THE SIGNAL"
.byte "COMET-LIVE-PROMPTS",0
prompts: .res 68
live_vocab: .res 8
font: .res 27*32
