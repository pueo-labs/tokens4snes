; Native 65816 Quill Predictive Pad Keyboard Kit Component (#148).
; 32 KiB SlowROM LoROM ($20) with 8 KiB battery SRAM ($70:0000-$70:1FFF).
; Mode-7 safe: zero writes to $211B-$2120 or $4202/$4203.
;
; Controls (pad only):
;   UP / RIGHT / DOWN / LEFT : Append 4-way letter group (0:A-G, 1:H-M, 2:N-S, 3:T-Z)
;   B / Y / X / A            : Accept top-4 word chip 0 / 1 / 2 / 3 into draft & learn in SRAM
;   L                        : Undo last accepted word cleanly
;   R                        : Toggle exact-letter / chip mode
;   SELECT                   : Forget Me (clears SRAM owner lexicon + commits clean CRC)
;   START                    : Submit draft

.p816
.smart
.include "hw.inc"
.include "ppu_init.inc"

RDNMI        = $4210
HVBJOY       = $4212
JOY1L        = $4218

SRAM_BASE    = $700000 ; 48 B: [magic "QL01"(4B), owner_cnt[32](32B), pad(10B), crc16(2B)]
NUM_WORDS    = 32

; Direct page ($20..$5F, D=$0000)
DP_LAST_PAD  = $20 ; u16
DP_EDGE      = $22 ; u16
DP_TMP0      = $24 ; u16
DP_TMP1      = $26 ; u16
DP_CRC       = $28 ; u16
DP_W_IDX     = $2a ; u8
DP_W_SCORE   = $2b ; u8
DP_CHIP_SEL  = $2c ; u8
DP_BEST_SC   = $30 ; 4 B: top-4 chip scores
DP_BEST_ID   = $34 ; 4 B: top-4 chip word IDs ($FF = empty)

; WRAM state ($0200..$03FF; verified by quill-check)
W_CANARY     = $01b0 ; u16 = $AC35
W_READY      = $0200 ; u8  = 1 when booted
W_SRAM_OK    = $0201 ; u8  = 1 if cold boot restored valid SRAM owner lexicon
W_FILT_LEN   = $0202 ; u8  = 0..3 active D-pad group filter length
W_FILT       = $0203 ; 3 B = active group codes (0..3)
W_PREV_WORD  = $0206 ; u8  = previous accepted word ID ($FF = start of sentence)
W_DRAFT_LEN  = $0207 ; u8  = current draft length (0..63)
W_PREV_DLEN  = $0208 ; u8  = draft length before last accepted word (for L undo)
W_PRESSES    = $0209 ; u8  = total button presses in session
W_UNDO_CNT   = $020a ; u8  = L undo count
W_FORGET_CNT = $020b ; u8  = SELECT forget-me count
W_EXACT_MODE = $020c ; u8  = R exact-letter toggle
W_SUBMIT_CNT = $020d ; u8  = START submit count
W_COMMIT_LEN = $020e ; u8  = committed draft length on START
W_NMI_CNT    = $0210 ; u16
W_SRAM_CRC   = $0212 ; u16 = CRC-16 of SRAM record
W_CHIPS      = $0214 ; 4 B = current top-4 word IDs ($FF = none)
W_CHIP_SC    = $0218 ; 4 B = current top-4 word scores

W_OWNER_CNT  = $0240 ; 32 B = per-word owner personalization boosts (0..120)
W_DRAFT      = $0280 ; 64 B = live uppercase ASCII draft buffer
W_SRAM_BUF   = $0300 ; 48 B = SRAM staging buffer

CANARY_VAL   = $ac35

.segment "CODE"

.proc rti_stub
    rti
.endproc

.proc nmi_handler
    php
    rep #$20
    .a16
    pha
    sep #$20
    .a8
    lda RDNMI
    rep #$20
    .a16
    inc a:W_NMI_CNT
    pla
    plp
    rti
.endproc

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

; CRC-16 CCITT over bank-0 WRAM [X .. X+Y) -> DP_CRC.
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

.proc save_sram
    .a8
    .i16
    ldx #0
@z:
    stz a:W_SRAM_BUF,x
    inx
    cpx #48
    bne @z
    lda #$51                ; 'Q'
    sta a:W_SRAM_BUF+0
    lda #$4c                ; 'L'
    sta a:W_SRAM_BUF+1
    lda #$30                ; '0'
    sta a:W_SRAM_BUF+2
    lda #$31                ; '1'
    sta a:W_SRAM_BUF+3
    ldx #0
@cp_o:
    lda a:W_OWNER_CNT,x
    sta a:W_SRAM_BUF+4,x
    inx
    cpx #NUM_WORDS
    bne @cp_o
    ldx #W_SRAM_BUF
    ldy #46
    jsr crc16_wram
    rep #$20
    .a16
    lda z:DP_CRC
    sta a:W_SRAM_BUF+46
    sta a:W_SRAM_CRC
    sep #$20
    .a8
    ldx #0
@wr:
    lda a:W_SRAM_BUF,x
    sta f:SRAM_BASE,x
    inx
    cpx #48
    bne @wr
    rts
.endproc

.proc load_sram
    .a8
    .i16
    ldx #0
@rd:
    lda f:SRAM_BASE,x
    sta a:W_SRAM_BUF,x
    inx
    cpx #48
    bne @rd
    lda a:W_SRAM_BUF+0
    cmp #$51
    bne @bad
    lda a:W_SRAM_BUF+1
    cmp #$4c
    bne @bad
    lda a:W_SRAM_BUF+2
    cmp #$30
    bne @bad
    lda a:W_SRAM_BUF+3
    cmp #$31
    bne @bad
    ldx #W_SRAM_BUF
    ldy #46
    jsr crc16_wram
    rep #$20
    .a16
    lda z:DP_CRC
    cmp a:W_SRAM_BUF+46
    bne @bad_a16
    sta a:W_SRAM_CRC
    sep #$20
    .a8
    ldx #0
@cp_o:
    lda a:W_SRAM_BUF+4,x
    sta a:W_OWNER_CNT,x
    inx
    cpx #NUM_WORDS
    bne @cp_o
    lda #1
    sta a:W_SRAM_OK
    rts
@bad_a16:
    sep #$20
    .a8
@bad:
    stz a:W_SRAM_OK
    rts
.endproc

; Rank all 32 ROM lexicon words matching active group filter W_FILT[0..W_FILT_LEN]
; using score = base_w + (prev_word == prev_hint ? 32 : 0) + W_OWNER_CNT[w] (capped at 255),
; filling W_CHIPS[0..3] and W_CHIP_SC[0..3] in descending score order (ties: lower word ID).
.proc refresh_chips
    .a8
    .i16
    ldx #0
@init:
    stz a:DP_BEST_SC,x
    lda #$ff
    sta a:DP_BEST_ID,x
    inx
    cpx #4
    bne @init

    stz z:DP_W_IDX
@w_lp:
    lda z:DP_W_IDX
    cmp #NUM_WORDS
    bcc @chk_w
    jmp @copy_out

@chk_w:
    ; Word record offset = DP_W_IDX * 16 in QUILL_LEX
    rep #$20
    .a16
    and #$00ff
    asl
    asl
    asl
    asl
    tax                     ; X = word_id * 16
    sep #$20
    .a8

    ; Check active filter length (0..3) against record bytes +1, +2, +3
    lda a:W_FILT_LEN
    beq @filt_ok
    lda a:QUILL_LEX+1,x
    cmp a:W_FILT+0
    bne @skip_w
    lda a:W_FILT_LEN
    cmp #2
    bcc @filt_ok
    lda a:QUILL_LEX+2,x
    cmp a:W_FILT+1
    bne @skip_w
    lda a:W_FILT_LEN
    cmp #3
    bcc @filt_ok
    lda a:QUILL_LEX+3,x
    cmp a:W_FILT+2
    beq @filt_ok
@skip_w:
    jmp @next_w

@filt_ok:
    ; Compute score = base_w (+4) + bigram_boost (+32 if prev_word == +5) + W_OWNER_CNT[w]
    lda a:QUILL_LEX+4,x
    sta z:DP_W_SCORE
    lda a:QUILL_LEX+5,x
    cmp #$ff
    beq @no_bg
    cmp a:W_PREV_WORD
    bne @no_bg
    lda z:DP_W_SCORE
    clc
    adc #32
    bcc @bg_ok
    lda #255
@bg_ok:
    sta z:DP_W_SCORE
@no_bg:
    lda z:DP_W_IDX
    rep #$20
    .a16
    and #$00ff
    tay
    sep #$20
    .a8
    lda z:DP_W_SCORE
    clc
    adc a:W_OWNER_CNT,y
    bcc @sc_ok
    lda #255
@sc_ok:
    sta z:DP_W_SCORE

    ; Insert (DP_W_SCORE, DP_W_IDX) into sorted top-4 (DP_BEST_SC[0..3], DP_BEST_ID[0..3])
    cmp a:DP_BEST_SC+0
    beq @chk1
    bcc @chk1
    ; Shift 2->3, 1->2, 0->1, insert at 0
    lda a:DP_BEST_SC+2
    sta a:DP_BEST_SC+3
    lda a:DP_BEST_ID+2
    sta a:DP_BEST_ID+3
    lda a:DP_BEST_SC+1
    sta a:DP_BEST_SC+2
    lda a:DP_BEST_ID+1
    sta a:DP_BEST_ID+2
    lda a:DP_BEST_SC+0
    sta a:DP_BEST_SC+1
    lda a:DP_BEST_ID+0
    sta a:DP_BEST_ID+1
    lda z:DP_W_SCORE
    sta a:DP_BEST_SC+0
    lda z:DP_W_IDX
    sta a:DP_BEST_ID+0
    bra @next_w

@chk1:
    lda z:DP_W_SCORE
    cmp a:DP_BEST_SC+1
    beq @chk2
    bcc @chk2
    lda a:DP_BEST_SC+2
    sta a:DP_BEST_SC+3
    lda a:DP_BEST_ID+2
    sta a:DP_BEST_ID+3
    lda a:DP_BEST_SC+1
    sta a:DP_BEST_SC+2
    lda a:DP_BEST_ID+1
    sta a:DP_BEST_ID+2
    lda z:DP_W_SCORE
    sta a:DP_BEST_SC+1
    lda z:DP_W_IDX
    sta a:DP_BEST_ID+1
    bra @next_w

@chk2:
    lda z:DP_W_SCORE
    cmp a:DP_BEST_SC+2
    beq @chk3
    bcc @chk3
    lda a:DP_BEST_SC+2
    sta a:DP_BEST_SC+3
    lda a:DP_BEST_ID+2
    sta a:DP_BEST_ID+3
    lda z:DP_W_SCORE
    sta a:DP_BEST_SC+2
    lda z:DP_W_IDX
    sta a:DP_BEST_ID+2
    bra @next_w

@chk3:
    lda z:DP_W_SCORE
    cmp a:DP_BEST_SC+3
    beq @next_w
    bcc @next_w
    sta a:DP_BEST_SC+3
    lda z:DP_W_IDX
    sta a:DP_BEST_ID+3

@next_w:
    inc z:DP_W_IDX
    jmp @w_lp

@copy_out:
    ldx #0
@cp:
    lda a:DP_BEST_ID,x
    sta a:W_CHIPS,x
    lda a:DP_BEST_SC,x
    sta a:W_CHIP_SC,x
    inx
    cpx #4
    bne @cp
    rts
.endproc

; Accept chip DP_CHIP_SEL (0..3) into W_DRAFT + learn in SRAM owner lexicon!
.proc accept_chip
    .a8
    .i16
    lda z:DP_CHIP_SEL
    rep #$20
    .a16
    and #$00ff
    tax
    sep #$20
    .a8
    lda a:W_CHIPS,x
    cmp #$ff
    bne @valid_chip
    rts

@valid_chip:
    sta z:DP_W_IDX
    ; Save draft length for single-press L undo
    lda a:W_DRAFT_LEN
    sta a:W_PREV_DLEN

    ; Record offset = word_id * 16
    lda z:DP_W_IDX
    rep #$20
    .a16
    and #$00ff
    asl
    asl
    asl
    asl
    tax                     ; X = QUILL_LEX offset
    sep #$20
    .a8
    lda a:QUILL_LEX+0,x     ; word_len
    sta z:DP_TMP0           ; remaining chars
    lda a:W_DRAFT_LEN
    rep #$20
    .a16
    and #$00ff
    tay                     ; Y = draft write cursor
    sep #$20
    .a8

@cp_ch:
    lda z:DP_TMP0
    beq @add_sp
    cpy #63
    bcs @done_str
    lda a:QUILL_LEX+6,x
    sta a:W_DRAFT,y
    inx
    iny
    dec z:DP_TMP0
    bra @cp_ch

@add_sp:
    cpy #63
    bcs @done_str
    lda #$20                ; trailing space
    sta a:W_DRAFT,y
    iny
@done_str:
    tya
    sta a:W_DRAFT_LEN

    ; Update W_PREV_WORD, reset filter, boost SRAM owner lexicon (+16 capped at 120)
    lda z:DP_W_IDX
    sta a:W_PREV_WORD
    stz a:W_FILT_LEN
    rep #$20
    .a16
    and #$00ff
    tax
    sep #$20
    .a8
    lda a:W_OWNER_CNT,x
    clc
    adc #16
    cmp #120
    bcc @cap_ok
    lda #120
@cap_ok:
    sta a:W_OWNER_CNT,x
    jsr save_sram
    jsr refresh_chips
    rts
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
    lda #CANARY_VAL
    sta a:W_CANARY
    sep #$20
    .a8
    lda #$80
    sta INIDISP
    ppu_quiet
    stz NMITIMEN
    stz HDMAEN

    rep #$20
    .a16
    ldx #0
@clr:
    stz a:$0200,x
    inx
    inx
    cpx #$0200
    bne @clr
    sep #$20
    .a8

    lda #$ff
    sta a:W_PREV_WORD
    jsr load_sram
    jsr refresh_chips
    rep #$20
    .a16
    stz z:DP_LAST_PAD
    sep #$20
    .a8
    lda #1
    sta a:W_READY
    lda #$81
    sta NMITIMEN

@main_loop:
    jsr poll_frame
    rep #$20
    .a16
    lda z:DP_EDGE
    bne @has_edge
    sep #$20
    .a8
    jmp @main_loop

@has_edge:
    .a16
    ; UP ($0800)=grp 0, RIGHT ($0100)=grp 1, DOWN ($0400)=grp 2, LEFT ($0200)=grp 3
    bit #$0800
    bne @g0
    bit #$0100
    bne @g1
    bit #$0400
    bne @g2
    bit #$0200
    bne @g3
    ; B ($8000)=chip 0, Y ($4000)=chip 1, X ($0040)=chip 2, A ($0080)=chip 3
    bit #$8000
    bne @c0
    bit #$4000
    bne @c1
    bit #$0040
    bne @c2
    bit #$0080
    bne @c3
    ; L ($0020)=undo, R ($0010)=exact mode, SELECT ($2000)=forget me, START ($1000)=submit
    bit #$0020
    beq @chk_r
    jmp @do_undo
@chk_r:
    bit #$0010
    beq @chk_sel
    jmp @do_exact
@chk_sel:
    bit #$2000
    beq @chk_st
    jmp @do_forget
@chk_st:
    bit #$1000
    beq @no_btn
    jmp @do_submit
@no_btn:
    sep #$20
    .a8
    jmp @main_loop

@g0:
    sep #$20
    .a8
    lda #0
    bra @push_grp
@g1:
    sep #$20
    .a8
    lda #1
    bra @push_grp
@g2:
    sep #$20
    .a8
    lda #2
    bra @push_grp
@g3:
    sep #$20
    .a8
    lda #3
@push_grp:
    inc a:W_PRESSES
    ldx #0
    pha
    lda a:W_FILT_LEN
    cmp #3
    bcs @grp_full
    rep #$20
    .a16
    and #$00ff
    tax
    sep #$20
    .a8
    pla
    sta a:W_FILT,x
    inc a:W_FILT_LEN
    jsr refresh_chips
    jmp @main_loop
@grp_full:
    pla
    jmp @main_loop

@c0:
    sep #$20
    .a8
    lda #0
    bra @do_chip
@c1:
    sep #$20
    .a8
    lda #1
    bra @do_chip
@c2:
    sep #$20
    .a8
    lda #2
    bra @do_chip
@c3:
    sep #$20
    .a8
    lda #3
@do_chip:
    inc a:W_PRESSES
    sta z:DP_CHIP_SEL
    jsr accept_chip
    jmp @main_loop

@do_undo:
    sep #$20
    .a8
    inc a:W_PRESSES
    inc a:W_UNDO_CNT
    lda a:W_PREV_DLEN
    sta a:W_DRAFT_LEN
    stz a:W_FILT_LEN
    jsr refresh_chips
    jmp @main_loop

@do_exact:
    sep #$20
    .a8
    inc a:W_PRESSES
    lda a:W_EXACT_MODE
    eor #1
    sta a:W_EXACT_MODE
    jmp @main_loop

@do_forget:
    sep #$20
    .a8
    inc a:W_PRESSES
    inc a:W_FORGET_CNT
    ldx #0
@zf:
    stz a:W_OWNER_CNT,x
    inx
    cpx #NUM_WORDS
    bne @zf
    stz a:W_FILT_LEN
    jsr save_sram
    jsr refresh_chips
    jmp @main_loop

@do_submit:
    sep #$20
    .a8
    inc a:W_PRESSES
    inc a:W_SUBMIT_CNT
    lda a:W_DRAFT_LEN
    sta a:W_COMMIT_LEN
    jmp @main_loop
.endproc

; 32 x 16 B ROM word lexicon patched by Rust quill.rs:
;   [len(u8), grp0, grp1, grp2, base_w, prev_hint, ascii[10]]
QUILL_LEX:
    .byte "T4S-QUILL-LEXICON",0
    .res 512 - 18

.segment "HEADER"
    .byte "T4S QUILL PAD KIT    "
    .byte $20, $02, $05, $03, $01, $00, $00
    .word 0, 0

.segment "VECTORS"
    .word 0, 0, rti_stub, rti_stub, rti_stub, nmi_handler, 0, rti_stub
    .word 0, 0, rti_stub, 0, rti_stub, nmi_handler, reset, rti_stub
