; Native 65816 English speech front end (#77, speech.md H4/H5).
; Runs text normalization, DJB16 hashed ROM lexicon lookup, learned byte-coded
; per-letter CART LTS fallback, <=64-leaf integer duration tree, and F0 hat
; contour rule across benchmark utterances. 100% Mode-7 safe (no $211B-$2120
; or $4202/$4203 writes).
.p816
.smart
.include "hw.inc"
.include "ppu_init.inc"

W_DONE       = $0010
W_CASE_IDX   = $0012
W_NUM_CASES  = $0014
W_OUT_BASE   = $0016
W_TEXT_LEN   = $0018
W_IS_Q       = $001a
W_N_PHONES   = $001c
W_LEX_HITS   = $001e
W_LTS_HITS   = $0020
W_POS        = $0022
W_WLEN       = $0024
W_HASH       = $0026
W_SLOT       = $0028
W_ENTRY      = $002a
W_TMP        = $002c
W_TMP2       = $002e
W_NODE       = $0030
W_LETTER_I   = $0032
W_WORD_START = $0034
W_GOT_STRESS = $0036
W_HAS_PUNCT  = $0038
W_FEATS      = $0040 ; 8 bytes: $0040..$0047
W_CANARY     = $01b0

W_TEXT       = $0200 ; normalized utterance ASCII (64 B)
W_WORD       = $0240 ; current word uppercase ASCII (32 B)
W_PAD        = $0260 ; padded letter codes [0,0, 1..26..., 0,0] (36 B)
W_PHONES     = $0290 ; emitted phone bytes (50 B)
W_SRCS       = $02d0 ; emitted source flags 0=pau 1=lex 2=lts (50 B)
W_WFINAL     = $0310 ; word-final flags (50 B)
W_PFINAL     = $0350 ; phrase-final flags (50 B)

W_RESULTS    = $0400 ; 6 cases * 256 B = $0400..$09ff

CASE_BANK    = $02
MODEL_BANK   = $01
MAX_PHONES   = 50
CANARY_VAL   = $ac35

; Fixed offsets in Bank 1 ($01:8000, segment SOUND1)
FE_HDR       = $8000
FE_NUM_CASES = $8008
FE_LEX_DIR   = $8010 ; 512 * 2 = 1024 B ($8010..$840f)
FE_LTS_ROOTS = $8410 ; 26 * 2  = 52 B   ($8410..$8443)
FE_F0_PITCH  = $8444 ; 128 * 2 = 256 B  ($8444..$8543)
FE_LEX_POOL  = $8544 ; variable, pointer stored in FE_HDR+10
FE_LTS_PTR   = $800c ; u16 address of LTS_NODES in Bank 1
FE_DUR_PTR   = $800e ; u16 address of DUR_NODES in Bank 1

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

    ; Switch DBR to MODEL_BANK ($01) for direct 16-bit indexed access to all
    ; speech front-end tables while low WRAM $0000..$1fff remains mirrored.
    lda #MODEL_BANK
    pha
    plb

    rep #$20
    .a16
    ; Zero output region $0400..$09ff
    ldx #$0000
@clr_out:
    stz a:W_RESULTS,x
    inx
    inx
    cpx #$0600
    bne @clr_out

    lda a:FE_NUM_CASES
    sta a:W_NUM_CASES
    stz a:W_CASE_IDX
    lda #W_RESULTS
    sta a:W_OUT_BASE

@case_loop:
    lda a:W_CASE_IDX
    cmp a:W_NUM_CASES
    bcs @all_done
    jsr run_one_case
    inc a:W_CASE_IDX
    lda a:W_OUT_BASE
    clc
    adc #$0100
    sta a:W_OUT_BASE
    bra @case_loop

@all_done:
    lda #1
    sta a:W_DONE
@halt:
    bra @halt
.endproc

; ------------------------------------------------------------ Run one utterance
.proc run_one_case
    .a16
    .i16
    ; Copy 64-byte case slot from $02:(8000 + case*64) and normalize to W_TEXT.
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
    sta a:W_TEXT_LEN
    stz a:W_TEXT_LEN+1
    stz a:W_IS_Q
    stz a:W_IS_Q+1

    ldy #0
@copy_norm:
    cpy a:W_TEXT_LEN
    bcs @copy_done
    inx
    lda f:$028000,x
    cmp #'?'
    bne @chk_lo
    pha
    lda #1
    sta a:W_IS_Q
    pla
@chk_lo:
    cmp #'a'
    bcc @store_ch
    cmp #'z'+1
    bcs @store_ch
    sec
    sbc #$20
@store_ch:
    sta a:W_TEXT,y
    iny
    bra @copy_norm
@copy_done:
    rep #$20
    .a16

    stz a:W_N_PHONES
    stz a:W_LEX_HITS
    stz a:W_LTS_HITS
    stz a:W_POS

    ; Clear per-phone flags
    ldx #0
@clr_flags:
    stz a:W_WFINAL,x
    stz a:W_PFINAL,x
    inx
    inx
    cpx #52
    bne @clr_flags

@scan_loop:
    lda a:W_POS
    cmp a:W_TEXT_LEN
    bcc @scan_cont
    jmp @words_done
@scan_cont:
    ; Skip non-letter separators
    tax
    sep #$20
    .a8
    lda a:W_TEXT,x
    cmp #'A'
    bcc @skip_sep
    cmp #'Z'+1
    bcc @start_word
@skip_sep:
    rep #$20
    .a16
    inc a:W_POS
    bra @scan_loop

@start_word:
    .a8
    rep #$20
    .a16
    stz a:W_WLEN
@read_word:
    lda a:W_POS
    cmp a:W_TEXT_LEN
    bcs @got_word
    tax
    sep #$20
    .a8
    lda a:W_TEXT,x
    cmp #'A'
    bcc @word_sep
    cmp #'Z'+1
    bcs @word_sep
    ldy a:W_WLEN
    cpy #24
    bcs @skip_extra
    sta a:W_WORD,y
    rep #$20
    .a16
    inc a:W_WLEN
    inc a:W_POS
    bra @read_word
@skip_extra:
    .a8
    rep #$20
    .a16
    inc a:W_POS
    bra @read_word

@word_sep:
    .a8
    rep #$20
    .a16
@got_word:
    ; Check whether punctuation follows immediately before next word or end.
    stz a:W_HAS_PUNCT
    lda a:W_POS
    cmp a:W_TEXT_LEN
    bcs @punct_end
    tax
    sep #$20
    .a8
    lda a:W_TEXT,x
    cmp #'.'
    beq @set_punct
    cmp #','
    beq @set_punct
    cmp #'!'
    beq @set_punct
    cmp #'?'
    beq @set_punct
    cmp #';'
    beq @set_punct
    cmp #':'
    bne @no_punct
@set_punct:
    lda #1
    sta a:W_HAS_PUNCT
@no_punct:
    rep #$20
    .a16
    bra @do_lookup
@punct_end:
    lda #1
    sta a:W_HAS_PUNCT

@do_lookup:
    lda a:W_N_PHONES
    sta a:W_WORD_START
    jsr lookup_or_lts

    ; Mark word_final and phrase_final on last phone emitted for this word.
    lda a:W_N_PHONES
    cmp a:W_WORD_START
    beq @after_word
    dec a
    tax
    sep #$20
    .a8
    lda #1
    sta a:W_WFINAL,x
    lda a:W_HAS_PUNCT
    beq @no_pf
    lda #1
    sta a:W_PFINAL,x
@no_pf:
    rep #$20
    .a16

    ; If punctuation occurred AND another letter follows later in W_TEXT, emit PAU.
    lda a:W_HAS_PUNCT
    beq @after_word
    jsr has_more_letters
    beq @after_word
    lda a:W_N_PHONES
    cmp #MAX_PHONES
    bcs @after_word
    tax
    sep #$20
    .a8
    lda #23 ; PAU
    sta a:W_PHONES,x
    lda #0
    sta a:W_SRCS,x
    lda #1
    sta a:W_WFINAL,x
    sta a:W_PFINAL,x
    rep #$20
    .a16
    inc a:W_N_PHONES

@after_word:
    jmp @scan_loop

@words_done:
    ; Mark phrase_final on the very last phone of the utterance if non-empty.
    lda a:W_N_PHONES
    beq @write_hdr
    dec a
    tax
    sep #$20
    .a8
    lda #1
    sta a:W_PFINAL,x
    rep #$20
    .a16

@write_hdr:
    ; Write 4-byte case header [n_phones, lex_hits, lts_hits, is_q]
    ldx a:W_OUT_BASE
    sep #$20
    .a8
    lda a:W_N_PHONES
    sta a:0,x
    lda a:W_LEX_HITS
    sta a:1,x
    lda a:W_LTS_HITS
    sta a:2,x
    lda a:W_IS_Q
    sta a:3,x
    rep #$20
    .a16

    ; Score duration tree and F0 contour for each phone i = 0..W_N_PHONES
    lda a:W_OUT_BASE
    clc
    adc #4
    sta a:W_TMP2 ; write cursor into W_RESULTS

    stz a:W_POS ; reuse W_POS as phone index i
@phone_loop:
    lda a:W_POS
    cmp a:W_N_PHONES
    bcc @phone_body
    rts
@phone_body:
    jsr eval_dur_and_f0
    inc a:W_POS
    bra @phone_loop
.endproc

; Return A = 1 if any uppercase A..Z remains in W_TEXT[W_POS..W_TEXT_LEN], else 0.
.proc has_more_letters
    .a16
    .i16
    ldx a:W_POS
@lp:
    cpx a:W_TEXT_LEN
    bcs @no
    sep #$20
    .a8
    lda a:W_TEXT,x
    cmp #'A'
    bcc @next
    cmp #'Z'+1
    bcc @yes
@next:
    rep #$20
    .a16
    inx
    bra @lp
@yes:
    .a8
    rep #$20
    .a16
    lda #1
    rts
@no:
    lda #0
    rts
.endproc

; ------------------------------------------------------------ Lexicon Lookup or CART LTS
.proc lookup_or_lts
    .a16
    .i16
    ; DJB16 hash: h = 5381; for b in word: h = ((h << 5) + h) ^ b
    lda #5381
    sta a:W_HASH
    ldx #0
@hash_lp:
    cpx a:W_WLEN
    bcs @hash_done
    lda a:W_HASH
    asl
    asl
    asl
    asl
    asl
    clc
    adc a:W_HASH
    sta a:W_TMP
    lda a:W_WORD,x
    and #$00ff
    eor a:W_TMP
    sta a:W_HASH
    inx
    bra @hash_lp
@hash_done:
    lda a:W_HASH
    and #$01ff
    sta a:W_SLOT

@probe_lp:
    lda a:W_SLOT
    asl
    tax
    lda a:FE_LEX_DIR,x
    bne @check_entry
    jmp @lts_fallback
@check_entry:
    sta a:W_ENTRY
    tax
    lda a:0,x
    and #$00ff
    cmp a:W_WLEN
    bne @next_slot
    ; Compare bytes 1..=W_WLEN
    inx
    ldy #0
@cmp_lp:
    cpy a:W_WLEN
    bcs @lex_hit
    sep #$20
    .a8
    lda a:0,x
    cmp a:W_WORD,y
    bne @cmp_miss
    rep #$20
    .a16
    inx
    iny
    bra @cmp_lp
@cmp_miss:
    .a8
    rep #$20
    .a16
@next_slot:
    lda a:W_SLOT
    inc a
    and #$01ff
    sta a:W_SLOT
    bra @probe_lp

@lex_hit:
    ; X now points at n_phones byte in Bank 1!
    inc a:W_LEX_HITS
    lda a:0,x
    and #$00ff
    sta a:W_TMP ; n_phones
    inx
    ldy #0
@copy_lex:
    cpy a:W_TMP
    bcs @lex_done
    lda a:W_N_PHONES
    cmp #MAX_PHONES
    bcs @lex_done
    phx
    tax
    sep #$20
    .a8
    ; Read phone from saved X on stack -> cleaner: use W_ENTRY as temp ptr
    rep #$20
    .a16
    plx
    stx a:W_ENTRY
    ldx a:W_N_PHONES
    sep #$20
    .a8
    phy
    ldy a:W_ENTRY
    lda a:0,y
    sta a:W_PHONES,x
    lda #1
    sta a:W_SRCS,x
    ply
    rep #$20
    .a16
    inc a:W_N_PHONES
    ldx a:W_ENTRY
    inx
    iny
    bra @copy_lex
@lex_done:
    rts

@lts_fallback:
    inc a:W_LTS_HITS
    ; Build padded letter array W_PAD: [0, 0, letter_code(0..W_WLEN-1), 0, 0]
    sep #$20
    .a8
    stz a:W_PAD
    stz a:W_PAD+1
    ldx #0
@pad_lp:
    cpx a:W_WLEN
    bcs @pad_tail
    lda a:W_WORD,x
    sec
    sbc #'A'-1 ; 'A'=1 .. 'Z'=26
    sta a:W_PAD+2,x
    inx
    bra @pad_lp
@pad_tail:
    stz a:W_PAD+2,x
    stz a:W_PAD+3,x
    rep #$20
    .a16

    stz a:W_GOT_STRESS
    stz a:W_LETTER_I
@lts_char_lp:
    lda a:W_LETTER_I
    cmp a:W_WLEN
    bcc @lts_char_body
    jmp @lts_fix_stress
@lts_char_body:
    ; Extract 8 letter-context features into W_FEATS[0..7]
    tax
    sep #$20
    .a8
    lda a:W_PAD,x       ; prev2
    sta a:W_FEATS+0
    lda a:W_PAD+1,x     ; prev1
    sta a:W_FEATS+1
    lda a:W_PAD+3,x     ; next1
    sta a:W_FEATS+2
    lda a:W_PAD+4,x     ; next2
    sta a:W_FEATS+3
    lda a:W_PAD+1,x
    jsr is_vowel_code
    sta a:W_FEATS+4     ; prev1_is_vowel
    lda a:W_PAD+3,x
    jsr is_vowel_code
    sta a:W_FEATS+5     ; next1_is_vowel
    lda #0
    cpx #0
    bne @not_start
    lda #1
@not_start:
    sta a:W_FEATS+6     ; at_word_start
    rep #$20
    .a16
    lda a:W_WLEN
    dec a
    cmp a:W_LETTER_I
    sep #$20
    .a8
    bne @not_end
    lda #1
    bra @st_end
@not_end:
    lda #0
@st_end:
    sta a:W_FEATS+7     ; at_word_end

    ; Root node offset from FE_LTS_ROOTS[(letter_code - 1) * 2]
    lda a:W_PAD+2,x
    dec a
    rep #$20
    .a16
    and #$00ff
    asl
    tax
    lda a:FE_LTS_ROOTS,x
    clc
    adc a:FE_LTS_PTR
    sta a:W_NODE

@lts_walk:
    ldx a:W_NODE
    sep #$20
    .a8
    lda a:0,x
    cmp #$ff
    beq @lts_leaf
    ; Internal node: feature_id in A, test_val in a:1,x
    rep #$20
    .a16
    and #$00ff
    tay
    sep #$20
    .a8
    lda a:W_FEATS,y
    cmp a:1,x
    rep #$20
    .a16
    beq @lts_left
    lda a:4,x ; right_off
    bra @lts_next_node
@lts_left:
    lda a:2,x ; left_off
@lts_next_node:
    clc
    adc a:FE_LTS_PTR
    sta a:W_NODE
    bra @lts_walk

@lts_leaf:
    .a8
    ; a:1,x = n_emit (0..2), a:2,x = phone0, a:3,x = phone1
    lda a:1,x
    beq @lts_next_ch
    pha
    lda a:2,x
    jsr emit_lts_phone
    pla
    cmp #2
    bcc @lts_next_ch
    ldx a:W_NODE
    lda a:3,x
    jsr emit_lts_phone

@lts_next_ch:
    rep #$20
    .a16
    inc a:W_LETTER_I
    jmp @lts_char_lp

@lts_fix_stress:
    ; If no vowel got primary stress in this OOV word, stress the first vowel.
    lda a:W_GOT_STRESS
    bne @lts_ret
    ldx a:W_WORD_START
@st_lp:
    cpx a:W_N_PHONES
    bcs @lts_ret
    sep #$20
    .a8
    lda a:W_PHONES,x
    and #$1f
    cmp #10 ; vowels are 0..9
    bcs @st_nx
    lda a:W_PHONES,x
    ora #$20
    sta a:W_PHONES,x
    rep #$20
    .a16
    rts
@st_nx:
    rep #$20
    .a16
    inx
    bra @st_lp
@lts_ret:
    rts
.endproc

; Emit one phone byte in A (8-bit) with src = 2; updates W_GOT_STRESS if bit 5 set.
.proc emit_lts_phone
    .a8
    .i16
    pha
    rep #$20
    .a16
    lda a:W_N_PHONES
    cmp #MAX_PHONES
    sep #$20
    .a8
    bcs @drop
    pla
    ldy a:W_N_PHONES
    sta a:W_PHONES,y
    bit #$20
    beq @no_s
    pha
    lda #1
    sta a:W_GOT_STRESS
    pla
@no_s:
    lda #2
    sta a:W_SRCS,y
    rep #$20
    .a16
    inc a:W_N_PHONES
    sep #$20
    .a8
    rts
@drop:
    pla
    rts
.endproc

; A (8-bit) letter code 0..26 -> A = 1 if A/E/I/O/U/Y (1,5,9,15,21,25), else 0.
.proc is_vowel_code
    .a8
    .i16
    cmp #1
    beq @v
    cmp #5
    beq @v
    cmp #9
    beq @v
    cmp #15
    beq @v
    cmp #21
    beq @v
    cmp #25
    beq @v
    lda #0
    rts
@v:
    lda #1
    rts
.endproc

; ------------------------------------------------------------ Duration Tree + F0 Hat Contour
.proc eval_dur_and_f0
    .a16
    .i16
    ldx a:W_POS
    sep #$20
    .a8
    lda a:W_PHONES,x
    sta a:W_TMP ; full phone byte
    and #$1f
    sta a:W_FEATS+0 ; feat 0: phone_id
    ; feat 1: is_vowel (0..9)
    cmp #10
    bcs @not_v
    lda #1
    bra @st_v
@not_v:
    lda #0
@st_v:
    sta a:W_FEATS+1
    ; feat 2: is_fricative (16..19)
    lda a:W_FEATS+0
    cmp #16
    bcc @not_f
    cmp #20
    bcs @not_f
    lda #1
    bra @st_f
@not_f:
    lda #0
@st_f:
    sta a:W_FEATS+2
    ; feat 3: is_stop (20..22)
    lda a:W_FEATS+0
    cmp #20
    bcc @not_s
    cmp #23
    bcs @not_s
    lda #1
    bra @st_s
@not_s:
    lda #0
@st_s:
    sta a:W_FEATS+3
    ; feat 4: stressed (bit 5)
    lda a:W_TMP
    and #$20
    beq @no_str
    lda #1
@no_str:
    sta a:W_FEATS+4
    ; feat 5: next_voiced
    rep #$20
    .a16
    lda a:W_POS
    inc a
    cmp a:W_N_PHONES
    bcs @nv_zero
    tay
    sep #$20
    .a8
    lda a:W_PHONES,y
    and #$40
    beq @nv_z8
    lda #1
    bra @st_nv
@nv_zero:
    sep #$20
    .a8
@nv_z8:
    lda #0
@st_nv:
    sta a:W_FEATS+5
    ; feat 6 & 7: word_final, phrase_final
    lda a:W_WFINAL,x
    sta a:W_FEATS+6
    lda a:W_PFINAL,x
    sta a:W_FEATS+7

    ; Walk DUR_NODES starting at FE_DUR_PTR
    rep #$20
    .a16
    lda a:FE_DUR_PTR
    sta a:W_NODE
@dur_walk:
    ldx a:W_NODE
    sep #$20
    .a8
    lda a:0,x
    cmp #$ff
    beq @dur_leaf
    rep #$20
    .a16
    and #$00ff
    tay
    sep #$20
    .a8
    lda a:1,x ; thresh
    cmp a:W_FEATS,y ; carry set iff thresh >= feat (i.e. feat <= thresh)
    rep #$20
    .a16
    bcs @dur_left
    lda a:4,x ; right_off
    bra @dur_next
@dur_left:
    lda a:2,x ; left_off
@dur_next:
    clc
    adc a:FE_DUR_PTR
    sta a:W_NODE
    bra @dur_walk

@dur_leaf:
    .a8
    lda a:1,x
    sta a:W_TMP+1 ; dur_ticks

    ; Compute F0 hat contour -> pitch u16
    rep #$20
    .a16
    lda a:W_FEATS+0
    and #$00ff
    cmp #23 ; PAU -> pitch 0
    bne @calc_f0
    lda #0
    jmp @write_ev

@calc_f0:
    ; decl = (W_POS * 32) / W_N_PHONES (exact repeated subtraction, <= 32 steps)
    lda a:W_POS
    asl
    asl
    asl
    asl
    asl
    ldy #0
@div_lp:
    cmp a:W_N_PHONES
    bcc @div_done
    sec
    sbc a:W_N_PHONES
    iny
    bra @div_lp
@div_done:
    tya
    sta a:W_ENTRY ; decl
    lda #128
    sec
    sbc a:W_ENTRY
    ; Accent bump +14 Hz on stressed vowels
    ldx a:W_FEATS+4
    txa
    and #$00ff
    beq @no_bump
    ; Restore f0
    lda #128
    sec
    sbc a:W_ENTRY
    clc
    adc #14
    bra @chk_term
@no_bump:
    lda #128
    sec
    sbc a:W_ENTRY
@chk_term:
    sta a:W_ENTRY ; f0 so far
    ; Terminal fall (-12) or rise (+18) on last 2 phones
    lda a:W_POS
    clc
    adc #2
    cmp a:W_N_PHONES
    bcc @clamp_f0
    lda a:W_IS_Q
    bne @q_rise
    lda a:W_ENTRY
    sec
    sbc #12
    sta a:W_ENTRY
    bra @clamp_f0
@q_rise:
    lda a:W_ENTRY
    clc
    adc #18
    sta a:W_ENTRY
@clamp_f0:
    lda a:W_ENTRY
    cmp #64
    bcs @chk_hi
    lda #64
@chk_hi:
    cmp #192
    bcc @lut_pitch
    lda #191
@lut_pitch:
    sec
    sbc #64
    asl
    tax
    lda a:FE_F0_PITCH,x

@write_ev:
    ; Store 5-byte event [phone_byte, dur_ticks, pitch_lo, pitch_hi, src_flag]
    ldx a:W_TMP2
    sta a:2,x ; pitch_lo, pitch_hi
    sep #$20
    .a8
    lda a:W_TMP
    sta a:0,x ; phone_byte
    lda a:W_TMP+1
    sta a:1,x ; dur_ticks
    ldy a:W_POS
    lda a:W_SRCS,y
    sta a:4,x ; src_flag
    rep #$20
    .a16
    lda a:W_TMP2
    clc
    adc #5
    sta a:W_TMP2
    rts
.endproc

.segment "SOUND1"
    .byte "T4S-SPEECH-FE-MODEL",0
    .res 16384 - 20

.segment "SOUND2"
    .byte "T4S-SPEECH-FE-CASES",0
    .res 1024 - 20

.segment "HEADER"
    .byte "SPEECH FRONT END     "
    .byte $20, $00, $08, $00, $01, $00, $00
    .word 0, 0

.segment "VECTORS"
    .word 0, 0, rti_stub, rti_stub, rti_stub, rti_stub, 0, rti_stub
    .word 0, 0, rti_stub, 0, rti_stub, rti_stub, reset, rti_stub
