; Native 65816 Offline ROM Fact-Card Impact-Ordered BM25 Lookup & Fact Guard (#146).
; 256 KiB SlowROM LoROM ($20), 100% Mode-7 safe (zero $211B-$2120 / $4202/$4203 writes).
;
; Bank 1 ($01:8000, SOUND1): packed 128-card impact-ordered BM25 index + Fact Guard:
;   $8000..$8007 : magic "T4SFC01\0"
;   $8008..$8009 : num_cards (u16 <= 128)
;   $800a..$800b : num_queries (u16 <= 16)
;   $800c..$800d : min_score (u16 abstention floor)
;   $800e..$800f : min_margin (u16 top-2 margin floor for homonym/ambiguous abstention)
;   $8010..$900f : TERM_DIR[512] (8 B each, open-addressed DJB16):
;                    +0..+1 term_hash (u16, 0 = empty)
;                    +2..+3 post_off  (u16 offset from $8000)
;                    +4     post_cnt  (u8)
;                    +5..+7 pad
;   $9010..$920f : FACT_GUARD[128] (4 B each: [subj_hash(u16), val_hash(u16)])
;   $9210..      : POSTINGS ([card_id(u8), impact(u8)] sorted descending by impact)
;
; Bank 2 ($02:8000, SOUND2): 16 x 32 B query vectors:
;   +0..+1  : term_cnt (u16, 0..=6)
;   +2..+13 : term_hashes[6] (6 x u16 DJB16 non-zero hashes)
;   +16..+17: claim_subj_hash (u16)
;   +18..+19: claim_val_hash (u16)

.p816
.smart
.include "hw.inc"
.include "ppu_init.inc"

FC_NUM_CARDS = $8008
FC_NUM_Q     = $800a
FC_MIN_SCORE = $800c
FC_MIN_MARG  = $800e
FC_TERM_DIR  = $8010
FC_GUARD     = $9010

MODEL_BANK   = $01

; Direct page ($20..$4F)
DP_Q_IDX     = $20 ; u16
DP_Q_OFF     = $22 ; u16
DP_T_CNT     = $24 ; u16
DP_T_IX      = $26 ; u16
DP_POST_OFF  = $28 ; u16
DP_POST_CNT  = $2a ; u16
DP_BEST_ID   = $2c ; u16
DP_BEST_SC   = $2e ; u16
DP_SEC_SC    = $30 ; u16
DP_ABSTAIN   = $32 ; u8
DP_CHECKED   = $33 ; u8
DP_MARGIN    = $34 ; u16
DP_TMP0      = $36 ; u16
DP_THASH     = $38 ; u16
DP_SLOT      = $3a ; u16

W_CANARY     = $01b0 ; u16 = $AC35
W_DONE       = $0200 ; u8  = 1 when finished
W_NUM_CARDS  = $0202 ; u16
W_NUM_Q      = $0204 ; u16
W_MIN_SCORE  = $0206 ; u16
W_MIN_MARG   = $0208 ; u16

; Outputs ($0300..$037F): 16 x 8 B = [abstain(u8), best_id(u8), checked(u8), 0, best_sc(u16), margin(u16)]
W_OUT        = $0300
; Per-card accumulator array ($0400..$04FF): 128 x u16
W_SCORES     = $0400

CANARY_VAL   = $ac35

.segment "CODE"

.proc rti_stub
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

    lda #CANARY_VAL
    sta a:W_CANARY
    sep #$20
    .a8
    lda #$80
    sta INIDISP
    ppu_quiet
    stz NMITIMEN
    stz HDMAEN

    lda #MODEL_BANK
    pha
    plb

    rep #$20
    .a16
    ldx #0
@clr:
    stz a:$0200,x
    inx
    inx
    cpx #$0300
    bne @clr

    lda a:FC_NUM_CARDS
    sta a:W_NUM_CARDS
    lda a:FC_NUM_Q
    sta a:W_NUM_Q
    lda a:FC_MIN_SCORE
    sta a:W_MIN_SCORE
    lda a:FC_MIN_MARG
    sta a:W_MIN_MARG

    stz z:DP_Q_IDX
@q_lp:
    lda z:DP_Q_IDX
    cmp a:W_NUM_Q
    bcc @do_q
    jmp @all_done

@do_q:
    ; Q offset = q_idx * 32
    asl
    asl
    asl
    asl
    asl
    sta z:DP_Q_OFF

    ; Clear 128 x u16 card scores ($0400..$04FF)
    ldx #0
@clr_sc:
    stz a:W_SCORES,x
    inx
    inx
    cpx #256
    bne @clr_sc

    ; Read term_cnt from $02:(8000 + DP_Q_OFF)
    ldx z:DP_Q_OFF
    lda f:$028000,x
    sta z:DP_T_CNT
    stz z:DP_T_IX

@term_lp:
    lda z:DP_T_IX
    cmp z:DP_T_CNT
    bcc @do_term
    jmp @score_done

@do_term:
    ; Fetch term_hash = $02:(8002 + DP_Q_OFF + DP_T_IX * 2)
    asl
    clc
    adc z:DP_Q_OFF
    tax
    lda f:$028002,x
    beq @term_nx
    sta z:DP_THASH

    ; Initial open-addressing slot = (h ^ (h >> 8)) & $01FF
    xba
    and #$00ff
    eor z:DP_THASH
    and #$01ff
    sta z:DP_SLOT

@probe_lp:
    lda z:DP_SLOT
    asl
    asl
    asl
    tax                     ; X = slot * 8
    lda a:FC_TERM_DIR+0,x
    beq @term_nx            ; empty slot -> term not in index
    cmp z:DP_THASH
    beq @found_term
    lda z:DP_SLOT
    inc a
    and #$01ff
    sta z:DP_SLOT
    bra @probe_lp

@found_term:
    lda a:FC_TERM_DIR+2,x   ; post_off from $8000
    clc
    adc #$8000
    sta z:DP_POST_OFF
    lda a:FC_TERM_DIR+4,x
    and #$00ff
    sta z:DP_POST_CNT
    beq @term_nx

    ; Walk postings: [card_id(u8), impact(u8)]
    ldy z:DP_POST_OFF
@post_lp:
    lda a:0,y               ; low byte = card_id, high byte = impact
    pha
    and #$007f
    asl a
    tax                     ; X = card_id * 2
    pla
    xba
    and #$00ff              ; A = impact (0..255)
    clc
    adc a:W_SCORES,x
    sta a:W_SCORES,x
    iny
    iny
    dec z:DP_POST_CNT
    bne @post_lp

@term_nx:
    inc z:DP_T_IX
    jmp @term_lp

@score_done:
    ; Find best_id, best_sc, and second_sc over 0..W_NUM_CARDS
    stz z:DP_BEST_ID
    stz z:DP_BEST_SC
    stz z:DP_SEC_SC
    ldy #0                  ; card_id = 0..num_cards-1
@scan_lp:
    cpy a:W_NUM_CARDS
    bcs @scan_done
    tya
    asl a
    tax
    lda a:W_SCORES,x
    cmp z:DP_BEST_SC
    beq @chk_sec
    bcc @chk_sec
    ; Strictly greater than best -> old best becomes second!
    pha
    lda z:DP_BEST_SC
    sta z:DP_SEC_SC
    pla
    sta z:DP_BEST_SC
    sty z:DP_BEST_ID
    bra @scan_nx
@chk_sec:
    cmp z:DP_SEC_SC
    bcc @scan_nx
    sta z:DP_SEC_SC
@scan_nx:
    iny
    bra @scan_lp

@scan_done:
    ; Margin = best_sc - second_sc
    lda z:DP_BEST_SC
    sec
    sbc z:DP_SEC_SC
    sta z:DP_MARGIN

    ; Calibrated abstention gate (#146): abstain iff best_sc < min_score OR margin < min_margin
    sep #$20
    .a8
    stz z:DP_ABSTAIN
    stz z:DP_CHECKED
    rep #$20
    .a16
    lda z:DP_BEST_SC
    cmp a:W_MIN_SCORE
    bcc @do_abstain
    lda z:DP_MARGIN
    cmp a:W_MIN_MARG
    bcs @check_guard
@do_abstain:
    sep #$20
    .a8
    lda #1
    sta z:DP_ABSTAIN
    rep #$20
    .a16
    bra @write_out

@check_guard:
    ; If claim_subj_hash != 0, check exact FACT_GUARD[best_id] = [subj_hash, val_hash]!
    ldx z:DP_Q_OFF
    lda f:$028010,x         ; claim_subj_hash (+16)
    beq @write_out
    sta z:DP_TMP0
    lda z:DP_BEST_ID
    asl
    asl
    tay                     ; Y = best_id * 4
    lda a:FC_GUARD+0,y
    cmp z:DP_TMP0
    bne @write_out          ; subject mismatch -> checked stays 0!
    lda f:$028012,x         ; claim_val_hash (+18)
    cmp a:FC_GUARD+2,y
    bne @write_out          ; value mismatch (falsehood!) -> checked stays 0!
    sep #$20
    .a8
    lda #1
    sta z:DP_CHECKED        ; EXACT CARD-BACKED CHECKED STAMP!
    rep #$20
    .a16

@write_out:
    ; Write 8-byte output record at W_OUT + q_idx * 8
    lda z:DP_Q_IDX
    asl
    asl
    asl
    tax
    sep #$20
    .a8
    lda z:DP_ABSTAIN
    sta a:W_OUT+0,x
    lda z:DP_BEST_ID
    sta a:W_OUT+1,x
    lda z:DP_CHECKED
    sta a:W_OUT+2,x
    stz a:W_OUT+3,x
    rep #$20
    .a16
    lda z:DP_BEST_SC
    sta a:W_OUT+4,x
    lda z:DP_MARGIN
    sta a:W_OUT+6,x

    inc z:DP_Q_IDX
    jmp @q_lp

@all_done:
    sep #$20
    .a8
    lda #1
    sta a:W_DONE
@halt:
    bra @halt
.endproc

.segment "HEADER"
    .byte "T4S FACT CARDS BENCH "
    .byte $20, $00, $08, $00, $01, $00, $00
    .word 0, 0

.segment "VECTORS"
    .word 0, 0, rti_stub, rti_stub, rti_stub, rti_stub, 0, rti_stub
    .word 0, 0, rti_stub, 0, rti_stub, rti_stub, reset, rti_stub

.segment "SOUND1"
    .byte "T4S-FACT-CARDS-INDEX",0
    .res 16360

.segment "SOUND2"
    .byte "T4S-FACT-CARDS-QUERIES",0
    .res 2000
