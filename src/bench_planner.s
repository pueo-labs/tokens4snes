; Original 65816 Fast Picture Planner (#73) for t4s-pkg-v1 Family 2.
;
; Takes an uppercase ASCII caption (up to 64 bytes) from Bank 2, runs native
; 65816 tokenization, synonym/class lookup, DJB16 hashed-bag feature extraction,
; int8 embedding + concept presence voting, two T3 ternary lookup-add layers
; (H=24 hidden, 104 factorized head logits), native directional pairwise
; source-target relation scoring, and legality-masked decoding into both the
; canonical typed Plan ($0500) and the 108-byte Scene Composer WRAM record
; ($0540). Mode-7 safe: zero $211B-$2120 or $4202/$4203 writes; live Mode 1
; NMI joypad polling with clean B-button cancellation.

.p816
.smart

.include "hw.inc"
.include "ppu_init.inc"

REG_RDNMI   = $4210
REG_HVBJOY  = $4212
REG_JOY1L   = $4218

; ---------------------------------------------------------------- direct page
DP_TMP0     = $00
DP_TMP1     = $02
DP_TMP2     = $04
DP_TMP3     = $06
DP_TMP4     = $08
DP_TMP5     = $0a
DP_BYTE     = $0c
DP_HASH     = $0e
DP_IDX      = $10
DP_JDX      = $12
DP_KDX      = $14
DP_ACC      = $16
DP_ROW      = $18
DP_ROWS     = $1a
DP_PTR0     = $20   ; 3-byte far pointer
DP_PTR1     = $24   ; 3-byte far pointer
DP_PTR2     = $28   ; 3-byte far pointer
DP_OUTP     = $2c   ; 16-bit WRAM pointer
DP_INP      = $2e   ; 16-bit WRAM pointer
DP_TA       = $30   ; 3 words: -a, 0, +a
DP_TB       = $36   ; 3 words: -b, 0, +b
DP_TC       = $3c   ; 3 words: -c, 0, +c
DP_STRIDE   = $42
DP_SRC_I    = $44
DP_TGT_I    = $46
DP_SRC_C    = $48
DP_TGT_C    = $4a
DP_LMASK    = $4c
DP_LO       = $4e
DP_HI       = $50
DP_DIR      = $52
DP_INTERV   = $54
DP_BEST_M   = $56
DP_BEST_R   = $58
DP_BEST_T   = $5a
DP_KIT      = $5c
DP_GALLERY  = $5e
DP_TIME     = $60
DP_NENTS    = $62
DP_NEDGE    = $64
DP_NRELS    = $66
DP_NSRELS   = $68
DP_CAP_FL   = $6a
DP_CAP_LEN  = $6c
DP_N_SYN    = $6e

; ---------------------------------------------------------------- WRAM map
CANARY_ADDR   = $01b0
CANARY_VAL    = $ac35

STATUS_DONE   = $0200   ; 0=running, 1=done, 3=cancelled
STATUS_STAGE  = $0201
W_FRAMES      = $0202
W_NFEATS      = $0204
W_NWORDS      = $0206
W_CANCEL_SEEN = $0208
W_NMI_ON      = $020a
W_PAD_B       = $020c

WORDS_OFF     = $0210   ; 16 bytes
WORDS_LEN     = $0220   ; 16 bytes
WORDS_CLS     = $0230   ; 16 bytes ($FF = none)
FEAT_SEEN     = $0240   ; 32 bytes (256-bit feature bitset)
Q0            = $0260   ; 24 bytes i8
Q1            = $0280   ; 24 bytes u8
X0_ACC        = $02a0   ; 24 words i16 (48 B)
VSCORE        = $02d0   ; 23 words i16 (46 B)
WORD_POS      = $0300   ; 23 bytes ($FF = none)
WORD_UBUCK    = $0320   ; 16 bytes
WORD_CBUCK    = $0330   ; 16 bytes
PAIR_SEEN     = $0340   ; 16 bytes (128-bit pair feature bitset)
PAIR_DENSE    = $0350   ; 8 bytes i8
PAIR_SCORE    = $0360   ; 5 words i16 (10 B)

; Decoded entity arrays (up to 6 entities)
ENT_CONCEPT   = $0380   ; 6 bytes
ENT_COUNT     = $0388   ; 6 bytes
ENT_REL       = $0390   ; 6 bytes
ENT_TGT       = $0398   ; 6 bytes
ENT_NEAR      = $03a0   ; 6 bytes
; Candidate edges (up to 6)
EDGE_MARGIN   = $03a8   ; 6 words i16 (12 B)
EDGE_SRC      = $03b4   ; 6 bytes (entity index 0..5)
EDGE_REL      = $03ba   ; 6 bytes (1..4)
EDGE_TGT      = $03c0   ; 6 bytes (target concept 0..22)
; Sort scratch (up to 23 concepts)
CAND_CON      = $03c8   ; 24 bytes
CART_ORD      = $03e0   ; 8 bytes (entity indices in cart_order)
CART_RANK     = $03e8   ; 8 bytes
CART_POS      = $03f0   ; 8 bytes (ent idx -> cart pos)

OUT_LOGITS    = $0400   ; 104 words i16 (208 B)
PLAN_OUT      = $0500   ; canonical typed plan bytes (up to 34 B)
COMP_REC_OUT  = $0540   ; 108-byte Scene Composer WRAM record ($0540..$05ab)
T3_TBL        = $0600   ; 8 groups * 64 B = 512 B ($0600..$07ff)

; ---------------------------------------------------------------- ROM Bank 1 layout
DATA_BANK     = $01
DATA_BASE     = $018000
EMB_BASE      = $018010 ; 256 * 24 = 6144 B
VT_BASE       = $019810 ; 256 * 23 = 5888 B
VBIAS_BASE    = $01af10 ; 23 * 2 = 46 B
W1_T3_BASE    = $01af40 ; 24 * 8 = 192 B
B1_BASE       = $01b000 ; 24 * 2 = 48 B
WHEAD_T3_BASE = $01b030 ; 104 * 8 = 832 B
BHEAD_BASE    = $01b370 ; 104 * 2 = 208 B
PAIR_W_BASE   = $01b440 ; 5 * 128 = 640 B
PAIR_B_BASE   = $01b6c0 ; 5 * 2 = 10 B
PAIR_D_BASE   = $01b6d0 ; 5 * 8 = 40 B
SYN_BASE      = $01b700 ; up to 128 * 16 = 2048 B
KIT_MASK_BASE = $01bf00 ; 3 * 4 = 12 B
CNT_IDX_BASE  = $01bf10 ; 23 B
REL_OK_BASE   = $01bf30 ; 23 * 23 = 529 B
GAL_FLG_BASE  = $01c150 ; 23 B
SKY_FLG_BASE  = $01c170 ; 23 B

; ---------------------------------------------------------------- ROM Bank 2 caption slot
CAP_BASE      = $028000
CAP_FLAGS_ADR = $02800c
CAP_LEN_ADR   = $02800d
CAP_TEXT_ADR  = $02800e

; Constants
NCON          = 23
SLOTS         = 6
MAX_OBJ       = 8
K_MOON        = 6
K_SUN         = 7
ROOM          = 2
NO_TARGET     = $ff
R_NEARWATER   = 5

.segment "CODE"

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
    lda #0
    tcd
    phk
    plb

    ; Canary + zero status
    lda #CANARY_VAL
    sta a:CANARY_ADDR
    stz a:STATUS_DONE
    stz a:W_FRAMES
    stz a:W_NFEATS
    stz a:W_NWORDS
    stz a:W_CANCEL_SEEN
    stz a:W_NMI_ON
    stz a:W_PAD_B

    sep #$20
    .a8
    lda #$8f
    sta INIDISP
    ppu_quiet
    stz NMITIMEN
    stz HDMAEN

    ; Clear outputs $0500..$05ff
    rep #$20
    .a16
    ldx #0
@clr_out:
    stz a:PLAN_OUT,x
    inx
    inx
    cpx #$0100
    bne @clr_out

    ; Read header metadata and caption flags
    lda f:DATA_BASE+15
    and #$00ff
    sta z:DP_N_SYN
    lda f:CAP_FLAGS_ADR
    and #$00ff
    sta z:DP_CAP_FL
    lda f:CAP_LEN_ADR
    and #$00ff
    cmp #65
    bcc :+
    lda #64
:   sta z:DP_CAP_LEN

    ; Optional live Mode 1 + NMI + joypad polling (bit 0 of CAP_FLAGS)
    lda z:DP_CAP_FL
    and #$0001
    beq @no_nmi
    sep #$20
    .a8
    lda #$01
    sta BGMODE
    lda #$0f
    sta INIDISP
    lda #$01
    sta a:W_NMI_ON
    lda #$81                ; NMI + auto-joypad
    sta NMITIMEN
    rep #$20
    .a16
    cli
@no_nmi:

    ; Stage 1: Tokenize + feature extraction
    jsr extract_features
    sep #$20
    .a8
    lda #1
    sta a:STATUS_STAGE
    rep #$20
    .a16
    jsr check_cancel
    bcc :+
    jmp @cancelled
:

    ; Stage 2: Embedding sum + concept votes + concept localization
    jsr embed_and_vote
    sep #$20
    .a8
    lda #2
    sta a:STATUS_STAGE
    rep #$20
    .a16
    ; Deterministic cancel injection when CAP_FLAGS bit 1 set
    lda z:DP_CAP_FL
    and #$0002
    beq :+
    lda #1
    sta a:W_PAD_B
:   jsr check_cancel
    bcc :+
    jmp @cancelled
:

    ; Stage 3: T3 hidden layer (24 x 24)
    lda #Q0
    sta z:DP_INP
    jsr t3_build_tables
    jsr run_hidden_t3
    sep #$20
    .a8
    lda #3
    sta a:STATUS_STAGE
    rep #$20
    .a16
    jsr check_cancel
    bcc :+
    jmp @cancelled
:

    ; Stage 4: T3 output heads (104 x 24)
    lda #Q1
    sta z:DP_INP
    jsr t3_build_tables
    jsr run_heads_t3
    sep #$20
    .a8
    lda #4
    sta a:STATUS_STAGE
    rep #$20
    .a16
    jsr check_cancel
    bcc :+
    jmp @cancelled
:

    ; Stage 5: Legality-masked decode + pairwise relation scorer + record pack
    jsr decode_and_pack
    sep #$20
    .a8
    lda #5
    sta a:STATUS_STAGE
    lda #1
    sta a:STATUS_DONE
    bra @halt

@cancelled:
    sep #$20
    .a8
    lda #1
    sta a:W_CANCEL_SEEN
    lda #3
    sta a:STATUS_DONE

@halt:
    .a8
    stz NMITIMEN
    sei
@spin:
    wai
    bra @spin
.endproc

; ---------------------------------------------------------------- NMI (Mode-7 safe)
.proc nmi
    rep #$30
    .a16
    .i16
    pha
    phx
    phy
    sep #$20
    .a8
    lda f:REG_RDNMI
    lda a:W_NMI_ON
    beq @done
    rep #$20
    .a16
    inc a:W_FRAMES
    ; Wait >= 384 master clocks past VBlank start for auto-joypad to begin, then wait until done.
    ldx #16
@joy_dly:
    dex
    bne @joy_dly
@wait_joy:
    lda f:REG_HVBJOY
    and #$0001
    bne @wait_joy
    lda f:REG_JOY1L
    and #$8000
    beq @done
    lda #1
    sta a:W_PAD_B
@done:
    rep #$30
    .a16
    .i16
    ply
    plx
    pla
    rti
.endproc

.proc irq
    rti
.endproc

; Returns C=1 if cancel requested.
.proc check_cancel
    .a16
    .i16
    lda a:W_PAD_B
    beq @no
    sec
    rts
@no:
    clc
    rts
.endproc

; ---------------------------------------------------------------- DJB16 hash helpers
; A = h (16-bit), DP_BYTE = next byte (0..255). Returns A = ((h<<5)+h)^DP_BYTE.
.proc djb_step
    .a16
    .i16
    sta z:DP_TMP0
    asl a
    asl a
    asl a
    asl a
    asl a
    clc
    adc z:DP_TMP0
    eor z:DP_BYTE
    rts
.endproc

; Initialize hash with kind byte in A (low 8 bits).
.proc djb_init
    .a16
    .i16
    and #$00ff
    sta z:DP_BYTE
    lda #5381
    jmp djb_step
.endproc

; Feed caption word at index X (0..15) into DP_HASH. Preserves X.
.proc djb_feed_word
    .a16
    .i16
    phx
    lda a:WORDS_LEN,x
    and #$00ff
    sta z:DP_TMP2
    beq @done
    lda a:WORDS_OFF,x
    and #$00ff
    tax
@loop:
    lda f:CAP_TEXT_ADR,x
    and #$00ff
    sta z:DP_BYTE
    lda z:DP_HASH
    jsr djb_step
    sta z:DP_HASH
    inx
    dec z:DP_TMP2
    bne @loop
@done:
    plx
    rts
.endproc

; Feed space byte ($20) into DP_HASH.
.proc djb_feed_space
    .a16
    .i16
    lda #$0020
    sta z:DP_BYTE
    lda z:DP_HASH
    jsr djb_step
    sta z:DP_HASH
    rts
.endproc

; Feed class token "#<dec>" for concept ID in A (0..22) into DP_HASH.
.proc djb_feed_class
    .a16
    .i16
    pha
    lda #'#'
    sta z:DP_BYTE
    lda z:DP_HASH
    jsr djb_step
    sta z:DP_HASH
    pla
    cmp #10
    bcc @ones
    ; Tens digit: '1' or '2'
    cmp #20
    bcc @tens1
    sec
    sbc #20
    pha
    lda #'2'
    bra @emit_t
@tens1:
    sec
    sbc #10
    pha
    lda #'1'
@emit_t:
    sta z:DP_BYTE
    lda z:DP_HASH
    jsr djb_step
    sta z:DP_HASH
    pla
@ones:
    clc
    adc #'0'
    sta z:DP_BYTE
    lda z:DP_HASH
    jsr djb_step
    sta z:DP_HASH
    rts
.endproc

; Fold DP_HASH into 8-bit bucket in 32..255 (reserving 0..31 for collision-free class IDs).
.proc djb_fold8
    .a16
    .i16
    lda z:DP_HASH
    xba
    eor z:DP_HASH
    and #$00ff
    cmp #32
    bcs :+
    ora #32
:   rts
.endproc

; Fold DP_HASH into 7-bit pair bucket (0..127).
.proc djb_fold7
    .a16
    .i16
    lda z:DP_HASH
    xba
    eor z:DP_HASH
    and #$007f
    rts
.endproc

; Set bit A (0..255) in FEAT_SEEN[32].
.proc set_feat_bit
    .a16
    .i16
    and #$00ff
    sta z:DP_TMP1
    lsr a
    lsr a
    lsr a
    tax
    lda z:DP_TMP1
    and #$0007
    tay
    lda #1
@sh:
    cpy #0
    beq @apply
    asl a
    dey
    bra @sh
@apply:
    sep #$20
    .a8
    ora a:FEAT_SEEN,x
    sta a:FEAT_SEEN,x
    rep #$20
    .a16
    rts
.endproc

; Set bit A (0..127) in PAIR_SEEN[16].
.proc set_pair_bit
    .a16
    .i16
    and #$007f
    sta z:DP_TMP1
    lsr a
    lsr a
    lsr a
    tax
    lda z:DP_TMP1
    and #$0007
    tay
    lda #1
@sh:
    cpy #0
    beq @apply
    asl a
    dey
    bra @sh
@apply:
    sep #$20
    .a8
    ora a:PAIR_SEEN,x
    sta a:PAIR_SEEN,x
    rep #$20
    .a16
    rts
.endproc

; Check if word at (CAP_TEXT + DP_TMP0, len DP_TMP1) is "A", "AN", or "THE".
; Returns C=1 if article.
.proc is_article
    .a16
    .i16
    ldx z:DP_TMP0
    lda z:DP_TMP1
    cmp #1
    bne @chk2
    lda f:CAP_TEXT_ADR,x
    and #$00ff
    cmp #'A'
    beq @yes
    clc
    rts
@chk2:
    cmp #2
    bne @chk3
    lda f:CAP_TEXT_ADR,x
    cmp #$4e41              ; "AN" little-endian ('A' lo, 'N' hi)
    beq @yes
    clc
    rts
@chk3:
    cmp #3
    bne @no
    lda f:CAP_TEXT_ADR,x
    cmp #$4854              ; "TH"
    bne @no
    lda f:CAP_TEXT_ADR+2,x
    and #$00ff
    cmp #'E'
    beq @yes
@no:
    clc
    rts
@yes:
    sec
    rts
.endproc

; Look up word at index DP_IDX in SYN_BASE (N_SYN entries x 16 B).
; Returns concept 0..22 or $FF in A.
.proc lookup_syn
    .a16
    .i16
    lda z:DP_N_SYN
    bne :+
    lda #$00ff
    rts
:   ldx z:DP_IDX
    lda a:WORDS_OFF,x
    and #$00ff
    sta z:DP_TMP3           ; cap offset
    lda a:WORDS_LEN,x
    and #$00ff
    cmp #15
    bcc :+
    lda #$00ff
    rts
:   sta z:DP_TMP4           ; word len (1..14)
    stz z:DP_JDX            ; entry index 0..N_SYN-1
    stz z:DP_TMP5           ; entry byte offset (j * 16)
@entry:
    lda z:DP_JDX
    cmp z:DP_N_SYN
    bcc :+
    lda #$00ff
    rts
:   ldy #0
    ldx z:DP_TMP5
@cmp_ch:
    cpy z:DP_TMP4
    beq @chk_nul
    phx
    tya
    clc
    adc z:DP_TMP3
    tax
    lda f:CAP_TEXT_ADR,x
    and #$00ff
    sta z:DP_BYTE
    plx
    lda f:SYN_BASE,x
    and #$00ff
    cmp z:DP_BYTE
    bne @next_e
    inx
    iny
    bra @cmp_ch
@chk_nul:
    lda f:SYN_BASE,x
    and #$00ff
    bne @next_e
    ; Match! Read concept byte at entry + 15.
    lda z:DP_TMP5
    clc
    adc #15
    tax
    lda f:SYN_BASE,x
    and #$00ff
    rts
@next_e:
    lda z:DP_TMP5
    clc
    adc #16
    sta z:DP_TMP5
    inc z:DP_JDX
    bra @entry
.endproc

; ---------------------------------------------------------------- Stage 1: features
.proc extract_features
    .a16
    .i16
    ; Clear FEAT_SEEN[32]
    ldx #0
@clr:
    stz a:FEAT_SEEN,x
    inx
    inx
    cpx #32
    bne @clr

    ; Tokenize CAP_TEXT into content words (drop A/AN/THE), max 16 words.
    stz a:W_NWORDS
    stz z:DP_IDX            ; char cursor
@skip_sp:
    lda z:DP_IDX
    cmp z:DP_CAP_LEN
    bcs @tok_done
    tax
    lda f:CAP_TEXT_ADR,x
    and #$00ff
    beq @tok_done
    cmp #' '
    bne @start_w
    inc z:DP_IDX
    bra @skip_sp
@start_w:
    lda z:DP_IDX
    sta z:DP_TMP0           ; word start
@scan_w:
    lda z:DP_IDX
    cmp z:DP_CAP_LEN
    bcs @end_w
    tax
    lda f:CAP_TEXT_ADR,x
    and #$00ff
    beq @end_w
    cmp #' '
    beq @end_w
    inc z:DP_IDX
    bra @scan_w
@end_w:
    lda z:DP_IDX
    sec
    sbc z:DP_TMP0
    sta z:DP_TMP1           ; word len
    beq @skip_sp
    jsr is_article
    bcs @skip_sp
    lda a:W_NWORDS
    cmp #16
    bcs @tok_done
    tax
    sep #$20
    .a8
    lda z:DP_TMP0
    sta a:WORDS_OFF,x
    lda z:DP_TMP1
    sta a:WORDS_LEN,x
    rep #$20
    .a16
    inc a:W_NWORDS
    bra @skip_sp

@tok_done:
    ; Look up synonym classes and emit U, B, C, D features.
    stz z:DP_IDX
@cls_lp:
    lda z:DP_IDX
    cmp a:W_NWORDS
    bcs @feat_lp_init
    jsr lookup_syn
    ldx z:DP_IDX
    sep #$20
    .a8
    sta a:WORDS_CLS,x
    rep #$20
    .a16
    inc z:DP_IDX
    bra @cls_lp

@feat_lp_init:
    stz z:DP_IDX
@feat_lp:
    lda z:DP_IDX
    cmp a:W_NWORDS
    bcc :+
    jmp @trail_end
:
    ; 1) Unigram U:w
    lda #'U'
    jsr djb_init
    sta z:DP_HASH
    ldx z:DP_IDX
    jsr djb_feed_word
    jsr djb_fold8
    ldx z:DP_IDX
    sep #$20
    .a8
    sta a:WORD_UBUCK,x
    rep #$20
    .a16
    jsr set_feat_bit

    ; 2) Bigram B:prev:w
    lda #'B'
    jsr djb_init
    sta z:DP_HASH
    lda z:DP_IDX
    bne @b_prev
    lda #'^'
    sta z:DP_BYTE
    lda z:DP_HASH
    jsr djb_step
    sta z:DP_HASH
    bra @b_cur
@b_prev:
    dec a
    tax
    jsr djb_feed_word
@b_cur:
    jsr djb_feed_space
    ldx z:DP_IDX
    jsr djb_feed_word
    jsr djb_fold8
    jsr set_feat_bit

    ; 3) Class unigram bucket = concept ID directly (0..22, collision-free!)
    ldx z:DP_IDX
    lda a:WORDS_CLS,x
    and #$00ff
    cmp #$00ff
    beq @no_cls_u
    sep #$20
    .a8
    sta a:WORD_CBUCK,x
    rep #$20
    .a16
    jsr set_feat_bit
@no_cls_u:

    ; 4) Class bigram D:ptok:ctok if cur mapped or (i>0 and prev mapped)
    ldx z:DP_IDX
    lda a:WORDS_CLS,x
    and #$00ff
    cmp #$00ff
    bne @do_d
    lda z:DP_IDX
    beq @next_feat
    dec a
    tax
    lda a:WORDS_CLS,x
    and #$00ff
    cmp #$00ff
    beq @next_feat
@do_d:
    lda #'D'
    jsr djb_init
    sta z:DP_HASH
    lda z:DP_IDX
    bne @d_prev
    lda #'^'
    sta z:DP_BYTE
    lda z:DP_HASH
    jsr djb_step
    sta z:DP_HASH
    bra @d_cur
@d_prev:
    dec a
    tax
    lda a:WORDS_CLS,x
    and #$00ff
    cmp #$00ff
    beq @d_prev_w
    jsr djb_feed_class
    bra @d_cur
@d_prev_w:
    jsr djb_feed_word
@d_cur:
    jsr djb_feed_space
    ldx z:DP_IDX
    lda a:WORDS_CLS,x
    and #$00ff
    cmp #$00ff
    beq @d_cur_w
    jsr djb_feed_class
    bra @d_fin
@d_cur_w:
    jsr djb_feed_word
@d_fin:
    jsr djb_fold8
    jsr set_feat_bit

@next_feat:
    inc z:DP_IDX
    jmp @feat_lp

@trail_end:
    ; End bigrams B:last:$ and D:last_tok:$ if NWORDS > 0
    lda a:W_NWORDS
    beq @count_feats
    dec a
    sta z:DP_IDX
    lda #'B'
    jsr djb_init
    sta z:DP_HASH
    ldx z:DP_IDX
    jsr djb_feed_word
    jsr djb_feed_space
    lda #'$'
    sta z:DP_BYTE
    lda z:DP_HASH
    jsr djb_step
    sta z:DP_HASH
    jsr djb_fold8
    jsr set_feat_bit

    ldx z:DP_IDX
    lda a:WORDS_CLS,x
    and #$00ff
    cmp #$00ff
    beq @count_feats
    pha
    lda #'D'
    jsr djb_init
    sta z:DP_HASH
    pla
    jsr djb_feed_class
    jsr djb_feed_space
    lda #'$'
    sta z:DP_BYTE
    lda z:DP_HASH
    jsr djb_step
    sta z:DP_HASH
    jsr djb_fold8
    jsr set_feat_bit

@count_feats:
    ; Count active bits in FEAT_SEEN[32] -> W_NFEATS
    stz a:W_NFEATS
    ldx #0
@cnt_b:
    lda a:FEAT_SEEN,x
    and #$00ff
    ldy #8
@cnt_bit:
    lsr a
    bcc :+
    inc a:W_NFEATS
:   dey
    bne @cnt_bit
    inx
    cpx #32
    bne @cnt_b
    rts
.endproc

; Sign-extend low 8 bits of A into 16-bit signed A (sets Z and N from result).
.proc sext8
    .a16
    .i16
    and #$00ff
    bit #$0080
    beq :+
    ora #$ff00
:   cmp #0
    rts
.endproc

; ---------------------------------------------------------------- Stage 2: embed + votes + localize
.proc embed_and_vote
    .a16
    .i16
    ; Zero X0_ACC[24]
    ldx #0
@clr_x:
    stz a:X0_ACC,x
    inx
    inx
    cpx #48
    bne @clr_x

    ; Init VSCORE[23] to -256 sentinel ($ff00) so max-pool over i8 [-128..127] never overflows
    ldx #0
@init_v:
    lda #$ff00
    sta a:VSCORE,x
    inx
    inx
    cpx #46
    bne @init_v

    ; Walk all 256 bucket bits in FEAT_SEEN[32].
    stz z:DP_IDX            ; bucket 0..255
    stz z:DP_TMP4           ; emb row offset = bucket * 24
    stz z:DP_TMP5           ; vt row offset  = bucket * 23
@buck_lp:
    ; Test bit DP_IDX in FEAT_SEEN
    lda z:DP_IDX
    lsr a
    lsr a
    lsr a
    tax
    lda a:FEAT_SEEN,x
    and #$00ff
    sta z:DP_TMP0
    lda z:DP_IDX
    and #$0007
    tay
    lda z:DP_TMP0
@sh_t:
    cpy #0
    beq @chk_t
    lsr a
    dey
    bra @sh_t
@chk_t:
    and #$0001
    bne :+
    jmp @next_buck
:
    ; Active bucket! Add EMB_BASE[bucket*24 + d] into X0_ACC[d]
    ldx z:DP_TMP4
    ldy #0
@add_e:
    lda f:EMB_BASE,x
    jsr sext8
    clc
    adc a:X0_ACC,y
    sta a:X0_ACC,y
    inx
    iny
    iny
    cpy #48
    bne @add_e

    ; Max-pool VT_BASE[bucket*23 + c] into VSCORE[c]
    ldx z:DP_TMP5
    ldy #0
@max_v:
    lda f:VT_BASE,x
    jsr sext8
    ; Signed compare A > VSCORE[y]
    sec
    sbc a:VSCORE,y
    bvc :+
    eor #$8000
:   bmi @keep_v
    beq @keep_v
    lda f:VT_BASE,x
    jsr sext8
    sta a:VSCORE,y
@keep_v:
    inx
    iny
    iny
    cpy #46
    bne @max_v

@next_buck:
    lda z:DP_TMP4
    clc
    adc #24
    sta z:DP_TMP4
    lda z:DP_TMP5
    clc
    adc #23
    sta z:DP_TMP5
    inc z:DP_IDX
    lda z:DP_IDX
    cmp #256
    bcs :+
    jmp @buck_lp
:
    ; Add VBIAS[c] to VSCORE[c] (if VSCORE was untouched $ff00, treat max as 0).
    ldx #0
@fin_v:
    lda a:VSCORE,x
    cmp #$ff00
    bne :+
    lda #0
:   clc
    adc f:VBIAS_BASE,x
    sta a:VSCORE,x
    inx
    inx
    cpx #46
    bne @fin_v

    ; Quantize X0_ACC[d] >> 1 (arithmetic shift), clamp [-127, 127] -> Q0[d].
    ldx #0
    ldy #0
@q0_lp:
    lda a:X0_ACC,x
    cmp #$8000              ; C = sign bit
    ror a                   ; arithmetic right shift 1
    ; Clamp to [-127, +127]
    bit #$8000
    bne @q0_neg
    cmp #127
    bcc @q0_st
    lda #127
    bra @q0_st
@q0_neg:
    cmp #$ff81              ; -127
    bcs @q0_st
    lda #$ff81
@q0_st:
    sep #$20
    .a8
    sta a:Q0,y
    rep #$20
    .a16
    iny
    inx
    inx
    cpy #24
    bne @q0_lp

    ; Localize each concept c in 0..22 to caption word index 0..NWORDS-1 (or $FF).
    stz z:DP_IDX            ; concept c
@loc_c:
    lda #$00ff
    sta z:DP_BEST_T         ; best word index
    stz z:DP_BEST_M         ; best score (must be > 0)
    stz z:DP_JDX            ; word index i
@loc_w:
    lda z:DP_JDX
    cmp a:W_NWORDS
    bcs @loc_store
    ; Score = VT[WORD_UBUCK[i]][c]; if WORDS_CLS[i] != $FF, max with VT[WORD_CBUCK[i]][c],
    ; and if WORDS_CLS[i] == c, add +64.
    ldx z:DP_JDX
    lda a:WORD_UBUCK,x
    and #$00ff
    jsr mul23               ; A = bucket * 23
    clc
    adc z:DP_IDX
    tax
    lda f:VT_BASE,x
    jsr sext8
    sta z:DP_TMP1           ; score

    ldx z:DP_JDX
    lda a:WORDS_CLS,x
    and #$00ff
    cmp #$00ff
    beq @loc_cmp
    sta z:DP_TMP2           ; mapped class
    lda a:WORD_CBUCK,x
    and #$00ff
    jsr mul23
    clc
    adc z:DP_IDX
    tax
    lda f:VT_BASE,x
    jsr sext8
    sta z:DP_TMP3
    ; if DP_TMP3 > DP_TMP1 (signed), DP_TMP1 = DP_TMP3
    sec
    sbc z:DP_TMP1
    bvc :+
    eor #$8000
:   bmi @chk_exact_cls
    beq @chk_exact_cls
    lda z:DP_TMP3
    sta z:DP_TMP1
@chk_exact_cls:
    lda z:DP_TMP2
    cmp z:DP_IDX
    bne @loc_cmp
    lda z:DP_TMP1
    clc
    adc #64
    sta z:DP_TMP1
@loc_cmp:
    ; Signed compare DP_TMP1 > DP_BEST_M
    lda z:DP_TMP1
    sec
    sbc z:DP_BEST_M
    bvc :+
    eor #$8000
:   bmi @loc_next_w
    beq @loc_next_w
    lda z:DP_TMP1
    sta z:DP_BEST_M
    lda z:DP_JDX
    sta z:DP_BEST_T
@loc_next_w:
    inc z:DP_JDX
    bra @loc_w
@loc_store:
    ldx z:DP_IDX
    sep #$20
    .a8
    lda z:DP_BEST_T
    sta a:WORD_POS,x
    rep #$20
    .a16
    inc z:DP_IDX
    lda z:DP_IDX
    cmp #NCON
    bcs :+
    jmp @loc_c
:   rts
.endproc

; Multiply A (0..255) by 23 = 16 + 4 + 2 + 1 without hardware multiplier.
.proc mul23
    .a16
    .i16
    sta z:DP_TMP0           ; x
    asl a                   ; 2x
    sta z:DP_TMP3
    clc
    adc z:DP_TMP0           ; 3x
    sta z:DP_TMP0           ; 3x
    lda z:DP_TMP3
    asl a                   ; 4x
    clc
    adc z:DP_TMP0           ; 7x
    sta z:DP_TMP0
    lda z:DP_TMP3
    asl a
    asl a
    asl a                   ; 16x
    clc
    adc z:DP_TMP0           ; 23x
    rts
.endproc

; ---------------------------------------------------------------- T3 LUT builder (8 groups of 3)
; Builds 8 x 27-entry i16 tables at T3_TBL ($0600, stride 64 B) from 24 i8 bytes at (DP_INP).
.proc t3_build_tables
    .a16
    .i16
    stz z:DP_IDX            ; group g = 0..7
    stz z:DP_STRIDE         ; g * 64
    lda z:DP_INP
    sta z:DP_TMP5           ; cursor into input bytes
@grp:
    ; Load a, b, c (signed 16-bit) and populate DP_TA/TB/TC = {-v, 0, +v}
    ldx z:DP_TMP5
    lda a:$0000,x
    jsr sext8
    sta z:DP_TA+4
    eor #$ffff
    inc a
    sta z:DP_TA
    stz z:DP_TA+2

    lda a:$0001,x
    jsr sext8
    sta z:DP_TB+4
    eor #$ffff
    inc a
    sta z:DP_TB
    stz z:DP_TB+2

    lda a:$0002,x
    jsr sext8
    sta z:DP_TC+4
    eor #$ffff
    inc a
    sta z:DP_TC
    stz z:DP_TC+2

    lda z:DP_TMP5
    clc
    adc #3
    sta z:DP_TMP5

    ; Triple loop i0, i1, i2 in {0, 2, 4} -> 27 entries at T3_TBL + DP_STRIDE
    ldy z:DP_STRIDE
    stz z:DP_TMP0           ; i0
@l0:
    stz z:DP_TMP1           ; i1
@l1:
    stz z:DP_TMP2           ; i2
@l2:
    ldx z:DP_TMP0
    lda z:DP_TA,x
    ldx z:DP_TMP1
    clc
    adc z:DP_TB,x
    ldx z:DP_TMP2
    clc
    adc z:DP_TC,x
    sta a:T3_TBL,y
    iny
    iny
    lda z:DP_TMP2
    clc
    adc #2
    sta z:DP_TMP2
    cmp #6
    bcc @l2
    lda z:DP_TMP1
    clc
    adc #2
    sta z:DP_TMP1
    cmp #6
    bcc @l1
    lda z:DP_TMP0
    clc
    adc #2
    sta z:DP_TMP0
    cmp #6
    bcc @l0

    lda z:DP_STRIDE
    clc
    adc #64
    sta z:DP_STRIDE
    inc z:DP_IDX
    lda z:DP_IDX
    cmp #8
    bcs :+
    jmp @grp
:   rts
.endproc

; ---------------------------------------------------------------- Stage 3: T3 hidden layer (24x24)
.proc run_hidden_t3
    .a16
    .i16
    stz z:DP_ROW            ; row 0..23
    stz z:DP_TMP4           ; row * 8
@row:
    lda z:DP_ROW
    asl a
    tax
    lda f:B1_BASE,x
    sta z:DP_ACC

    ldx z:DP_TMP4
    ; Unrolled 8 groups of 3 using pre-doubled code bytes in W1_T3_BASE.
    lda f:W1_T3_BASE+0,x
    and #$00ff
    tay
    lda z:DP_ACC
    clc
    adc a:T3_TBL+0,y
    sta z:DP_ACC

    lda f:W1_T3_BASE+1,x
    and #$00ff
    tay
    lda z:DP_ACC
    clc
    adc a:T3_TBL+64,y
    sta z:DP_ACC

    lda f:W1_T3_BASE+2,x
    and #$00ff
    tay
    lda z:DP_ACC
    clc
    adc a:T3_TBL+128,y
    sta z:DP_ACC

    lda f:W1_T3_BASE+3,x
    and #$00ff
    tay
    lda z:DP_ACC
    clc
    adc a:T3_TBL+192,y
    sta z:DP_ACC

    lda f:W1_T3_BASE+4,x
    and #$00ff
    tay
    lda z:DP_ACC
    clc
    adc a:T3_TBL+256,y
    sta z:DP_ACC

    lda f:W1_T3_BASE+5,x
    and #$00ff
    tay
    lda z:DP_ACC
    clc
    adc a:T3_TBL+320,y
    sta z:DP_ACC

    lda f:W1_T3_BASE+6,x
    and #$00ff
    tay
    lda z:DP_ACC
    clc
    adc a:T3_TBL+384,y
    sta z:DP_ACC

    lda f:W1_T3_BASE+7,x
    and #$00ff
    tay
    lda z:DP_ACC
    clc
    adc a:T3_TBL+448,y

    ; ReLU + >> 3 clamped to 0..127 -> Q1[row]
    bit #$8000
    beq @pos
    lda #0
    bra @st
@pos:
    lsr a
    lsr a
    lsr a
    cmp #127
    bcc @st
    lda #127
@st:
    ldx z:DP_ROW
    sep #$20
    .a8
    sta a:Q1,x
    rep #$20
    .a16

    lda z:DP_TMP4
    clc
    adc #8
    sta z:DP_TMP4
    inc z:DP_ROW
    lda z:DP_ROW
    cmp #24
    bcs :+
    jmp @row
:   rts
.endproc

; ---------------------------------------------------------------- Stage 4: T3 head layer (104x24)
.proc run_heads_t3
    .a16
    .i16
    stz z:DP_ROW            ; row 0..103
    stz z:DP_TMP4           ; row * 8
@row:
    lda z:DP_ROW
    asl a
    tax
    lda f:BHEAD_BASE,x
    sta z:DP_ACC

    ldx z:DP_TMP4
    lda f:WHEAD_T3_BASE+0,x
    and #$00ff
    tay
    lda z:DP_ACC
    clc
    adc a:T3_TBL+0,y
    sta z:DP_ACC

    lda f:WHEAD_T3_BASE+1,x
    and #$00ff
    tay
    lda z:DP_ACC
    clc
    adc a:T3_TBL+64,y
    sta z:DP_ACC

    lda f:WHEAD_T3_BASE+2,x
    and #$00ff
    tay
    lda z:DP_ACC
    clc
    adc a:T3_TBL+128,y
    sta z:DP_ACC

    lda f:WHEAD_T3_BASE+3,x
    and #$00ff
    tay
    lda z:DP_ACC
    clc
    adc a:T3_TBL+192,y
    sta z:DP_ACC

    lda f:WHEAD_T3_BASE+4,x
    and #$00ff
    tay
    lda z:DP_ACC
    clc
    adc a:T3_TBL+256,y
    sta z:DP_ACC

    lda f:WHEAD_T3_BASE+5,x
    and #$00ff
    tay
    lda z:DP_ACC
    clc
    adc a:T3_TBL+320,y
    sta z:DP_ACC

    lda f:WHEAD_T3_BASE+6,x
    and #$00ff
    tay
    lda z:DP_ACC
    clc
    adc a:T3_TBL+384,y
    sta z:DP_ACC

    lda f:WHEAD_T3_BASE+7,x
    and #$00ff
    tay
    lda z:DP_ACC
    clc
    adc a:T3_TBL+448,y

    pha
    lda z:DP_ROW
    asl a
    tax
    pla
    sta a:OUT_LOGITS,x

    lda z:DP_TMP4
    clc
    adc #8
    sta z:DP_TMP4
    inc z:DP_ROW
    lda z:DP_ROW
    cmp #104
    bcs :+
    jmp @row
:   rts
.endproc

; ---------------------------------------------------------------- Argmax helper
; Input: X = byte offset into OUT_LOGITS, Y = count (2 or 3).
; Returns index (0..Y-1) in A (signed comparison, ties pick smaller index).
.proc argmax_logits
    .a16
    .i16
    lda a:OUT_LOGITS,x
    sta z:DP_BEST_M
    stz z:DP_BEST_R
    lda #1
    sta z:DP_TMP0
    inx
    inx
@lp:
    lda z:DP_TMP0
    cmp z:DP_TMP2
    bcs @done
    lda a:OUT_LOGITS,x
    sec
    sbc z:DP_BEST_M
    bvc :+
    eor #$8000
:   bmi @nxt
    beq @nxt
    lda a:OUT_LOGITS,x
    sta z:DP_BEST_M
    lda z:DP_TMP0
    sta z:DP_BEST_R
@nxt:
    inx
    inx
    inc z:DP_TMP0
    bra @lp
@done:
    lda z:DP_BEST_R
    rts
.endproc

; Check if concept A (0..22) is in KIT_MASK[DP_KIT]. Returns C=1 if yes.
.proc in_kit_mask
    .a16
    .i16
    sta z:DP_TMP0
    lda z:DP_KIT
    asl a
    asl a
    tax
    lda z:DP_TMP0
    cmp #16
    bcs @hi
    lda f:KIT_MASK_BASE,x
    bra @shift
@hi:
    lda f:KIT_MASK_BASE+2,x
    pha
    lda z:DP_TMP0
    sec
    sbc #16
    sta z:DP_TMP0
    pla
@shift:
    ldy z:DP_TMP0
@sh:
    cpy #0
    beq @tst
    lsr a
    dey
    bra @sh
@tst:
    and #$0001
    beq @no
    sec
    rts
@no:
    clc
    rts
.endproc

; Score one ordered pair (DP_SRC_C, DP_TGT_C) with legal mask DP_LMASK -> PAIR_SCORE[0..4].
.proc score_pair_native
    .a16
    .i16
    ; Clear PAIR_SEEN[16] and PAIR_DENSE[8]
    ldx #0
@clr_p:
    stz a:PAIR_SEEN,x
    inx
    inx
    cpx #16
    bne @clr_p
    ldx #0
@clr_d:
    stz a:PAIR_DENSE,x
    inx
    inx
    cpx #8
    bne @clr_d

    ; Intercept bucket 0
    lda #0
    jsr set_pair_bit

    ; Fill legal relation mask dense features [0..3]
    ldx #0
    lda z:DP_LMASK
    lsr a                   ; bit 1 -> bit 0
@l_lp:
    pha
    and #$0001
    beq @l_no
    lda #2
    bra @l_st
@l_no:
    lda #$fffe              ; -2
@l_st:
    sep #$20
    .a8
    sta a:PAIR_DENSE,x
    rep #$20
    .a16
    pla
    lsr a
    inx
    cpx #4
    bne @l_lp

    ; Look up WORD_POS[DP_SRC_C] and WORD_POS[DP_TGT_C]
    ldx z:DP_SRC_C
    lda a:WORD_POS,x
    and #$00ff
    sta z:DP_TMP0           ; ps
    ldx z:DP_TGT_C
    lda a:WORD_POS,x
    and #$00ff
    sta z:DP_TMP1           ; pt

    cmp #$00ff
    bne :+
    jmp @unloc
:   lda z:DP_TMP0
    cmp #$00ff
    bne :+
    jmp @unloc
:   cmp z:DP_TMP1
    bne :+
    jmp @unloc
:
    bcc @fwd
    ; Reverse: pt < ps
    lda #'R'
    sta z:DP_DIR
    lda z:DP_TMP1
    sta z:DP_LO
    lda z:DP_TMP0
    sta z:DP_HI
    sep #$20
    .a8
    lda #0
    sta a:PAIR_DENSE+4
    lda #2
    sta a:PAIR_DENSE+5
    rep #$20
    .a16
    bra @span
@fwd:
    lda #'F'
    sta z:DP_DIR
    lda z:DP_TMP0
    sta z:DP_LO
    lda z:DP_TMP1
    sta z:DP_HI
    sep #$20
    .a8
    lda #2
    sta a:PAIR_DENSE+4
    lda #0
    sta a:PAIR_DENSE+5
    rep #$20
    .a16

@span:
    ; Count intervening present concepts strictly between DP_LO and DP_HI
    stz z:DP_INTERV
    stz z:DP_TMP2
@iv_lp:
    lda z:DP_TMP2
    cmp z:DP_NENTS
    bcs @iv_done
    tax
    lda a:ENT_CONCEPT,x
    and #$00ff
    cmp z:DP_SRC_C
    beq @iv_nxt
    cmp z:DP_TGT_C
    beq @iv_nxt
    tax
    lda a:WORD_POS,x
    and #$00ff
    cmp #$00ff
    beq @iv_nxt
    cmp z:DP_LO
    bcc @iv_nxt
    beq @iv_nxt
    cmp z:DP_HI
    bcs @iv_nxt
    lda z:DP_INTERV
    cmp #2
    bcs @iv_nxt
    inc z:DP_INTERV
@iv_nxt:
    inc z:DP_TMP2
    bra @iv_lp
@iv_done:
    lda z:DP_INTERV
    bne @iv_gt0
    sep #$20
    .a8
    lda #2
    sta a:PAIR_DENSE+6
    lda #0
    sta a:PAIR_DENSE+7
    rep #$20
    .a16
    bra @emit_span
@iv_gt0:
    sep #$20
    .a8
    lda #0
    sta a:PAIR_DENSE+6
    lda #2
    sta a:PAIR_DENSE+7
    rep #$20
    .a16

@emit_span:
    ; Hash (DIR, 'D', min(hi-lo, 6)) and (DIR, 'I', interv)
    lda z:DP_HI
    sec
    sbc z:DP_LO
    cmp #6
    bcc :+
    lda #6
:   clc
    adc #'0'
    pha
    lda z:DP_DIR
    jsr djb_init
    sta z:DP_HASH
    lda #'D'
    sta z:DP_BYTE
    lda z:DP_HASH
    jsr djb_step
    sta z:DP_HASH
    pla
    sta z:DP_BYTE
    lda z:DP_HASH
    jsr djb_step
    sta z:DP_HASH
    jsr djb_fold7
    jsr set_pair_bit

    lda z:DP_DIR
    jsr djb_init
    sta z:DP_HASH
    lda #'I'
    sta z:DP_BYTE
    lda z:DP_HASH
    jsr djb_step
    sta z:DP_HASH
    lda z:DP_INTERV
    clc
    adc #'0'
    sta z:DP_BYTE
    lda z:DP_HASH
    jsr djb_step
    sta z:DP_HASH
    jsr djb_fold7
    jsr set_pair_bit

    ; Emit mid words (lo+1 .. hi-1): (DIR, 'M', w) and if interv==0 (DIR, 'Z', w)
    lda z:DP_LO
    inc a
    sta z:DP_KDX
@mid_lp:
    lda z:DP_KDX
    cmp z:DP_HI
    bcs @after_hi
    ; (DIR, 'M', w)
    lda z:DP_DIR
    jsr djb_init
    sta z:DP_HASH
    lda #'M'
    sta z:DP_BYTE
    lda z:DP_HASH
    jsr djb_step
    sta z:DP_HASH
    ldx z:DP_KDX
    jsr djb_feed_word
    jsr djb_fold7
    jsr set_pair_bit

    lda z:DP_INTERV
    bne @mid_bi
    lda z:DP_DIR
    jsr djb_init
    sta z:DP_HASH
    lda #'Z'
    sta z:DP_BYTE
    lda z:DP_HASH
    jsr djb_step
    sta z:DP_HASH
    ldx z:DP_KDX
    jsr djb_feed_word
    jsr djb_fold7
    jsr set_pair_bit
@mid_bi:
    ; Bigram inside mid: (DIR, 'P', w_k, w_{k+1})
    lda z:DP_KDX
    inc a
    cmp z:DP_HI
    bcs @mid_nxt
    lda z:DP_DIR
    jsr djb_init
    sta z:DP_HASH
    lda #'P'
    sta z:DP_BYTE
    lda z:DP_HASH
    jsr djb_step
    sta z:DP_HASH
    ldx z:DP_KDX
    jsr djb_feed_word
    jsr djb_feed_space
    lda z:DP_KDX
    inc a
    tax
    jsr djb_feed_word
    jsr djb_fold7
    jsr set_pair_bit
@mid_nxt:
    inc z:DP_KDX
    bra @mid_lp

@after_hi:
    ; Trailing words hi+1 and hi+2 catch reversed clauses ("LOG WITH TURTLE ON IT").
    lda z:DP_HI
    inc a
    cmp a:W_NWORDS
    bcs @lead_lo
    sta z:DP_KDX
    lda z:DP_DIR
    jsr djb_init
    sta z:DP_HASH
    lda #'A'
    sta z:DP_BYTE
    lda z:DP_HASH
    jsr djb_step
    sta z:DP_HASH
    ldx z:DP_KDX
    jsr djb_feed_word
    jsr djb_fold7
    jsr set_pair_bit

    lda z:DP_KDX
    inc a
    cmp a:W_NWORDS
    bcs @lead_lo
    sta z:DP_TMP3
    lda z:DP_DIR
    jsr djb_init
    sta z:DP_HASH
    lda #'B'
    sta z:DP_BYTE
    lda z:DP_HASH
    jsr djb_step
    sta z:DP_HASH
    ldx z:DP_TMP3
    jsr djb_feed_word
    jsr djb_fold7
    jsr set_pair_bit

    lda z:DP_DIR
    jsr djb_init
    sta z:DP_HASH
    lda #'Q'
    sta z:DP_BYTE
    lda z:DP_HASH
    jsr djb_step
    sta z:DP_HASH
    ldx z:DP_KDX
    jsr djb_feed_word
    jsr djb_feed_space
    ldx z:DP_TMP3
    jsr djb_feed_word
    jsr djb_fold7
    jsr set_pair_bit

@lead_lo:
    lda z:DP_LO
    beq @eval_cls
    dec a
    sta z:DP_KDX
    lda z:DP_DIR
    jsr djb_init
    sta z:DP_HASH
    lda #'L'
    sta z:DP_BYTE
    lda z:DP_HASH
    jsr djb_step
    sta z:DP_HASH
    ldx z:DP_KDX
    jsr djb_feed_word
    jsr djb_fold7
    jsr set_pair_bit
    bra @eval_cls

@unloc:
    lda #'U'
    jsr djb_init
    sta z:DP_HASH
    lda z:DP_LMASK
    clc
    adc #'A'
    sta z:DP_BYTE
    lda z:DP_HASH
    jsr djb_step
    sta z:DP_HASH
    jsr djb_fold7
    jsr set_pair_bit

@eval_cls:
    ; Compute PAIR_SCORE[c] = PAIR_B[c] + sum_{b in PAIR_SEEN} PAIR_W[c][b] + sum_d PAIR_D[c][d]*PAIR_DENSE[d]
    stz z:DP_ROW            ; class c = 0..4
    stz z:DP_TMP4           ; c * 128
    stz z:DP_TMP5           ; c * 8
@cls_lp:
    lda z:DP_ROW
    asl a
    tax
    lda f:PAIR_B_BASE,x
    sta z:DP_ACC

    ; Walk 16 bytes x 8 bits = 128 pair buckets
    stz z:DP_TMP0           ; byte idx 0..15
    stz z:DP_TMP1           ; bucket idx 0..127
@pb_byte:
    ldx z:DP_TMP0
    lda a:PAIR_SEEN,x
    and #$00ff
    bne @pb_bits
    lda z:DP_TMP1
    clc
    adc #8
    sta z:DP_TMP1
    bra @pb_nxt_byte
@pb_bits:
    sta z:DP_TMP2
    ldy #8
@pb_bit:
    lsr z:DP_TMP2
    bcc @pb_skip
    lda z:DP_TMP4
    clc
    adc z:DP_TMP1
    tax
    lda f:PAIR_W_BASE,x
    jsr sext8
    clc
    adc z:DP_ACC
    sta z:DP_ACC
@pb_skip:
    inc z:DP_TMP1
    dey
    bne @pb_bit
@pb_nxt_byte:
    inc z:DP_TMP0
    lda z:DP_TMP0
    cmp #16
    bcc @pb_byte

    ; Dense features: each PAIR_DENSE[d] is in {-2, 0, +2}, so multiply is exact shift/negate!
    ldy #0
@pd_lp:
    lda a:PAIR_DENSE,y
    jsr sext8
    beq @pd_nxt
    sta z:DP_TMP2           ; -2 or +2
    tya
    clc
    adc z:DP_TMP5
    tax
    lda f:PAIR_D_BASE,x
    jsr sext8
    asl a                   ; * 2
    bit z:DP_TMP2
    bpl @pd_add
    ; Negative (* -2)
    eor #$ffff
    inc a
@pd_add:
    clc
    adc z:DP_ACC
    sta z:DP_ACC
@pd_nxt:
    iny
    cpy #8
    bcc @pd_lp

    lda z:DP_ROW
    asl a
    tax
    lda z:DP_ACC
    sta a:PAIR_SCORE,x

    lda z:DP_TMP4
    clc
    adc #128
    sta z:DP_TMP4
    lda z:DP_TMP5
    clc
    adc #8
    sta z:DP_TMP5
    inc z:DP_ROW
    lda z:DP_ROW
    cmp #5
    bcs :+
    jmp @cls_lp
:   rts
.endproc

; ---------------------------------------------------------------- Stage 5: decode + pack
.proc decode_and_pack
    .a16
    .i16
    ; 1) Kit = argmax(OUT_LOGITS[0..3])
    ldx #0
    lda #3
    sta z:DP_TMP2
    jsr argmax_logits
    sta z:DP_KIT

    ; 2) Gather all legal concepts for kit into CAND_CON[0..n_cand-1]
    stz z:DP_TMP4           ; n_cand
    stz z:DP_IDX
@g_kit:
    lda z:DP_IDX
    jsr in_kit_mask
    bcc @g_nxt
    ldx z:DP_TMP4
    sep #$20
    .a8
    lda z:DP_IDX
    sta a:CAND_CON,x
    rep #$20
    .a16
    inc z:DP_TMP4
@g_nxt:
    inc z:DP_IDX
    lda z:DP_IDX
    cmp #NCON
    bcc @g_kit

    ; Insertion sort CAND_CON descending by VSCORE[c] (ties ascending by c).
    lda #1
    sta z:DP_IDX
@sort_c:
    lda z:DP_IDX
    cmp z:DP_TMP4
    bcs @sel_ents
    tax
    lda a:CAND_CON,x
    and #$00ff
    sta z:DP_TMP0           ; key concept
    asl a
    tax
    lda a:VSCORE,x
    sta z:DP_TMP1           ; key score
    lda z:DP_IDX
    sta z:DP_JDX
@ins_c:
    lda z:DP_JDX
    beq @ins_put
    dec a
    tax
    lda a:CAND_CON,x
    and #$00ff
    sta z:DP_TMP2           ; prev concept
    asl a
    tax
    lda a:VSCORE,x          ; prev score
    ; Move prev right if key_score > prev_score (or equal and key < prev)
    lda z:DP_TMP1
    sec
    sbc a:VSCORE,x
    bvc :+
    eor #$8000
:   bmi @ins_put
    bne @ins_shift
    lda z:DP_TMP0
    cmp z:DP_TMP2
    bcs @ins_put
@ins_shift:
    ldx z:DP_JDX
    sep #$20
    .a8
    lda z:DP_TMP2
    sta a:CAND_CON,x
    rep #$20
    .a16
    dec z:DP_JDX
    bra @ins_c
@ins_put:
    ldx z:DP_JDX
    sep #$20
    .a8
    lda z:DP_TMP0
    sta a:CAND_CON,x
    rep #$20
    .a16
    inc z:DP_IDX
    bra @sort_c

@sel_ents:
    ; Select up to SLOTS=6 concepts: take k=0 unconditionally, then VSCORE > 0,
    ; enforcing moon/sun mutual exclusion (at most one sky concept).
    stz z:DP_NENTS
    stz z:DP_TMP5           ; has_sky flag
    stz z:DP_IDX
@pick_lp:
    lda z:DP_IDX
    cmp z:DP_TMP4
    bcs @sort_ent_id
    lda z:DP_NENTS
    cmp #SLOTS
    bcs @sort_ent_id
    ldx z:DP_IDX
    lda a:CAND_CON,x
    and #$00ff
    sta z:DP_TMP0           ; concept
    lda z:DP_IDX
    beq @chk_sky            ; k==0 always accepted
    lda z:DP_TMP0
    asl a
    tax
    lda a:VSCORE,x
    beq @pick_nxt
    bit #$8000
    bne @pick_nxt
@chk_sky:
    ldx z:DP_TMP0
    lda f:SKY_FLG_BASE,x
    and #$00ff
    beq @accept_c
    lda z:DP_TMP5
    bne @pick_nxt
    lda #1
    sta z:DP_TMP5
@accept_c:
    ldx z:DP_NENTS
    sep #$20
    .a8
    lda z:DP_TMP0
    sta a:ENT_CONCEPT,x
    rep #$20
    .a16
    inc z:DP_NENTS
@pick_nxt:
    inc z:DP_IDX
    bra @pick_lp

@sort_ent_id:
    ; Sort ENT_CONCEPT[0..DP_NENTS-1] ascending by concept ID.
    lda #1
    sta z:DP_IDX
@se_lp:
    lda z:DP_IDX
    cmp z:DP_NENTS
    bcs @dec_counts
    tax
    lda a:ENT_CONCEPT,x
    and #$00ff
    sta z:DP_TMP0
    lda z:DP_IDX
    sta z:DP_JDX
@se_in:
    lda z:DP_JDX
    beq @se_put
    dec a
    tax
    lda a:ENT_CONCEPT,x
    and #$00ff
    cmp z:DP_TMP0
    bcc @se_put
    beq @se_put
    ldx z:DP_JDX
    sep #$20
    .a8
    sta a:ENT_CONCEPT,x
    rep #$20
    .a16
    dec z:DP_JDX
    bra @se_in
@se_put:
    ldx z:DP_JDX
    sep #$20
    .a8
    lda z:DP_TMP0
    sta a:ENT_CONCEPT,x
    rep #$20
    .a16
    inc z:DP_IDX
    bra @se_lp

@dec_counts:
    ; Decode count, zero rel/near, set target = NO_TARGET.
    stz z:DP_IDX
@cnt_lp:
    lda z:DP_IDX
    cmp z:DP_NENTS
    bcs @trim_cnt
    tax
    lda a:ENT_CONCEPT,x
    and #$00ff
    tax
    lda f:CNT_IDX_BASE,x
    and #$00ff
    cmp #$00ff
    beq @cnt_one
    ; Head offset = (8 + 3 * ci) * 2
    sta z:DP_TMP0
    asl a
    clc
    adc z:DP_TMP0           ; 3 * ci
    clc
    adc #8
    asl a
    tax
    lda #3
    sta z:DP_TMP2
    jsr argmax_logits
    inc a                   ; 1..3
    bra @cnt_st
@cnt_one:
    lda #1
@cnt_st:
    ldx z:DP_IDX
    sep #$20
    .a8
    sta a:ENT_COUNT,x
    stz a:ENT_REL,x
    lda #NO_TARGET
    sta a:ENT_TGT,x
    stz a:ENT_NEAR,x
    rep #$20
    .a16
    inc z:DP_IDX
    bra @cnt_lp

@trim_cnt:
    ; While sum(ENT_COUNT) > MAX_OBJ (8), decrement last entity with count > 1.
    stz z:DP_TMP0
    ldx #0
@sum_c:
    cpx z:DP_NENTS
    bcs @chk_sum
    lda a:ENT_COUNT,x
    and #$00ff
    clc
    adc z:DP_TMP0
    sta z:DP_TMP0
    inx
    bra @sum_c
@chk_sum:
    lda z:DP_TMP0
    cmp #MAX_OBJ+1
    bcc @dec_gal_time
    ldx z:DP_NENTS
@find_gt1:
    dex
    lda a:ENT_COUNT,x
    and #$00ff
    cmp #2
    bcc @find_gt1
    dec a
    sep #$20
    .a8
    sta a:ENT_COUNT,x
    rep #$20
    .a16
    bra @trim_cnt

@dec_gal_time:
    ; Gallery flag: 0 if kit != ROOM, else 1 if any gallery item or argmax(3..5) == 1.
    stz z:DP_GALLERY
    lda z:DP_KIT
    cmp #ROOM
    bne @dec_time
    ldx #0
@gal_scan:
    cpx z:DP_NENTS
    bcs @gal_head
    lda a:ENT_CONCEPT,x
    and #$00ff
    phx
    tax
    lda f:GAL_FLG_BASE,x
    plx
    and #$00ff
    bne @gal_yes
    inx
    bra @gal_scan
@gal_head:
    ldx #6                  ; OUT_LOGITS[3]
    lda #2
    sta z:DP_TMP2
    jsr argmax_logits
    beq @dec_time
@gal_yes:
    lda #1
    sta z:DP_GALLERY

@dec_time:
    ; Time: 2 if K_MOON present; else argmax over {0,1} if K_SUN else {0,1,2}.
    stz z:DP_TMP4           ; has_moon
    stz z:DP_TMP5           ; has_sun
    ldx #0
@tm_scan:
    cpx z:DP_NENTS
    bcs @tm_pick
    lda a:ENT_CONCEPT,x
    and #$00ff
    cmp #K_MOON
    bne :+
    lda #1
    sta z:DP_TMP4
:   cmp #K_SUN
    bne :+
    lda #1
    sta z:DP_TMP5
:   inx
    bra @tm_scan
@tm_pick:
    lda z:DP_TMP4
    beq @tm_no_moon
    lda #2
    sta z:DP_TIME
    bra @dec_rels
@tm_no_moon:
    ldx #10                 ; OUT_LOGITS[5]
    lda z:DP_TMP5
    beq @tm_3
    lda #2
    bra @tm_go
@tm_3:
    lda #3
@tm_go:
    sta z:DP_TMP2
    jsr argmax_logits
    sta z:DP_TIME

@dec_rels:
    ; Pairwise relation scoring over all legal (s_idx, t_idx) pairs.
    stz z:DP_NEDGE
    stz z:DP_SRC_I
@rel_src:
    lda z:DP_SRC_I
    cmp z:DP_NENTS
    bcc :+
    jmp @sort_edges
:   tax
    lda a:ENT_CONCEPT,x
    and #$00ff
    sta z:DP_SRC_C
    stz z:DP_BEST_M         ; best margin (must be > 0)
    stz z:DP_BEST_R         ; 0 = none
    lda #NO_TARGET
    sta z:DP_BEST_T

    stz z:DP_TGT_I
@rel_tgt:
    lda z:DP_TGT_I
    cmp z:DP_NENTS
    bcc :+
    jmp @rel_src_done
:   cmp z:DP_SRC_I
    beq @rel_tgt_nxt
    tax
    lda a:ENT_CONCEPT,x
    and #$00ff
    sta z:DP_TGT_C
    ; Look up REL_OK_BASE[DP_SRC_C * 23 + DP_TGT_C]
    lda z:DP_SRC_C
    jsr mul23
    clc
    adc z:DP_TGT_C
    tax
    lda f:REL_OK_BASE,x
    and #$00ff
    beq @rel_tgt_nxt
    sta z:DP_LMASK

    jsr score_pair_native

    ; Check each legal r in 1..4 for margin = PAIR_SCORE[r] - PAIR_SCORE[0] > 0
    lda #1
    sta z:DP_TMP3           ; r = 1..4
    lda z:DP_LMASK
    lsr a
    sta z:DP_TMP4           ; shifted mask
@chk_r:
    lda z:DP_TMP4
    and #$0001
    beq @chk_r_nxt
    lda z:DP_TMP3
    asl a
    tax
    lda a:PAIR_SCORE,x
    sec
    sbc a:PAIR_SCORE        ; margin = score[r] - score[0]
    ; Signed check: margin > 0
    beq @chk_r_nxt
    bit #$8000
    bne @chk_r_nxt
    sta z:DP_TMP5           ; margin > 0
    ; Compare margin > DP_BEST_M (or equal and (r, tgt_c) < (BEST_R, BEST_T))
    sec
    sbc z:DP_BEST_M
    bvc :+
    eor #$8000
:   bmi @chk_r_nxt
    bne @take_r
    lda z:DP_BEST_R
    beq @take_r
    lda z:DP_TMP3
    cmp z:DP_BEST_R
    bcc @take_r
    bne @chk_r_nxt
    lda z:DP_TGT_C
    cmp z:DP_BEST_T
    bcs @chk_r_nxt
@take_r:
    lda z:DP_TMP5
    sta z:DP_BEST_M
    lda z:DP_TMP3
    sta z:DP_BEST_R
    lda z:DP_TGT_C
    sta z:DP_BEST_T
@chk_r_nxt:
    lsr z:DP_TMP4
    inc z:DP_TMP3
    lda z:DP_TMP3
    cmp #5
    bcc @chk_r

@rel_tgt_nxt:
    inc z:DP_TGT_I
    jmp @rel_tgt

@rel_src_done:
    lda z:DP_BEST_R
    beq @rel_src_nxt
    lda z:DP_NEDGE
    asl a
    tax
    lda z:DP_BEST_M
    sta a:EDGE_MARGIN,x
    ldx z:DP_NEDGE
    sep #$20
    .a8
    lda z:DP_SRC_I
    sta a:EDGE_SRC,x
    lda z:DP_BEST_R
    sta a:EDGE_REL,x
    lda z:DP_BEST_T
    sta a:EDGE_TGT,x
    rep #$20
    .a16
    inc z:DP_NEDGE
@rel_src_nxt:
    inc z:DP_SRC_I
    jmp @rel_src

@sort_edges:
    ; Sort candidate edges descending by EDGE_MARGIN (ties ascending by EDGE_SRC).
    lda #1
    sta z:DP_IDX
@es_lp:
    lda z:DP_IDX
    cmp z:DP_NEDGE
    bcc :+
    jmp @accept_edges
:   asl a
    tax
    lda a:EDGE_MARGIN,x
    sta z:DP_TMP0           ; key margin
    ldx z:DP_IDX
    lda a:EDGE_SRC,x
    and #$00ff
    sta z:DP_TMP1
    lda a:EDGE_REL,x
    and #$00ff
    sta z:DP_TMP2
    lda a:EDGE_TGT,x
    and #$00ff
    sta z:DP_TMP3
    lda z:DP_IDX
    sta z:DP_JDX
@es_in:
    lda z:DP_JDX
    beq @es_put
    dec a
    asl a
    tax
    lda z:DP_TMP0
    sec
    sbc a:EDGE_MARGIN,x
    bvc :+
    eor #$8000
:   bmi @es_put
    bne @es_sh
    lda z:DP_JDX
    dec a
    tax
    lda a:EDGE_SRC,x
    and #$00ff
    cmp z:DP_TMP1
    bcc @es_put
    beq @es_put
@es_sh:
    ; Shift j-1 -> j
    lda z:DP_JDX
    dec a
    asl a
    tax
    lda a:EDGE_MARGIN,x
    pha
    lda z:DP_JDX
    asl a
    tax
    pla
    sta a:EDGE_MARGIN,x
    lda z:DP_JDX
    dec a
    tax
    ldy z:DP_JDX
    sep #$20
    .a8
    lda a:EDGE_SRC,x
    sta a:EDGE_SRC,y
    lda a:EDGE_REL,x
    sta a:EDGE_REL,y
    lda a:EDGE_TGT,x
    sta a:EDGE_TGT,y
    rep #$20
    .a16
    dec z:DP_JDX
    bra @es_in
@es_put:
    lda z:DP_JDX
    asl a
    tax
    lda z:DP_TMP0
    sta a:EDGE_MARGIN,x
    ldx z:DP_JDX
    sep #$20
    .a8
    lda z:DP_TMP1
    sta a:EDGE_SRC,x
    lda z:DP_TMP2
    sta a:EDGE_REL,x
    lda z:DP_TMP3
    sta a:EDGE_TGT,x
    rep #$20
    .a16
    inc z:DP_IDX
    jmp @es_lp

@accept_edges:
    ; Accept non-chaining edges in sorted order.
    stz z:DP_IDX
@ae_lp:
    lda z:DP_IDX
    cmp z:DP_NEDGE
    bcs @dec_near
    tax
    lda a:EDGE_SRC,x
    and #$00ff
    sta z:DP_SRC_I
    tay
    lda a:ENT_CONCEPT,y
    and #$00ff
    sta z:DP_SRC_C
    lda a:EDGE_REL,x
    and #$00ff
    sta z:DP_BEST_R
    lda a:EDGE_TGT,x
    and #$00ff
    sta z:DP_TGT_C

    ; Chained if any entity already targets DP_SRC_C, or if entity DP_TGT_C already has rel != 0.
    ldy #0
@ch_lp:
    cpy z:DP_NENTS
    bcs @ae_take
    lda a:ENT_REL,y
    and #$00ff
    beq @ch_nxt
    lda a:ENT_TGT,y
    and #$00ff
    cmp z:DP_SRC_C
    beq @ae_nxt
    lda a:ENT_CONCEPT,y
    and #$00ff
    cmp z:DP_TGT_C
    beq @ae_nxt
@ch_nxt:
    iny
    bra @ch_lp
@ae_take:
    ldx z:DP_SRC_I
    sep #$20
    .a8
    lda z:DP_BEST_R
    sta a:ENT_REL,x
    lda z:DP_TGT_C
    sta a:ENT_TGT,x
    rep #$20
    .a16
@ae_nxt:
    inc z:DP_IDX
    bra @ae_lp

@dec_near:
    ; Decode near-water for outdoor non-sky non-source non-target concepts.
    lda z:DP_KIT
    cmp #ROOM
    beq @pack_canonical
    stz z:DP_IDX
@nr_lp:
    lda z:DP_IDX
    cmp z:DP_NENTS
    bcs @pack_canonical
    tax
    lda a:ENT_REL,x
    and #$00ff
    bne @nr_nxt
    lda a:ENT_CONCEPT,x
    and #$00ff
    sta z:DP_SRC_C
    tax
    lda f:SKY_FLG_BASE,x
    and #$00ff
    bne @nr_nxt
    ; Check if target of any accepted edge
    ldy #0
@nr_tgt:
    cpy z:DP_NENTS
    bcs @nr_score
    lda a:ENT_REL,y
    and #$00ff
    beq @nr_tn
    lda a:ENT_TGT,y
    and #$00ff
    cmp z:DP_SRC_C
    beq @nr_nxt
@nr_tn:
    iny
    bra @nr_tgt
@nr_score:
    ; Head offset = (44 + 2 * c) * 2
    lda z:DP_SRC_C
    asl a
    clc
    adc #44
    asl a
    tax
    lda #2
    sta z:DP_TMP2
    jsr argmax_logits
    ldx z:DP_IDX
    sep #$20
    .a8
    sta a:ENT_NEAR,x
    rep #$20
    .a16
@nr_nxt:
    inc z:DP_IDX
    bra @nr_lp

@pack_canonical:
    ; Write canonical typed Plan at PLAN_OUT ($0500):
    ; [kit, gallery, time, n_ents, (concept, count, rel, target, near)*n_ents]
    sep #$20
    .a8
    lda z:DP_KIT
    sta a:PLAN_OUT+0
    lda z:DP_GALLERY
    sta a:PLAN_OUT+1
    lda z:DP_TIME
    sta a:PLAN_OUT+2
    lda z:DP_NENTS
    sta a:PLAN_OUT+3
    rep #$20
    .a16
    ldy #4
    stz z:DP_IDX
@pc_lp:
    lda z:DP_IDX
    cmp z:DP_NENTS
    bcs @pack_composer
    tax
    sep #$20
    .a8
    lda a:ENT_CONCEPT,x
    sta a:PLAN_OUT,y
    iny
    lda a:ENT_COUNT,x
    sta a:PLAN_OUT,y
    iny
    lda a:ENT_REL,x
    sta a:PLAN_OUT,y
    iny
    lda a:ENT_TGT,x
    sta a:PLAN_OUT,y
    iny
    lda a:ENT_NEAR,x
    sta a:PLAN_OUT,y
    iny
    rep #$20
    .a16
    inc z:DP_IDX
    bra @pc_lp

@pack_composer:
    ; Compute cart_order: rank 0=source, 1=free, 2=target, 3=sky; tie-break by index.
    stz z:DP_IDX
@co_rank:
    lda z:DP_IDX
    cmp z:DP_NENTS
    bcs @co_sort
    tax
    lda a:ENT_REL,x
    and #$00ff
    bne @r0
    lda a:ENT_CONCEPT,x
    and #$00ff
    sta z:DP_SRC_C
    tax
    lda f:SKY_FLG_BASE,x
    and #$00ff
    bne @r3
    ; Check if target
    ldy #0
@co_ist:
    cpy z:DP_NENTS
    bcs @r1
    lda a:ENT_REL,y
    and #$00ff
    beq @co_ist_n
    lda a:ENT_TGT,y
    and #$00ff
    cmp z:DP_SRC_C
    beq @r2
@co_ist_n:
    iny
    bra @co_ist
@r0:
    lda #0
    bra @r_st
@r1:
    lda #1
    bra @r_st
@r2:
    lda #2
    bra @r_st
@r3:
    lda #3
@r_st:
    ldx z:DP_IDX
    sep #$20
    .a8
    sta a:CART_RANK,x
    txa
    sta a:CART_ORD,x
    rep #$20
    .a16
    inc z:DP_IDX
    bra @co_rank

@co_sort:
    ; Stable insertion sort CART_ORD by (CART_RANK[idx], idx).
    lda #1
    sta z:DP_IDX
@cs_lp:
    lda z:DP_IDX
    cmp z:DP_NENTS
    bcs @co_inv
    tax
    lda a:CART_ORD,x
    and #$00ff
    sta z:DP_TMP0           ; key ent idx
    tay
    lda a:CART_RANK,y
    and #$00ff
    sta z:DP_TMP1           ; key rank
    lda z:DP_IDX
    sta z:DP_JDX
@cs_in:
    lda z:DP_JDX
    beq @cs_put
    dec a
    tax
    lda a:CART_ORD,x
    and #$00ff
    sta z:DP_TMP2           ; prev ent idx
    tay
    lda a:CART_RANK,y
    and #$00ff
    cmp z:DP_TMP1
    bcc @cs_put
    bne @cs_sh
    lda z:DP_TMP2
    cmp z:DP_TMP0
    bcc @cs_put
    beq @cs_put
@cs_sh:
    ldx z:DP_JDX
    sep #$20
    .a8
    lda z:DP_TMP2
    sta a:CART_ORD,x
    rep #$20
    .a16
    dec z:DP_JDX
    bra @cs_in
@cs_put:
    ldx z:DP_JDX
    sep #$20
    .a8
    lda z:DP_TMP0
    sta a:CART_ORD,x
    rep #$20
    .a16
    inc z:DP_IDX
    bra @cs_lp

@co_inv:
    ; Invert CART_ORD -> CART_POS[ent_idx] = cart_pos
    ldx #0
@ci_lp:
    cpx z:DP_NENTS
    bcs @write_rec
    lda a:CART_ORD,x
    and #$00ff
    tay
    sep #$20
    .a8
    txa
    sta a:CART_POS,y
    rep #$20
    .a16
    inx
    bra @ci_lp

@write_rec:
    ; Write 108-byte Scene Composer record at COMP_REC_OUT ($0540):
    ; +0: KIT, +2: GALLERY, +4: TIME, +6: NITEMS, +8: NPRELS, +10: NPSRELS
    ; +12: ITEMS[16], +28: PRELS[64], +92: PSRELS[16]
    lda z:DP_KIT
    sta a:COMP_REC_OUT+0
    lda z:DP_GALLERY
    sta a:COMP_REC_OUT+2
    lda z:DP_TIME
    sta a:COMP_REC_OUT+4
    lda z:DP_NENTS
    sta a:COMP_REC_OUT+6
    stz z:DP_NRELS
    stz z:DP_NSRELS

    stz z:DP_IDX            ; k = 0..NENTS-1 (cart order)
@wr_lp:
    lda z:DP_IDX
    cmp z:DP_NENTS
    bcc :+
    jmp @wr_fin
:   tax
    lda a:CART_ORD,x
    and #$00ff
    sta z:DP_TMP0           ; ent idx i
    ; ITEMS[2*k] = concept, count
    lda z:DP_IDX
    asl a
    tay
    ldx z:DP_TMP0
    sep #$20
    .a8
    lda a:ENT_CONCEPT,x
    sta a:COMP_REC_OUT+12,y
    lda a:ENT_COUNT,x
    sta a:COMP_REC_OUT+13,y
    rep #$20
    .a16

    ; If ENT_REL[i] != 0, append (k, rel, target_cart_pos, 0) to PRELS
    ldx z:DP_TMP0
    lda a:ENT_REL,x
    and #$00ff
    beq @wr_near
    sta z:DP_TMP1           ; rel
    lda a:ENT_TGT,x
    and #$00ff
    sta z:DP_TMP2           ; target concept
    ; Find entity index holding target concept -> CART_POS[j]
    ldy #0
@ft_lp:
    lda a:ENT_CONCEPT,y
    and #$00ff
    cmp z:DP_TMP2
    beq @ft_hit
    iny
    bra @ft_lp
@ft_hit:
    lda a:CART_POS,y
    and #$00ff
    sta z:DP_TMP3           ; target cart pos
    lda z:DP_NRELS
    asl a
    asl a
    tay
    sep #$20
    .a8
    lda z:DP_IDX
    sta a:COMP_REC_OUT+28,y
    lda z:DP_TMP1
    sta a:COMP_REC_OUT+29,y
    lda z:DP_TMP3
    sta a:COMP_REC_OUT+30,y
    lda #0
    sta a:COMP_REC_OUT+31,y
    rep #$20
    .a16
    inc z:DP_NRELS

@wr_near:
    ldx z:DP_TMP0
    lda a:ENT_NEAR,x
    and #$00ff
    beq @wr_nxt
    lda z:DP_NSRELS
    asl a
    tay
    sep #$20
    .a8
    lda z:DP_IDX
    sta a:COMP_REC_OUT+92,y
    lda #R_NEARWATER
    sta a:COMP_REC_OUT+93,y
    rep #$20
    .a16
    inc z:DP_NSRELS

@wr_nxt:
    inc z:DP_IDX
    jmp @wr_lp

@wr_fin:
    lda z:DP_NRELS
    sta a:COMP_REC_OUT+8
    lda z:DP_NSRELS
    sta a:COMP_REC_OUT+10
    rts
.endproc

; ---------------------------------------------------------------- Bank 1 & 2 patch anchors
.segment "SOUND1"
    .byte "T4SPLANNER1", 0

.segment "SOUND2"
    .byte "T4SPLAN-CAP", 0

; ---------------------------------------------------------------- SNES header & vectors
.segment "HEADER"
    .byte "T4S FAST PLANNER     " ; 21 bytes
    .byte $20                     ; SlowROM LoROM
    .byte $00                     ; ROM only
    .byte $08                     ; 256 KiB
    .byte $00                     ; 0 SRAM
    .byte $01                     ; NTSC
    .byte $33                     ; developer
    .byte $00                     ; version
    .word $0000, $ffff            ; checksum placeholders

.segment "VECTORS"
    .word irq, irq, irq, irq, irq, nmi, reset, irq
    .word irq, irq, irq, irq, irq, nmi, reset, irq
