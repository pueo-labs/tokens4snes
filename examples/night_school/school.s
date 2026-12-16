; Night School (#163): evening-class kana tutor with Leitner 5-box SRAM schedule,
; per-student confusion table, card-slot-only authored hints, and two-copy SRAM safety.
; Builds cleanly on BOTH:
;   - 4 MiB FastROM HiROM ($31, cfg/hirom4m.cfg): cold archive sig at $C3:0000
;   - 6 MiB FastROM ExHiROM ($35, D24, cfg/exhirom6m.cfg, -D SCHOOL_EXHIROM):
;     hot code/font/deck in lower FastROM ($80/$C1/$C2), cold archive at $41:0000.
;
; Aesthetic: blackboard green-grey ($1124), chalk ($77BD), brass bell ($1EFE). Mode-7 safe.
; Controls (pad only):
;   B / Y / X / A : Answer current due kana card (choice 0..3)
;   START         : Complete lesson day (+1) & commit atomic two-copy SRAM ($B0:6000/$B0:7000)

.p816
.smart
.include "hw.inc"
.include "ppu_init.inc"

RDNMI         = $4210
HVBJOY        = $4212
JOY1L         = $4218
MDMAEN        = $420b

FONT_BANK     = $c1
DECK_BASE     = $c20000      ; 16 x 8 B kana cards: [correct_choice, timing_ticks, hint_id, ...]
SRAM_PAGE_A   = $b06000      ; 64 B atomic Leitner schedule Page A
SRAM_PAGE_B   = $b07000      ; 64 B atomic Leitner schedule Page B

CANARY_VAL    = $ac35
COMMIT_MAGIC  = $cafe
NUM_CARDS     = 16

; Direct page ($20..$4F)
DP_LAST_PAD   = $20 ; u16
DP_EDGE       = $22 ; u16
DP_TMP0       = $24 ; u16
DP_PAL_ATTR   = $28 ; u16
DP_CRC        = $2a ; u16
DP_CHOICE     = $2c ; u8
DP_A_OK       = $2d ; u8
DP_B_OK       = $2e ; u8
DP_A_EP       = $30 ; u16
DP_B_EP       = $32 ; u16

; WRAM state ($0200..$037F; verified by school-check)
W_CANARY      = $01b0 ; u16 = $AC35
W_READY       = $0200 ; u8  = 1
W_BOARD_KIND  = $0201 ; u8  = 4 or 6
W_COLD_SIG    = $0202 ; u16 = $4e53 ("NS")
W_DAY         = $0204 ; u8  = lesson day counter (starts at 1)
W_CUR_CARD    = $0205 ; u8  = current card index 0..15
W_CORRECT_CNT = $0206 ; u8
W_MISS_CNT    = $0207 ; u8
W_HINT_OPEN   = $0208 ; u8  = 1 when authored card-slot hint shown after a miss
W_HINT_CARD   = $0209 ; u8  = card_id backing the hint
W_MODEL_ON    = $020a ; u8  = 0 (MODEL OFF authored hints default)
W_SRAM_OK     = $020b ; u8  = 1 if cold boot restored valid two-copy schedule
W_GEN_EPOCH   = $020c ; u16
W_SCHED_CRC   = $020e ; u16 = CRC-16 of 48 B schedule [box[16], due[16], conf[16]]
W_HUD_DIRTY   = $0210 ; u8
W_NMI_CNT     = $0212 ; u16

W_BOX         = $0240 ; 16 B Leitner box per card (0..4)
W_DUE_DAY     = $0250 ; 16 B next due day per card
W_CONFUSION   = $0260 ; 16 B per-card miss/confusion count (0..255)
W_SRAM_BUF    = $0280 ; 64 B atomic staging buffer
W_BG3_MAP     = $1000 ; 2 KiB BG3 tilemap mirror

.segment "CODE"

.proc rti_stub
    rti
.endproc

.proc nmi_handler
    php
    rep #$20
    .a16
    pha
    phb
    sep #$20
    .a8
    lda #$00
    pha
    plb
    lda RDNMI
    rep #$20
    .a16
    inc a:W_NMI_CNT
    plb
    pla
    plp
    rti
.endproc

.proc reset
    .a8
    .i8
    sei
    clc
    xce
    cld
    rep #$30
    .a16
    .i16
    ldx #$01ff
    txs
    lda #0
    tcd
    sep #$20
    .a8
    lda #$01
    sta $420d
    lda #$80
    sta INIDISP
    ppu_quiet
    stz NMITIMEN
    stz HDMAEN
.ifdef SCHOOL_EXHIROM
    jml f:fast_entry
.else
    jml f:fast_entry + $800000
.endif
.endproc

marker_str:
    .byte "TOKENS4SNES-NIGHT-SCHOOL",0

.ifdef SCHOOL_EXHIROM
.segment "FASTCODE"
.endif

.proc poll_frame
    .a8
    .i16
    rep #$20
    .a16
    lda a:W_NMI_CNT
@wait:
    cmp a:W_NMI_CNT
    beq @wait
    sep #$20
    .a8
@jb:
    lda HVBJOY
    and #$01
    bne @jb
    rep #$20
    .a16
    lda z:DP_LAST_PAD
    eor #$ffff
    and JOY1L
    sta z:DP_EDGE
    lda JOY1L
    sta z:DP_LAST_PAD
    sep #$20
    .a8
    rts
.endproc

.proc crc16_wram
    .a8
    .i16
    rep #$20
    .a16
    lda #$ffff
    sta z:DP_CRC
    sep #$20
    .a8
@byte:
    cpy #0
    beq @done
    lda a:0,x
    eor z:DP_CRC+1
    sta z:DP_CRC+1
    phx
    ldx #8
@bit:
    rep #$20
    .a16
    lda z:DP_CRC
    asl a
    bcc @nx
    eor #$1021
@nx:
    sta z:DP_CRC
    sep #$20
    .a8
    dex
    bne @bit
    plx
    inx
    dey
    bra @byte
@done:
    rts
.endproc

.proc update_sched_crc
    .a8
    .i16
    ldx #W_BOX
    ldy #48
    jsr crc16_wram
    rep #$20
    .a16
    lda z:DP_CRC
    sta a:W_SCHED_CRC
    sep #$20
    .a8
    rts
.endproc

; Atomic two-copy SRAM save (64 B: "NS01", epoch(2), day(1), cur(1), pad(4), sched(48), crc(2), $CAFE(2))
.proc save_sram
    .a8
    .i16
    rep #$20
    .a16
    inc a:W_GEN_EPOCH
    sep #$20
    .a8
    ldx #0
@z:
    stz a:W_SRAM_BUF,x
    inx
    cpx #64
    bne @z
    lda #$4e                ; 'N'
    sta a:W_SRAM_BUF+0
    lda #$53                ; 'S'
    sta a:W_SRAM_BUF+1
    lda #$30                ; '0'
    sta a:W_SRAM_BUF+2
    lda #$31                ; '1'
    sta a:W_SRAM_BUF+3
    rep #$20
    .a16
    lda a:W_GEN_EPOCH
    sta a:W_SRAM_BUF+4
    sep #$20
    .a8
    lda a:W_DAY
    sta a:W_SRAM_BUF+6
    lda a:W_CUR_CARD
    sta a:W_SRAM_BUF+7
    ldx #0
@cp:
    lda a:W_BOX,x
    sta a:W_SRAM_BUF+12,x
    inx
    cpx #48
    bne @cp
    ldx #W_SRAM_BUF
    ldy #60
    jsr crc16_wram
    rep #$20
    .a16
    lda z:DP_CRC
    sta a:W_SRAM_BUF+60
    lda #COMMIT_MAGIC
    sta a:W_SRAM_BUF+62
    sep #$20
    .a8

    lda a:W_GEN_EPOCH
    and #1
    beq @wb
    lda #0
    sta f:SRAM_PAGE_A+62
    sta f:SRAM_PAGE_A+63
    ldx #0
@wa_lp:
    lda a:W_SRAM_BUF,x
    sta f:SRAM_PAGE_A,x
    inx
    cpx #62
    bne @wa_lp
    lda a:W_SRAM_BUF+62
    sta f:SRAM_PAGE_A+62
    lda a:W_SRAM_BUF+63
    sta f:SRAM_PAGE_A+63
    rts
@wb:
    lda #0
    sta f:SRAM_PAGE_B+62
    sta f:SRAM_PAGE_B+63
    ldx #0
@wb_lp:
    lda a:W_SRAM_BUF,x
    sta f:SRAM_PAGE_B,x
    inx
    cpx #62
    bne @wb_lp
    lda a:W_SRAM_BUF+62
    sta f:SRAM_PAGE_B+62
    lda a:W_SRAM_BUF+63
    sta f:SRAM_PAGE_B+63
    rts
.endproc

.proc validate_buf
    .a8
    .i16
    lda a:W_SRAM_BUF+0
    cmp #$4e
    bne @no
    lda a:W_SRAM_BUF+1
    cmp #$53
    bne @no
    lda a:W_SRAM_BUF+2
    cmp #$30
    bne @no
    lda a:W_SRAM_BUF+3
    cmp #$31
    bne @no
    rep #$20
    .a16
    lda a:W_SRAM_BUF+62
    cmp #COMMIT_MAGIC
    bne @no16
    sep #$20
    .a8
    ldx #W_SRAM_BUF
    ldy #60
    jsr crc16_wram
    rep #$20
    .a16
    lda z:DP_CRC
    cmp a:W_SRAM_BUF+60
    bne @no16
    sep #$20
    .a8
    sec
    rts
@no16:
    sep #$20
    .a8
@no:
    clc
    rts
.endproc

.proc load_sram
    .a8
    .i16
    stz z:DP_A_OK
    stz z:DP_B_OK
    ldx #0
@ra:
    lda f:SRAM_PAGE_A,x
    sta a:W_SRAM_BUF,x
    inx
    cpx #64
    bne @ra
    jsr validate_buf
    bcc @cb
    lda #1
    sta z:DP_A_OK
    rep #$20
    .a16
    lda a:W_SRAM_BUF+4
    sta z:DP_A_EP
    sep #$20
    .a8
@cb:
    ldx #0
@rb:
    lda f:SRAM_PAGE_B,x
    sta a:W_SRAM_BUF,x
    inx
    cpx #64
    bne @rb
    jsr validate_buf
    bcc @pk
    lda #1
    sta z:DP_B_OK
    rep #$20
    .a16
    lda a:W_SRAM_BUF+4
    sta z:DP_B_EP
    sep #$20
    .a8
@pk:
    lda z:DP_A_OK
    ora z:DP_B_OK
    bne @ok
    stz a:W_SRAM_OK
    rts
@ok:
    lda z:DP_B_OK
    beq @la
    lda z:DP_A_OK
    beq @ap
    rep #$20
    .a16
    lda z:DP_B_EP
    cmp z:DP_A_EP
    sep #$20
    .a8
    bcs @ap
@la:
    ldx #0
@ra2:
    lda f:SRAM_PAGE_A,x
    sta a:W_SRAM_BUF,x
    inx
    cpx #64
    bne @ra2
@ap:
    rep #$20
    .a16
    lda a:W_SRAM_BUF+4
    sta a:W_GEN_EPOCH
    sep #$20
    .a8
    lda a:W_SRAM_BUF+6
    sta a:W_DAY
    lda a:W_SRAM_BUF+7
    and #$0f
    sta a:W_CUR_CARD
    ldx #0
@cp:
    lda a:W_SRAM_BUF+12,x
    sta a:W_BOX,x
    inx
    cpx #48
    bne @cp
    lda #1
    sta a:W_SRAM_OK
    jsr update_sched_crc
    rts
.endproc

; Answer current card W_CUR_CARD with DP_CHOICE (0..3) and update Leitner schedule!
.proc handle_answer
    .a8
    .i16
    ; Fetch correct_choice from DECK_BASE + card * 8 (using long,X!)
    lda a:W_CUR_CARD
    rep #$20
    .a16
    and #$000f
    asl
    asl
    asl
    tax
    sep #$20
    .a8
    lda f:DECK_BASE+0,x     ; correct_choice (0..3)
    pha
    lda a:W_CUR_CARD
    rep #$20
    .a16
    and #$000f
    tax                     ; X = card index 0..15
    sep #$20
    .a8
    pla
    cmp z:DP_CHOICE
    bne @wrong

    ; RIGHT: box = min(4, box + 1), due_day = W_DAY + (1 << box)
    inc a:W_CORRECT_CNT
    stz a:W_HINT_OPEN
    lda a:W_BOX,x
    cmp #4
    bcs @box_ok
    inc a
    sta a:W_BOX,x
@box_ok:
    ; interval = LEITNER_INTERVAL[box]
    phx
    rep #$20
    .a16
    and #$0007
    tax
    sep #$20
    .a8
    lda f:LEITNER_INT,x
    plx
    clc
    adc a:W_DAY
    sta a:W_DUE_DAY,x
    bra @adv

@wrong:
    ; WRONG: box = 0, due_day = W_DAY + 1, confusion += 1, open card-slot hint!
    inc a:W_MISS_CNT
    stz a:W_BOX,x
    lda a:W_DAY
    inc a
    sta a:W_DUE_DAY,x
    lda a:W_CONFUSION,x
    inc a
    beq @c_sat
    sta a:W_CONFUSION,x
@c_sat:
    lda #1
    sta a:W_HINT_OPEN
    lda a:W_CUR_CARD
    sta a:W_HINT_CARD

@adv:
    lda a:W_CUR_CARD
    inc a
    and #$0f
    sta a:W_CUR_CARD
    jsr update_sched_crc
    rts
.endproc

LEITNER_INT:
    .byte 1, 2, 4, 8, 16

.proc fast_entry
    .a8
    .i16
    lda #$80
    pha
    plb
    rep #$20
    .a16
    lda #CANARY_VAL
    sta a:W_CANARY
    ldx #0
@clr:
    stz a:$0200,x
    inx
    inx
    cpx #$0100
    bne @clr
    sep #$20
    .a8

.ifdef SCHOOL_EXHIROM
    lda #6
    sta a:W_BOARD_KIND
    rep #$20
    .a16
    lda f:$410000
    sta a:W_COLD_SIG
.else
    lda #4
    sta a:W_BOARD_KIND
    rep #$20
    .a16
    lda f:$c30000
    sta a:W_COLD_SIG
.endif
    sep #$20
    .a8

    lda #1
    sta a:W_DAY
    ldx #0
@init_due:
    sta a:W_DUE_DAY,x
    inx
    cpx #NUM_CARDS
    bne @init_due
    jsr update_sched_crc
    jsr load_sram

    ; Period blackboard palette: Green-Grey ($1124), Chalk ($77BD), Brass Bell ($1EFE)
    stz CGADD
    lda #$24
    sta CGDATA
    lda #$11
    sta CGDATA
    lda #$bd
    sta CGDATA
    lda #$77
    sta CGDATA
    lda #$fe
    sta CGDATA
    lda #$1e
    sta CGDATA

    stz BGMODE
    stz TM
    stz TS
    rep #$20
    .a16
    stz z:DP_LAST_PAD
    sep #$20
    .a8
    lda #$0f
    sta INIDISP
    lda #1
    sta a:W_READY
    lda #$81
    sta NMITIMEN

@main_loop:
    jsr poll_frame
    rep #$20
    .a16
    lda z:DP_EDGE
    bne @has_btn
    sep #$20
    .a8
    jmp @main_loop

@has_btn:
    .a16
    bit #$1000              ; START: end lesson day & commit two-copy SRAM
    bne @b_st
    bit #$8000              ; B=0
    bne @c0
    bit #$4000              ; Y=1
    bne @c1
    bit #$0040              ; X=2
    bne @c2
    bit #$0080              ; A=3
    bne @c3
    sep #$20
    .a8
    jmp @main_loop

@b_st:
    sep #$20
    .a8
    inc a:W_DAY
    jsr save_sram
    jmp @main_loop
@c0:
    sep #$20
    .a8
    lda #0
    bra @ans
@c1:
    sep #$20
    .a8
    lda #1
    bra @ans
@c2:
    sep #$20
    .a8
    lda #2
    bra @ans
@c3:
    sep #$20
    .a8
    lda #3
@ans:
    sta z:DP_CHOICE
    jsr handle_answer
    jmp @main_loop
.endproc

.segment "HEADER"
.ifdef SCHOOL_EXHIROM
    .byte "NIGHT SCHOOL 6M EX   "
    .byte $35, $02, $0d, $05, $01, $00, $00
.else
    .byte "NIGHT SCHOOL 4M HI   "
    .byte $31, $02, $0c, $05, $01, $00, $00
.endif
    .word 0, 0

.segment "VECTORS"
    .word 0, 0, rti_stub, rti_stub, rti_stub, nmi_handler, 0, rti_stub
    .word 0, 0, rti_stub, 0, rti_stub, nmi_handler, reset, rti_stub

.ifdef SCHOOL_EXHIROM
.segment "FASTHEADER"
    .byte "NIGHT SCHOOL 6M EX   "
    .byte $35, $02, $0d, $05, $01, $00, $00
    .word 0, 0

.segment "FASTVECTORS"
    .word 0, 0, rti_stub, rti_stub, rti_stub, nmi_handler, 0, rti_stub
    .word 0, 0, rti_stub, 0, rti_stub, nmi_handler, reset, rti_stub
.endif
