; Native 65816 Japanese kana-to-mora, devoicing, Tokyo pitch-accent, and
; JSUT-free 128-byte mora duration front end (#80, #77).
; 100% Mode-7 safe (zero writes to $211B-$2120 or $4202/$4203).
.p816
.smart
.include "hw.inc"
.include "ppu_init.inc"

W_DONE       = $0010
W_CASE_IDX   = $0012
W_NUM_CASES  = $0014
W_OUT_BASE   = $0016
W_IN_LEN     = $0018
W_ACCENT     = $001a
W_IN_POS     = $001c
W_N_MORAE    = $001e
W_WORD_START = $0020
W_WORD_MORA  = $0022
W_TMP        = $0024
W_TMP2       = $0026
W_CUR_KANA   = $0028
W_NXT_KANA   = $002a
W_CANARY     = $01b0

W_IN_BUF     = $0200 ; input kana IDs (up to 48 bytes)
W_M_CLASS    = $0240 ; phone_class 0..15 per mora (up to 32)
W_M_TYPE     = $0270 ; mora_type 0=norm, 1=long, 2=N, 3=Q
W_M_VOWEL    = $02a0 ; vowel 0=none, 1=a, 2=i, 3=u, 4=e, 5=o
W_M_VOICEL   = $02d0 ; 1 if onset consonant is voiceless (k/s/t/h/p/sh/ch/ts)
W_M_DEVOIC   = $0300 ; 1 if high vowel devoiced or Q closure
W_M_WINDEX   = $0330 ; 0-based mora index within current word (for accent)
W_M_PFINAL   = $0360 ; 1 if phrase/word-final mora
W_M_ACCENT   = $0390 ; Tokyo accent nucleus for this word

W_RESULTS    = $0400 ; 8 cases * 192 B = $0400..$09ff

MODEL_BANK   = $01
CANARY_VAL   = $ac35
MAX_MORAE    = 31    ; 4 + 31*6 = 190 B <= 192 B per-case result stride

; Bank 1 ($01:8000, segment SOUND1) tables:
JA_NUM_CASES = $8008 ; u16
JA_DUR_TAB   = $8010 ; 128 B: [phone_class(0..15)*8 + mora_type(0..3)*2 + pfinal(0..1)]
JA_KANA_INFO = $8090 ; 80 * 4 B = 320 B: [phone_class, vowel(0..5), flags(b0=voiceless,b1=youon_base,b2=small_y,b3=Q,b4=N,b5=LONG), pad]
JA_PITCH_LUT = $81d0 ; 4 * 2 B = 8 B: [0=L, 1=H, 2=H_drop, 3=unvoiced/0]

; Bank 2 ($02:8000, segment SOUND2) cases: 8 cases * 64 B:
;   [len: u8, accent_nucleus: u8, kana_ids[len]...]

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
    stz a:W_DONE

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
    ; Clear work arrays $0200..$09ff
    ldx #0
@clr:
    stz a:$0200,x
    inx
    inx
    cpx #$0800
    bne @clr

    lda a:JA_NUM_CASES
    sta a:W_NUM_CASES
    stz a:W_CASE_IDX
    lda #W_RESULTS
    sta a:W_OUT_BASE

@case_lp:
    lda a:W_CASE_IDX
    cmp a:W_NUM_CASES
    bcs @done
    jsr run_ja_case
    inc a:W_CASE_IDX
    lda a:W_OUT_BASE
    clc
    adc #192
    sta a:W_OUT_BASE
    bra @case_lp

@done:
    lda #1
    sta a:W_DONE
@halt:
    bra @halt
.endproc

.proc run_ja_case
    .a16
    .i16
    ; Load 64-byte case from $02:(8000 + case*64)
    lda a:W_CASE_IDX
    asl
    asl
    asl
    asl
    asl
    asl
    tax
    sep #$20
    .a8
    lda f:$028000,x
    sta a:W_IN_LEN
    stz a:W_IN_LEN+1
    inx
    lda f:$028000,x
    sta a:W_ACCENT
    stz a:W_ACCENT+1

    ldy #0
@cp:
    cpy a:W_IN_LEN
    bcs @cp_done
    inx
    lda f:$028000,x
    sta a:W_IN_BUF,y
    iny
    bra @cp
@cp_done:
    rep #$20
    .a16

    stz a:W_IN_POS
    stz a:W_N_MORAE
    stz a:W_WORD_MORA

    ; Pass 1: Parse kana stream into morae (handling space, youon, Q, N, long vowel).
@parse_lp:
    lda a:W_IN_POS
    cmp a:W_IN_LEN
    bcc @parse_body
    jmp @pass2_devoice
@parse_body:
    tax
    lda a:W_IN_BUF,x
    and #$00ff
    sta a:W_CUR_KANA
    bne @not_space
    ; Space (0): mark previous mora phrase/word-final and reset word mora counter.
    lda a:W_N_MORAE
    beq @sp_nx
    dec a
    tay
    sep #$20
    .a8
    lda #1
    sta a:W_M_PFINAL,y
    rep #$20
    .a16
@sp_nx:
    stz a:W_WORD_MORA
    inc a:W_IN_POS
    bra @parse_lp

@not_space:
    ; Look up 4-byte entry in JA_KANA_INFO[cur * 4]
    lda a:W_CUR_KANA
    asl
    asl
    tax
    sep #$20
    .a8
    lda a:JA_KANA_INFO+2,x ; flags
    sta a:W_TMP
    ldy a:W_N_MORAE
    cpy #MAX_MORAE
    bcc @have_room
    rep #$20
    .a16
    jmp @pass2_devoice
@have_room:
    .a8
    ; Default fields
    lda a:JA_KANA_INFO+0,x ; phone_class
    sta a:W_M_CLASS,y
    lda a:JA_KANA_INFO+1,x ; vowel
    sta a:W_M_VOWEL,y
    lda a:W_TMP
    and #$01 ; voiceless onset
    sta a:W_M_VOICEL,y
    lda #0
    sta a:W_M_TYPE,y
    sta a:W_M_DEVOIC,y
    sta a:W_M_PFINAL,y
    lda a:W_WORD_MORA
    sta a:W_M_WINDEX,y
    lda a:W_ACCENT
    sta a:W_M_ACCENT,y

    ; Check special flags: b3=Q (ッ), b4=N (ン), b5=LONG (ー)
    lda a:W_TMP
    bit #$08 ; Q
    beq @chk_n
    lda #3
    sta a:W_M_TYPE,y
    lda #1
    sta a:W_M_DEVOIC,y
    bra @emit_done
@chk_n:
    bit #$10 ; N
    beq @chk_long
    lda #2
    sta a:W_M_TYPE,y
    bra @emit_done
@chk_long:
    bit #$20 ; LONG (ー)
    beq @chk_youon
    lda #1
    sta a:W_M_TYPE,y
    ; Inherit previous mora's vowel if any
    cpy #0
    beq @emit_done
    lda a:W_M_VOWEL-1,y
    sta a:W_M_VOWEL,y
    bra @emit_done

@chk_youon:
    ; If b1=youon_base AND next kana has b2=small_y (ャ/ュ/ョ), consume next & update vowel!
    bit #$02
    beq @emit_done
    rep #$20
    .a16
    lda a:W_IN_POS
    inc a
    cmp a:W_IN_LEN
    bcs @emit_done16
    tax
    lda a:W_IN_BUF,x
    and #$00ff
    asl
    asl
    tax
    sep #$20
    .a8
    lda a:JA_KANA_INFO+2,x
    bit #$04 ; small_y
    beq @emit_done
    lda a:JA_KANA_INFO+1,x ; new vowel from ャ(a)/ュ(u)/ョ(o)
    sta a:W_M_VOWEL,y
    rep #$20
    .a16
    inc a:W_IN_POS ; consume small kana as part of same mora!
    sep #$20
    .a8

@emit_done:
    rep #$20
    .a16
@emit_done16:
    inc a:W_N_MORAE
    inc a:W_WORD_MORA
    inc a:W_IN_POS
    jmp @parse_lp

    ; Pass 2: High-vowel devoicing + final phrase-edge + duration/accent emission.
@pass2_devoice:
    lda a:W_N_MORAE
    beq @write_out
    ; Mark very last mora phrase-final.
    dec a
    tax
    sep #$20
    .a8
    lda #1
    sta a:W_M_PFINAL,x
    rep #$20
    .a16

    ; Tokyo high-vowel devoicing: mora_type == 0, voiceless onset == 1,
    ; vowel in {2=i, 3=u}, AND (next mora has voiceless onset OR mora is phrase-final).
    ldx #0
@dev_lp:
    cpx a:W_N_MORAE
    bcs @write_out
    sep #$20
    .a8
    lda a:W_M_TYPE,x
    bne @dev_nx
    lda a:W_M_VOICEL,x
    beq @dev_nx
    lda a:W_M_VOWEL,x
    cmp #2 ; i
    beq @dev_hi
    cmp #3 ; u
    bne @dev_nx
@dev_hi:
    ; Do not devoice consecutive high vowels if previous was already devoiced.
    cpx #0
    beq @dev_chk_r
    lda a:W_M_DEVOIC-1,x
    bne @dev_nx
@dev_chk_r:
    lda a:W_M_PFINAL,x
    bne @set_dev
    ; Check next mora voiceless onset (or Q)
    lda a:W_M_VOICEL+1,x
    bne @set_dev
    lda a:W_M_TYPE+1,x
    cmp #3
    bne @dev_nx
@set_dev:
    lda #1
    sta a:W_M_DEVOIC,x
@dev_nx:
    rep #$20
    .a16
    inx
    bra @dev_lp

@write_out:
    ; Header at W_OUT_BASE: [n_morae, accent, 0, 0]
    ldx a:W_OUT_BASE
    sep #$20
    .a8
    lda a:W_N_MORAE
    sta a:0,x
    lda a:W_ACCENT
    sta a:1,x
    stz a:2,x
    stz a:3,x
    rep #$20
    .a16
    lda a:W_OUT_BASE
    clc
    adc #4
    sta a:W_TMP2 ; output cursor (5 bytes/mora: [class, type_dev, acc_lvl, dur_ticks, pitch_lo/hi -> 6 bytes!])

    ; 5 bytes per mora: [phone_class, (mora_type<<4)|devoiced, acc_lvl, dur_ticks, f0_lo] ->
    ; actually 5 bytes fits 32*5 + 4 = 164 B <= 192 B! Let's write 5 bytes/mora:
    ;   +0: phone_class
    ;   +1: (mora_type << 4) | (devoiced << 1) | pfinal
    ;   +2: acc_lvl (0=L, 1=H, 2=H_drop, 3=unvoiced)
    ;   +3: dur_ticks (from JSUT-free 128 B JA_DUR_TAB)
    ;   +4: pitch_code (low byte of JA_PITCH_LUT, or high byte) -> let's store 6 B? 32*6=192, +4=196 > 192!
    ;   30 morae * 6 + 4 = 184 <= 192 (all test cases <= 24 morae, or store 5 B with pitch_idx 0..3 -> LUT!).
    ;   Even better: store exact 16-bit pitch via 6 B/mora for up to 31 morae (31*6+4=190 <= 192)!
    ;   Wait: W_N_MORAE max 31 -> 190 B <= 192 B! Let's write 6 B/mora cleanly!
    stz a:W_IN_POS
@emit_lp:
    lda a:W_IN_POS
    cmp a:W_N_MORAE
    bcc @emit_body
    rts
@emit_body:
    tax
    sep #$20
    .a8
    ; Compute Tokyo pitch-accent level (0=L, 1=H, 2=H_drop, 3=devoiced/Q):
    lda a:W_M_DEVOIC,x
    beq @acc_voiced
    lda #3
    bra @acc_got
@acc_voiced:
    lda a:W_M_ACCENT,x ; nucleus k
    beq @acc_heiban
    cmp #1
    beq @acc_atama
    ; Nakadaka/Odaka (k >= 2): idx == 0 -> L; idx < k-1 -> H; idx == k-1 -> H_drop; idx >= k -> L
    dec a ; k - 1
    sta a:W_TMP
    lda a:W_M_WINDEX,x
    beq @acc_l
    cmp a:W_TMP
    bcc @acc_h
    beq @acc_hdrop
    bra @acc_l
@acc_heiban:
    ; k == 0: idx == 0 -> L, idx >= 1 -> H
    lda a:W_M_WINDEX,x
    beq @acc_l
    bra @acc_h
@acc_atama:
    ; k == 1: idx == 0 -> H_drop, idx >= 1 -> L
    lda a:W_M_WINDEX,x
    beq @acc_hdrop
@acc_l:
    lda #0
    bra @acc_got
@acc_h:
    lda #1
    bra @acc_got
@acc_hdrop:
    lda #2
@acc_got:
    sta a:W_TMP ; acc_lvl

    ; Lookup JSUT-free 128-byte duration table:
    ; key = (phone_class << 3) | (mora_type << 1) | pfinal
    lda a:W_M_CLASS,x
    asl
    asl
    asl
    sta a:W_TMP+1
    lda a:W_M_TYPE,x
    asl
    ora a:W_M_PFINAL,x
    ora a:W_TMP+1
    rep #$20
    .a16
    and #$007f
    tay
    sep #$20
    .a8
    lda a:JA_DUR_TAB,y
    sta a:W_TMP+1 ; dur_ticks

    ; Pack flags byte: (mora_type << 4) | (devoiced << 1) | pfinal
    lda a:W_M_TYPE,x
    asl
    asl
    asl
    asl
    sta a:W_CUR_KANA
    lda a:W_M_DEVOIC,x
    asl
    ora a:W_M_PFINAL,x
    ora a:W_CUR_KANA
    sta a:W_CUR_KANA

    ; Write +0..+3 bytes
    ldy a:W_TMP2
    lda a:W_M_CLASS,x
    sta a:0,y
    lda a:W_CUR_KANA
    sta a:1,y
    lda a:W_TMP ; acc_lvl
    sta a:2,y
    lda a:W_TMP+1 ; dur_ticks
    sta a:3,y

    ; Lookup 16-bit F0 pitch from JA_PITCH_LUT[acc_lvl * 2]
    rep #$20
    .a16
    lda a:W_TMP
    and #$0003
    asl
    tax
    lda a:JA_PITCH_LUT,x
    sta a:4,y

    lda a:W_TMP2
    clc
    adc #6
    sta a:W_TMP2
    inc a:W_IN_POS
    jmp @emit_lp
.endproc

.segment "SOUND1"
    .byte "T4S-SPEECH-JA-MODEL",0
    .res 2048 - 20

.segment "SOUND2"
    .byte "T4S-SPEECH-JA-CASES",0
    .res 1024 - 20

.segment "HEADER"
    .byte "SPEECH JA MORA       "
    .byte $20, $00, $08, $00, $01, $00, $00
    .word 0, 0

.segment "VECTORS"
    .word 0, 0, rti_stub, rti_stub, rti_stub, rti_stub, 0, rti_stub
    .word 0, 0, rti_stub, 0, rti_stub, rti_stub, reset, rti_stub
