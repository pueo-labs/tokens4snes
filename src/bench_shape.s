; Original 65816 Shape-Program Writer & Native 4bpp Rasterizer (#74).
;
; Takes an arbitrary open-ended ASCII caption (up to 63 bytes) from Bank 1,
; runs native 65816 role-aware DJB16 hashing (non-colliding head 1..127 vs
; modifier 128..255 buckets, zero closed subject catalog), int8 embedding
; lookup (256 x 24), two multiply-free T3Gray layers (H=36, 40 compositional
; geometry heads, zero retrieval seed), emits canonical `.shp` bytecode into
; $0500, runs the fail-closed legality automaton, rasterizes RECT/ELLIPSE/
; POLY3/LINE/DOT/ERASE_RECT natively onto a 32x32 canvas ($1000), runs the
; 4-connected ramp-matched dark outline cleanup pass, and packs all 16 SNES
; 4bpp VRAM tiles into $1400..$15FF.
;
; Mode-7 safe: zero writes to $211B-$2120 or $4202/$4203.

.p816
.smart

.include "hw.inc"
.include "ppu_init.inc"

REG_RDNMI     = $4210

; ---------------------------------------------------------------- direct page
DP_TMP0       = $00
DP_TMP1       = $02
DP_TMP2       = $04
DP_TMP3       = $06
DP_TMP4       = $08
DP_TMP5       = $0a
DP_TMP6       = $0c
DP_TMP7       = $0e
DP_IDX        = $10
DP_JDX        = $12
DP_KDX        = $14
DP_HASH       = $16
DP_NWORDS     = $18
DP_SPLIT      = $1a
DP_IS_HEAD    = $1c
DP_ROLE       = $1e
DP_WOFF       = $20
DP_WLEN       = $22
DP_ACC        = $24
DP_ROW        = $26
DP_NGROUPS    = $28
DP_INP        = $2a
DP_TBLP       = $2c
DP_TA         = $30   ; 3 words
DP_TB         = $36   ; 3 words
DP_TC         = $3c   ; 3 words
DP_PROG_P     = $42   ; byte count / cursor in W_PROG
DP_PC         = $44
DP_NPRIMS     = $46
DP_COL        = $48
DP_X0         = $4a
DP_Y0         = $4c
DP_X1         = $4e
DP_Y1         = $50
DP_X2         = $52
DP_Y2         = $54
DP_CX         = $56
DP_CY         = $58
DP_RX         = $5a
DP_RY         = $5c
DP_RX2        = $5e
DP_RY2        = $60
DP_RHS        = $62
DP_MINX       = $64
DP_MAXX       = $66
DP_MINY       = $68
DP_MAXY       = $6a
DP_DX         = $6c
DP_DY         = $6e
DP_SX         = $70
DP_SY         = $72
DP_ERR        = $74
DP_E0         = $76
DP_E1         = $78
DP_E2         = $7a
DP_AUTO_OK    = $7c
DP_MUL_A      = $7e
DP_MUL_B      = $80
DP_TILE_TY    = $82
DP_TILE_TX    = $84
DP_TILE_RY    = $86
DP_TILE_BASE  = $88
DP_ANY_NZ     = $8a
DP_P0         = $8c
DP_P1         = $8e
DP_P2         = $90
DP_P3         = $92
DP_OPAQUE     = $94
DP_NONEMPTY   = $96

; ---------------------------------------------------------------- WRAM map
W_DONE        = $0200
W_FRAMES      = $0202
W_LEGAL       = $0204
W_PROG_LEN    = $0205
W_NONEMPTY    = $0206
W_OPAQUE      = $0208
W_SLOTS       = $0210   ; 8 bytes
UPPER_CAP     = $0220   ; 64 bytes
WORDS_OFF     = $0260   ; 16 bytes
WORDS_LEN     = $0270   ; 16 bytes
FEAT_BITS     = $0280   ; 32 bytes (256 bits)
X0_ACC        = $02a0   ; 24 words (48 bytes)
Q0            = $02d0   ; 24 bytes
Q1            = $02f0   ; 36 bytes
OUT_LOGITS    = $0320   ; 40 words (80 bytes)

W_PROG        = $0500   ; up to 128 bytes (.shp bytecode)
T3_TABLES     = $0600   ; up to 12 * 54 = 648 bytes ($0600..$0887)

W_CANVAS      = $1000   ; 1024 bytes (32 x 32 indexed pixels)
W_TILES       = $1400   ; 512 bytes (16 SNES 4bpp tiles)
CANVAS_TMP    = $1600   ; 1024 bytes (outline scratch)

; Bank 1 fixed offsets ($01:8000 anchor)
B1_EMB        = $8010   ; 256 * 24 = 6,144 B
B1_W1_T3      = $9810   ; 36 * 8 = 288 B
B1_B1         = $9930   ; 36 * 2 = 72 B
B1_WHEAD_T3   = $9980   ; 40 * 12 = 480 B
B1_BHEAD      = $9b60   ; 40 * 2 = 80 B
B1_CAPTION    = $9c00   ; 64 B

; Opcodes
OP_END        = $00
OP_PAL        = $01
OP_PART       = $02
OP_RECT       = $03
OP_ELLIPSE    = $04
OP_POLY3      = $05
OP_LINE       = $06
OP_DOT        = $07
OP_ERASE_RECT = $08

PART_BODY     = 0
PART_HEAD     = 1
PART_TAIL     = 2
PART_EAR      = 3
PART_FIN      = 4
PART_LEG      = 5
PART_WING     = 6
PART_HANDLE   = 7
PART_CROWN    = 8
PART_DETAIL   = 9

COL_INK       = 13
COL_GLINT     = 14
COL_GOLD      = 15

; ---------------------------------------------------------------- code
.segment "CODE"

reset:
    sei
    clc
    xce
    cld
    rep #$30
    .a16
    .i16
    lda #$1fff
    tcs
    lda #$0000
    tcd

    sep #$20
    .a8
    lda #$00
    pha
    plb
    lda #$80
    sta INIDISP
    stz NMITIMEN
    stz HDMAEN
    ppu_quiet
    stz BGMODE
    stz TM
    stz TS
    lda #$0f
    sta INIDISP
    lda #$80
    sta NMITIMEN

    rep #$30
    .a16
    .i16
    ; Zero direct page $00..$A0
    ldx #$0000
@zdp:
    stz z:$00,x
    inx
    inx
    cpx #$00a0
    bcc @zdp

    sep #$20
    .a8
    stz a:W_DONE
    stz a:W_LEGAL
    stz a:W_PROG_LEN
    stz a:W_NONEMPTY
    rep #$20
    .a16
    stz a:W_FRAMES
    stz a:W_OPAQUE
    cli

    ; 1. Role-aware open-ended caption feature extraction
    jsr extract_shape_features
    ; 2. Learned neural forward pass (EMB -> W1_T3 -> WHEAD_T3 -> SLOTS[8])
    jsr run_neural_writer
    ; 3. Emit canonical `.shp` bytecode into W_PROG ($0500)
    jsr emit_shp_program
    ; 4. Run fail-closed `.shp` legality automaton
    jsr automaton_validate
    ; 5. Rasterize `.shp` onto 32x32 canvas, apply period outline, pack 4bpp tiles
    jsr rasterize_and_pack

    sep #$20
    .a8
    lda #$01
    sta a:W_DONE
    rep #$20
    .a16
@halt:
    wai
    bra @halt

; ---------------------------------------------------------------- NMI / IRQ
nmi:
    rep #$30
    .a16
    .i16
    pha
    sep #$20
    .a8
    lda REG_RDNMI
    rep #$20
    .a16
    inc a:W_FRAMES
    pla
    rti

irq:
    rti

; ---------------------------------------------------------------- Tables
BIT8_TBL:
    .byte $01, $02, $04, $08, $10, $20, $40, $80

T3_GOFF:
    .word 0, 54, 108, 162, 216, 270, 324, 378, 432, 486, 540, 594

SQ_TBL:
    .word 0, 1, 4, 9, 16, 25, 36, 49, 64, 81, 100, 121, 144, 169, 196, 225

OUTLINE_TBL:
    .byte 0, 1, 1, 1, 1, 5, 5, 5, 5, 9, 9, 9, 9, 13, 13, 13

; ---------------------------------------------------------------- Helpers
.proc sext8
    and #$00ff
    bit #$0080
    beq @pos
    ora #$ff00
@pos:
    cmp #0
    rts
.endproc

.proc asr1
    cmp #$8000
    ror a
    rts
.endproc

.proc abs16
    cmp #0
    bpl @ok
    eor #$ffff
    inc a
@ok:
    rts
.endproc

.proc clamp_i8
    sta z:DP_TMP0
    sec
    sbc #$ff81
    bvc @nv1
    eor #$8000
@nv1:
    bpl @hi
    lda #$ff81
    rts
@hi:
    lda #127
    sec
    sbc z:DP_TMP0
    bvc @nv2
    eor #$8000
@nv2:
    bpl @ok
    lda #127
    rts
@ok:
    lda z:DP_TMP0
    rts
.endproc

; Pure 65816 unsigned 8-bit x 8-bit -> 16-bit multiply (A * DP_MUL_B -> A, zero HW mult!).
.proc mul_u8_u8
    and #$00ff
    sta z:DP_MUL_A
    lda #$0000
    ldx #8
@lp:
    lsr z:DP_MUL_A
    bcc @no_add
    clc
    adc z:DP_MUL_B
@no_add:
    asl z:DP_MUL_B
    dex
    bne @lp
    rts
.endproc

; Pure 65816 signed 16-bit multiply for small coords (|A|,|B| <= 31): A * DP_MUL_B -> signed A.
.proc mul_s8_s8
    stz z:DP_TMP6           ; sign flip flag
    cmp #0
    bpl @a_pos
    eor #$ffff
    inc a
    inc z:DP_TMP6
@a_pos:
    sta z:DP_MUL_A
    lda z:DP_MUL_B
    cmp #0
    bpl @b_pos
    eor #$ffff
    inc a
    inc z:DP_TMP6
@b_pos:
    sta z:DP_MUL_B
    lda z:DP_MUL_A
    jsr mul_u8_u8
    pha
    lda z:DP_TMP6
    and #$0001
    beq @pos_ret
    pla
    eor #$ffff
    inc a
    rts
@pos_ret:
    pla
    rts
.endproc

; DJB16 step: DP_HASH = ((DP_HASH << 5) + DP_HASH) XOR (A & $FF).
.proc djb_step
    and #$00ff
    sta z:DP_TMP7
    lda z:DP_HASH
    asl a
    asl a
    asl a
    asl a
    asl a
    clc
    adc z:DP_HASH
    eor z:DP_TMP7
    sta z:DP_HASH
    rts
.endproc

; Initialize DP_HASH = djb_step(5381, A).
.proc djb_init
    pha
    lda #5381
    sta z:DP_HASH
    pla
    jmp djb_step
.endproc

; Feed DP_TMP1 bytes starting at UPPER_CAP + DP_TMP0 into DP_HASH.
.proc djb_feed_slice
    ldy #$0000
@lp:
    cpy z:DP_TMP1
    bcs @done
    tya
    clc
    adc z:DP_TMP0
    tax
    lda a:UPPER_CAP,x
    jsr djb_step
    iny
    bra @lp
@done:
    rts
.endproc

; Fold DP_HASH with role (DP_IS_HEAD) and set bit in FEAT_BITS.
.proc set_role_hash_bit
    lda z:DP_HASH
    xba
    and #$00ff
    eor z:DP_HASH
    and #$007f
    ldx z:DP_IS_HEAD
    beq @mod_role
    cmp #$0000
    bne @set_it
    lda #$0001
    bra @set_it
@mod_role:
    ora #$0080
@set_it:
    ; Set bit A (0..255) in FEAT_BITS
    sta z:DP_TMP7
    and #$0007
    tax
    lda a:BIT8_TBL,x
    and #$00ff
    sta z:DP_TMP6
    lda z:DP_TMP7
    lsr a
    lsr a
    lsr a
    tax
    sep #$20
    .a8
    lda a:FEAT_BITS,x
    ora z:DP_TMP6
    sta a:FEAT_BITS,x
    rep #$20
    .a16
    rts
.endproc

; Check if byte in A is ASCII alphanumeric ('0'..'9' or 'A'..'Z'). Returns A=1 or 0.
.proc is_alnum
    and #$00ff
    cmp #'0'
    bcc @no
    cmp #'9' + 1
    bcc @yes
    cmp #'A'
    bcc @no
    cmp #'Z' + 1
    bcc @yes
@no:
    lda #$0000
    rts
@yes:
    lda #$0001
    rts
.endproc

; ---------------------------------------------------------------- 1. Feature Extraction
.proc extract_shape_features
    ; Zero FEAT_BITS (32 B) and UPPER_CAP (64 B)
    ldx #$0000
@zf:
    stz a:FEAT_BITS,x
    inx
    inx
    cpx #32
    bcc @zf
    ldx #$0000
@zc:
    stz a:UPPER_CAP,x
    inx
    inx
    cpx #64
    bcc @zc

    ; Copy up to 63 bytes from $01:9C00 uppercasing a..z -> A..Z, record length in DP_TMP5
    stz z:DP_TMP5
    ldx #$0000
@cp:
    cpx #64
    bcs @cp_done
    lda f:$010000 + B1_CAPTION,x
    and #$00ff
    beq @cp_done
    cmp #'a'
    bcc @not_lo
    cmp #'z' + 1
    bcs @not_lo
    sec
    sbc #$0020
@not_lo:
    sep #$20
    .a8
    sta a:UPPER_CAP,x
    rep #$20
    .a16
    inx
    bra @cp
@cp_done:
    stx z:DP_TMP5           ; caption length

    ; Split into up to 16 alphanumeric words
    stz z:DP_NWORDS
    stz z:DP_IDX            ; i = 0
@w_scan:
    lda z:DP_IDX
    cmp z:DP_TMP5
    bcs @w_done
    lda z:DP_NWORDS
    cmp #16
    bcs @w_done
@skip_sep:
    lda z:DP_IDX
    cmp z:DP_TMP5
    bcs @w_done
    tax
    lda a:UPPER_CAP,x
    jsr is_alnum
    bne @w_start
    inc z:DP_IDX
    bra @skip_sep
@w_start:
    lda z:DP_IDX
    sta z:DP_TMP0           ; start
@w_adv:
    lda z:DP_IDX
    cmp z:DP_TMP5
    bcs @w_rec
    tax
    lda a:UPPER_CAP,x
    jsr is_alnum
    beq @w_rec
    inc z:DP_IDX
    bra @w_adv
@w_rec:
    lda z:DP_IDX
    sec
    sbc z:DP_TMP0
    beq @w_scan
    sta z:DP_TMP1           ; len
    ldx z:DP_NWORDS
    sep #$20
    .a8
    lda z:DP_TMP0
    sta a:WORDS_OFF,x
    lda z:DP_TMP1
    sta a:WORDS_LEN,x
    rep #$20
    .a16
    inc z:DP_NWORDS
    bra @w_scan
@w_done:

    ; Find first connector word == "WITH" or "HAS" -> DP_SPLIT
    lda z:DP_NWORDS
    sta z:DP_SPLIT
    stz z:DP_IDX
@sp_lp:
    lda z:DP_IDX
    cmp z:DP_NWORDS
    bcs @sp_done
    tax
    lda a:WORDS_OFF,x
    and #$00ff
    tay
    lda a:WORDS_LEN,x
    and #$00ff
    cmp #4
    beq @chk_with
    cmp #3
    beq @chk_has
    bra @sp_nxt
@chk_with:
    lda a:UPPER_CAP,y
    and #$00ff
    cmp #'W'
    bne @sp_nxt
    lda a:UPPER_CAP+1,y
    and #$00ff
    cmp #'I'
    bne @sp_nxt
    lda a:UPPER_CAP+2,y
    and #$00ff
    cmp #'T'
    bne @sp_nxt
    lda a:UPPER_CAP+3,y
    and #$00ff
    cmp #'H'
    bne @sp_nxt
    lda z:DP_IDX
    sta z:DP_SPLIT
    bra @sp_done
@chk_has:
    lda a:UPPER_CAP,y
    and #$00ff
    cmp #'H'
    bne @sp_nxt
    lda a:UPPER_CAP+1,y
    and #$00ff
    cmp #'A'
    bne @sp_nxt
    lda a:UPPER_CAP+2,y
    and #$00ff
    cmp #'S'
    bne @sp_nxt
    lda z:DP_IDX
    sta z:DP_SPLIT
    bra @sp_done
@sp_nxt:
    inc z:DP_IDX
    bra @sp_lp
@sp_done:

    ; Activate intercept bucket 0
    sep #$20
    .a8
    lda #$01
    sta a:FEAT_BITS+0
    rep #$20
    .a16

    ; Hash words and intra-clause bigrams
    stz z:DP_IDX
@h_lp:
    lda z:DP_IDX
    cmp z:DP_NWORDS
    bcc @h_body
    rts
@h_body:
    tax
    lda a:WORDS_OFF,x
    and #$00ff
    sta z:DP_WOFF
    lda a:WORDS_LEN,x
    and #$00ff
    sta z:DP_WLEN

    ; Determine is_head and role
    lda z:DP_IDX
    cmp z:DP_SPLIT
    bcc @r_head
    beq @r_conn
    stz z:DP_IS_HEAD
    lda #'M'
    sta z:DP_ROLE
    bra @r_go
@r_head:
    lda #$0001
    sta z:DP_IS_HEAD
    lda #'H'
    sta z:DP_ROLE
    bra @r_go
@r_conn:
    stz z:DP_IS_HEAD
    lda #'C'
    sta z:DP_ROLE
    jmp @h_nxt              ; connector emits neither unigram nor cross-clause bigram

@r_go:
    ; Whole word: (role, word)
    lda z:DP_ROLE
    jsr djb_init
    lda z:DP_WOFF
    sta z:DP_TMP0
    lda z:DP_WLEN
    sta z:DP_TMP1
    jsr djb_feed_slice
    jsr set_role_hash_bit

    ; Prefix 3-gram if len >= 3
    lda z:DP_WLEN
    cmp #3
    bcc @chk_bi
    lda z:DP_ROLE
    eor #$0020
    jsr djb_init
    lda z:DP_WOFF
    sta z:DP_TMP0
    lda #3
    sta z:DP_TMP1
    jsr djb_feed_slice
    jsr set_role_hash_bit

    ; Suffix 3-gram if len >= 4
    lda z:DP_WLEN
    cmp #4
    bcc @chk_bi
    lda z:DP_ROLE
    eor #$0040
    jsr djb_init
    lda z:DP_WOFF
    clc
    adc z:DP_WLEN
    sec
    sbc #3
    sta z:DP_TMP0
    lda #3
    sta z:DP_TMP1
    jsr djb_feed_slice
    jsr set_role_hash_bit

@chk_bi:
    ; Intra-clause bigram: wi > 0 && wi != split && wi != split + 1
    lda z:DP_IDX
    beq @h_nxt
    cmp z:DP_SPLIT
    beq @h_nxt
    lda z:DP_SPLIT
    inc a
    cmp z:DP_IDX
    beq @h_nxt

    lda #'B'
    jsr djb_init
    lda z:DP_IDX
    dec a
    tax
    lda a:WORDS_OFF,x
    and #$00ff
    sta z:DP_TMP0
    lda a:WORDS_LEN,x
    and #$00ff
    sta z:DP_TMP1
    jsr djb_feed_slice
    lda #'_'
    jsr djb_step
    lda z:DP_WOFF
    sta z:DP_TMP0
    lda z:DP_WLEN
    sta z:DP_TMP1
    jsr djb_feed_slice
    jsr set_role_hash_bit

@h_nxt:
    inc z:DP_IDX
    jmp @h_lp
.endproc

; ---------------------------------------------------------------- 2. Neural Forward Pass
.proc build_t3_tables
    lda #T3_TABLES
    sta z:DP_TBLP
    stz z:DP_IDX
@grp_lp:
    lda z:DP_IDX
    cmp z:DP_NGROUPS
    bcc @grp_body
    rts
@grp_body:
    ldx z:DP_INP
    lda a:0,x
    jsr sext8
    sta z:DP_TA+4
    eor #$ffff
    inc a
    sta z:DP_TA+0
    stz z:DP_TA+2

    lda a:1,x
    jsr sext8
    sta z:DP_TB+4
    eor #$ffff
    inc a
    sta z:DP_TB+0
    stz z:DP_TB+2

    lda a:2,x
    jsr sext8
    sta z:DP_TC+4
    eor #$ffff
    inc a
    sta z:DP_TC+0
    stz z:DP_TC+2

    lda z:DP_INP
    clc
    adc #3
    sta z:DP_INP

    ldy z:DP_TBLP
    stz z:DP_TMP0
@d0:
    stz z:DP_TMP1
@d1:
    ldx z:DP_TMP0
    lda z:DP_TA,x
    ldx z:DP_TMP1
    clc
    adc z:DP_TB,x
    sta z:DP_TMP2
    clc
    adc z:DP_TC+0
    sta a:0,y
    lda z:DP_TMP2
    clc
    adc z:DP_TC+2
    sta a:2,y
    lda z:DP_TMP2
    clc
    adc z:DP_TC+4
    sta a:4,y
    tya
    clc
    adc #6
    tay

    lda z:DP_TMP1
    inc a
    inc a
    sta z:DP_TMP1
    cmp #6
    bcc @d1

    lda z:DP_TMP0
    inc a
    inc a
    sta z:DP_TMP0
    cmp #6
    bcc @d0

    sty z:DP_TBLP
    inc z:DP_IDX
    jmp @grp_lp
.endproc

; Argmax over OUT_LOGITS[start..start+len]. Input: X = start, Y = len. Returns best index in A.
.proc argmax_group
    sty z:DP_TMP2           ; len
    stx z:DP_TMP3           ; start
    txa
    asl a
    tax
    lda a:OUT_LOGITS,x
    sta z:DP_TMP0           ; best_v
    stz z:DP_TMP1           ; best_k = 0
    ldy #$0001
@lp:
    cpy z:DP_TMP2
    bcs @done
    tya
    clc
    adc z:DP_TMP3
    asl a
    tax
    lda a:OUT_LOGITS,x
    ; if OUT_LOGITS > best_v <=> best_v < OUT_LOGITS
    sta z:DP_TMP4
    lda z:DP_TMP0
    sec
    sbc z:DP_TMP4
    bvc @nv
    eor #$8000
@nv:
    bpl @nxt
    lda z:DP_TMP4
    sta z:DP_TMP0
    sty z:DP_TMP1
@nxt:
    iny
    bra @lp
@done:
    lda z:DP_TMP1
    rts
.endproc

.proc run_neural_writer
    ; Zero X0_ACC[24] (48 B)
    ldx #$0000
@zx:
    stz a:X0_ACC,x
    inx
    inx
    cpx #48
    bcc @zx

    ; Sum EMB[b][0..24] for every active bucket b in FEAT_BITS
    stz z:DP_IDX            ; b = 0..255
@emb_b:
    lda z:DP_IDX
    cmp #256
    bcs @emb_q0
    ; Test bit b in FEAT_BITS
    and #$0007
    tax
    lda a:BIT8_TBL,x
    and #$00ff
    sta z:DP_TMP0
    lda z:DP_IDX
    lsr a
    lsr a
    lsr a
    tax
    lda a:FEAT_BITS,x
    and z:DP_TMP0
    beq @emb_nxt

    ; Row offset = b * 24 = (b << 4) + (b << 3)
    lda z:DP_IDX
    asl a
    asl a
    asl a
    sta z:DP_TMP0           ; b * 8
    asl a                   ; b * 16
    clc
    adc z:DP_TMP0           ; b * 24
    sta z:DP_WOFF

    ldy #$0000
@emb_c:
    cpy #24
    bcs @emb_nxt
    tya
    clc
    adc z:DP_WOFF
    tax
    lda f:$010000 + B1_EMB,x
    jsr sext8
    sta z:DP_TMP1
    tya
    asl a
    tax
    lda a:X0_ACC,x
    clc
    adc z:DP_TMP1
    sta a:X0_ACC,x
    iny
    bra @emb_c

@emb_nxt:
    inc z:DP_IDX
    bra @emb_b

@emb_q0:
    ; Q0[c] = clamp_i8(asr1(X0_ACC[c]))
    ldy #$0000
@q0_lp:
    cpy #24
    bcs @layer1
    tya
    asl a
    tax
    lda a:X0_ACC,x
    jsr asr1
    jsr clamp_i8
    sep #$20
    .a8
    sta a:Q0,y
    rep #$20
    .a16
    iny
    bra @q0_lp

@layer1:
    ; Layer 1: 24 -> 36 (T3Gray, 8 groups) + ReLU + >>1 clamp 127
    lda #Q0
    sta z:DP_INP
    lda #8
    sta z:DP_NGROUPS
    jsr build_t3_tables

    stz z:DP_ROW
    stz z:DP_WOFF
@l1_row:
    lda z:DP_ROW
    cmp #36
    bcs @layer2
    asl a
    tax
    lda f:$010000 + B1_B1,x
    sta z:DP_ACC

    stz z:DP_IDX
@l1_g:
    lda z:DP_IDX
    cmp #8
    bcs @l1_act
    lda z:DP_WOFF
    clc
    adc z:DP_IDX
    tax
    lda f:$010000 + B1_W1_T3,x
    and #$00ff
    sta z:DP_TMP0
    lda z:DP_IDX
    asl a
    tax
    lda a:T3_GOFF,x
    clc
    adc z:DP_TMP0
    tax
    lda a:T3_TABLES,x
    clc
    adc z:DP_ACC
    sta z:DP_ACC
    inc z:DP_IDX
    bra @l1_g

@l1_act:
    lda z:DP_ACC
    bmi @l1_z
    beq @l1_z
    lsr a
    cmp #127
    bcc @l1_st
    lda #127
    bra @l1_st
@l1_z:
    lda #$0000
@l1_st:
    ldx z:DP_ROW
    sep #$20
    .a8
    sta a:Q1,x
    rep #$20
    .a16
    lda z:DP_WOFF
    clc
    adc #8
    sta z:DP_WOFF
    inc z:DP_ROW
    bra @l1_row

@layer2:
    ; Layer 2: 36 -> 40 (T3Gray, 12 groups)
    lda #Q1
    sta z:DP_INP
    lda #12
    sta z:DP_NGROUPS
    jsr build_t3_tables

    stz z:DP_ROW
    stz z:DP_WOFF
@l2_row:
    lda z:DP_ROW
    cmp #40
    bcs @decode_slots
    asl a
    tax
    lda f:$010000 + B1_BHEAD,x
    sta z:DP_ACC

    stz z:DP_IDX
@l2_g:
    lda z:DP_IDX
    cmp #12
    bcs @l2_st
    lda z:DP_WOFF
    clc
    adc z:DP_IDX
    tax
    lda f:$010000 + B1_WHEAD_T3,x
    and #$00ff
    sta z:DP_TMP0
    lda z:DP_IDX
    asl a
    tax
    lda a:T3_GOFF,x
    clc
    adc z:DP_TMP0
    tax
    lda a:T3_TABLES,x
    clc
    adc z:DP_ACC
    sta z:DP_ACC
    inc z:DP_IDX
    bra @l2_g

@l2_st:
    lda z:DP_ROW
    asl a
    tax
    lda z:DP_ACC
    sta a:OUT_LOGITS,x
    lda z:DP_WOFF
    clc
    adc #12
    sta z:DP_WOFF
    inc z:DP_ROW
    bra @l2_row

@decode_slots:
    ldx #0
    ldy #8
    jsr argmax_group
    sep #$20
    .a8
    sta a:W_SLOTS+0
    rep #$20
    .a16

    ldx #8
    ldy #8
    jsr argmax_group
    sep #$20
    .a8
    sta a:W_SLOTS+1
    rep #$20
    .a16

    ldx #16
    ldy #4
    jsr argmax_group
    sep #$20
    .a8
    sta a:W_SLOTS+2
    rep #$20
    .a16

    ldx #20
    ldy #4
    jsr argmax_group
    sep #$20
    .a8
    sta a:W_SLOTS+3
    rep #$20
    .a16

    ldx #24
    ldy #4
    jsr argmax_group
    sep #$20
    .a8
    sta a:W_SLOTS+4
    rep #$20
    .a16

    ldx #28
    ldy #4
    jsr argmax_group
    sep #$20
    .a8
    sta a:W_SLOTS+5
    rep #$20
    .a16

    ldx #32
    ldy #4
    jsr argmax_group
    sep #$20
    .a8
    sta a:W_SLOTS+6
    rep #$20
    .a16

    ldx #36
    ldy #4
    jsr argmax_group
    sep #$20
    .a8
    sta a:W_SLOTS+7
    rep #$20
    .a16
    rts
.endproc

; ---------------------------------------------------------------- 3. .shp Bytecode Emitter
; Append byte in A (low byte) to W_PROG[DP_PROG_P++].
.proc emit_b
    ldx z:DP_PROG_P
    sep #$20
    .a8
    sta a:W_PROG,x
    rep #$20
    .a16
    inc z:DP_PROG_P
    rts
.endproc

; Append Y bytes from ROM table at Bank 0 address X into W_PROG.
.proc emit_slice
    stx z:DP_TMP0
    sty z:DP_TMP1
    ldy #$0000
@lp:
    cpy z:DP_TMP1
    bcs @done
    ldx z:DP_TMP0
    lda a:0,x
    jsr emit_b
    inc z:DP_TMP0
    iny
    bra @lp
@done:
    rts
.endproc

; Static primitive chunks matching emit_program() in shape_dsl.rs identically!
SHP_LEGS_1:
    .byte OP_PART, PART_LEG
    .byte OP_LINE, 2, 13, 22, 13, 28
    .byte OP_LINE, 2, 18, 22, 18, 28
SHP_LEGS_1_END:

SHP_LEGS_2:
    .byte OP_PART, PART_LEG
    .byte OP_LINE, 2, 10, 21, 10, 28
    .byte OP_LINE, 2, 13, 21, 13, 28
    .byte OP_LINE, 2, 18, 21, 18, 28
    .byte OP_LINE, 2, 21, 21, 21, 28
SHP_LEGS_2_END:

SHP_LEGS_3:
    .byte OP_PART, PART_LEG
    .byte OP_RECT, 2, 9, 25, 14, 3
SHP_LEGS_3_END:

SHP_VENTRAL_FIN:
    .byte OP_PART, PART_FIN
    .byte OP_POLY3, 2, 13, 22, 16, 26, 19, 22
SHP_VENTRAL_FIN_END:

SHP_TAIL_1:
    .byte OP_PART, PART_TAIL
    .byte OP_LINE, 7, 22, 17, 26, 13
    .byte OP_LINE, 7, 26, 13, 25, 8
    .byte OP_LINE, 8, 23, 17, 27, 13
SHP_TAIL_1_END:

SHP_TAIL_2:
    .byte OP_PART, PART_TAIL
    .byte OP_POLY3, 7, 21, 17, 29, 10, 29, 24
    .byte OP_ERASE_RECT, 28, 15, 2, 5
    .byte OP_DOT, 8, 26, 14
SHP_TAIL_2_END:

SHP_TAIL_3:
    .byte OP_PART, PART_TAIL
    .byte OP_LINE, 7, 22, 18, 25, 16
    .byte OP_LINE, 8, 22, 17, 25, 15
SHP_TAIL_3_END:

SHP_WINGS:
    .byte OP_PART, PART_WING
    .byte OP_POLY3, 7, 11, 15, 3, 9, 6, 20
    .byte OP_POLY3, 7, 21, 15, 29, 9, 26, 20
SHP_WINGS_END:

SHP_HANDLE:
    .byte OP_PART, PART_HANDLE
    .byte OP_RECT, 7, 22, 15, 5, 7
    .byte OP_ERASE_RECT, 23, 17, 3, 3
SHP_HANDLE_END:

SHP_BODY_0:
    .byte OP_PART, PART_BODY
    .byte OP_ELLIPSE, 3, 16, 18, 7, 4
    .byte OP_ELLIPSE, 4, 15, 16, 4, 2
SHP_BODY_0_END:

SHP_BODY_1:
    .byte OP_PART, PART_BODY
    .byte OP_ELLIPSE, 3, 15, 17, 8, 5
    .byte OP_ELLIPSE, 4, 14, 15, 5, 2
SHP_BODY_1_END:

SHP_BODY_2:
    .byte OP_PART, PART_BODY
    .byte OP_ELLIPSE, 3, 16, 19, 5, 6
    .byte OP_ELLIPSE, 4, 16, 20, 3, 3
SHP_BODY_2_END:

SHP_BODY_3:
    .byte OP_PART, PART_BODY
    .byte OP_RECT, 3, 10, 15, 12, 10
    .byte OP_ELLIPSE, 4, 16, 15, 6, 3
SHP_BODY_3_END:

SHP_HEAD_0:
    .byte OP_PART, PART_HEAD
    .byte OP_ELLIPSE, 3, 9, 12, 4, 4
    .byte OP_DOT, COL_INK, 7, 11
    .byte OP_DOT, COL_GLINT, 8, 10
SHP_HEAD_0_END:

SHP_HEAD_1:
    .byte OP_PART, PART_HEAD
    .byte OP_DOT, COL_INK, 10, 16
    .byte OP_DOT, COL_GLINT, 9, 15
    .byte OP_LINE, 2, 13, 15, 13, 19
SHP_HEAD_1_END:

SHP_HEAD_2:
    .byte OP_PART, PART_HEAD
    .byte OP_ELLIPSE, 3, 16, 10, 4, 4
    .byte OP_POLY3, 11, 15, 11, 17, 11, 16, 14
    .byte OP_DOT, COL_INK, 14, 9
    .byte OP_DOT, COL_INK, 18, 9
SHP_HEAD_2_END:

SHP_HEAD_3:
    .byte OP_PART, PART_HEAD
    .byte OP_RECT, 11, 13, 10, 6, 2
    .byte OP_LINE, 4, 10, 18, 6, 14
    .byte OP_LINE, 3, 10, 19, 6, 15
SHP_HEAD_3_END:

SHP_CREST_1:
    .byte OP_PART, PART_EAR
    .byte OP_POLY3, 3, 6, 9, 7, 4, 9, 8
    .byte OP_POLY3, 3, 9, 8, 11, 4, 12, 9
SHP_CREST_1_END:

SHP_CREST_2:
    .byte OP_PART, PART_FIN
    .byte OP_POLY3, 2, 12, 12, 16, 6, 20, 12
SHP_CREST_2_END:

SHP_CREST_3_H0:
    .byte OP_PART, PART_CROWN
    .byte OP_RECT, 11, 6, 7, 7, 2
    .byte OP_DOT, COL_GOLD, 6, 6
    .byte OP_DOT, COL_GOLD, 9, 6
    .byte OP_DOT, COL_GOLD, 12, 6
SHP_CREST_3_H0_END:

SHP_CREST_3_HX:
    .byte OP_PART, PART_CROWN
    .byte OP_RECT, 11, 13, 6, 7, 2
    .byte OP_DOT, COL_GOLD, 13, 5
    .byte OP_DOT, COL_GOLD, 16, 5
    .byte OP_DOT, COL_GOLD, 19, 5
SHP_CREST_3_HX_END:

SHP_COLLAR:
    .byte OP_PART, PART_DETAIL
    .byte OP_LINE, 11, 10, 15, 13, 18
    .byte OP_DOT, COL_GOLD, 11, 17
SHP_COLLAR_END:

.proc emit_shp_program
    stz z:DP_PROG_P

    ; Palette declarations (3 slots)
    lda #OP_PAL
    jsr emit_b
    lda #0
    jsr emit_b
    lda a:W_SLOTS+0
    and #$0007
    jsr emit_b

    lda #OP_PAL
    jsr emit_b
    lda #1
    jsr emit_b
    lda a:W_SLOTS+1
    and #$0007
    jsr emit_b

    lda #OP_PAL
    jsr emit_b
    lda #2
    jsr emit_b
    lda #4                  ; RAMP_BRASS_GOLD
    jsr emit_b

    ; 1. Legs / base (W_SLOTS+6)
    lda a:W_SLOTS+6
    and #$00ff
    cmp #1
    bne @lg_n1
    ldx #SHP_LEGS_1
    ldy #(SHP_LEGS_1_END - SHP_LEGS_1)
    jsr emit_slice
    bra @do_tail
@lg_n1:
    cmp #2
    bne @lg_n2
    ldx #SHP_LEGS_2
    ldy #(SHP_LEGS_2_END - SHP_LEGS_2)
    jsr emit_slice
    bra @do_tail
@lg_n2:
    cmp #3
    bne @lg_0
    ldx #SHP_LEGS_3
    ldy #(SHP_LEGS_3_END - SHP_LEGS_3)
    jsr emit_slice
    bra @do_tail
@lg_0:
    lda a:W_SLOTS+2
    and #$00ff
    cmp #1
    bne @do_tail
    ldx #SHP_VENTRAL_FIN
    ldy #(SHP_VENTRAL_FIN_END - SHP_VENTRAL_FIN)
    jsr emit_slice

@do_tail:
    ; 2. Tail (W_SLOTS+5)
    lda a:W_SLOTS+5
    and #$00ff
    cmp #1
    bne @tl_n1
    ldx #SHP_TAIL_1
    ldy #(SHP_TAIL_1_END - SHP_TAIL_1)
    jsr emit_slice
    bra @do_wings
@tl_n1:
    cmp #2
    bne @tl_n2
    ldx #SHP_TAIL_2
    ldy #(SHP_TAIL_2_END - SHP_TAIL_2)
    jsr emit_slice
    bra @do_wings
@tl_n2:
    cmp #3
    bne @do_wings
    ldx #SHP_TAIL_3
    ldy #(SHP_TAIL_3_END - SHP_TAIL_3)
    jsr emit_slice

@do_wings:
    ; 3. Wings or side handle (W_SLOTS+7 == 1 or 3)
    lda a:W_SLOTS+7
    and #$00ff
    cmp #1
    bne @wg_n1
    ldx #SHP_WINGS
    ldy #(SHP_WINGS_END - SHP_WINGS)
    jsr emit_slice
    bra @do_body
@wg_n1:
    cmp #3
    bne @do_body
    ldx #SHP_HANDLE
    ldy #(SHP_HANDLE_END - SHP_HANDLE)
    jsr emit_slice

@do_body:
    ; 4. Body (W_SLOTS+2)
    lda a:W_SLOTS+2
    and #$00ff
    cmp #0
    bne @bd_n0
    ldx #SHP_BODY_0
    ldy #(SHP_BODY_0_END - SHP_BODY_0)
    jsr emit_slice
    bra @do_head
@bd_n0:
    cmp #1
    bne @bd_n1
    ldx #SHP_BODY_1
    ldy #(SHP_BODY_1_END - SHP_BODY_1)
    jsr emit_slice
    bra @do_head
@bd_n1:
    cmp #2
    bne @bd_3
    ldx #SHP_BODY_2
    ldy #(SHP_BODY_2_END - SHP_BODY_2)
    jsr emit_slice
    bra @do_head
@bd_3:
    ldx #SHP_BODY_3
    ldy #(SHP_BODY_3_END - SHP_BODY_3)
    jsr emit_slice

@do_head:
    ; 5. Head (W_SLOTS+3)
    lda a:W_SLOTS+3
    and #$00ff
    cmp #0
    bne @hd_n0
    ldx #SHP_HEAD_0
    ldy #(SHP_HEAD_0_END - SHP_HEAD_0)
    jsr emit_slice
    bra @do_crest
@hd_n0:
    cmp #1
    bne @hd_n1
    ldx #SHP_HEAD_1
    ldy #(SHP_HEAD_1_END - SHP_HEAD_1)
    jsr emit_slice
    bra @do_crest
@hd_n1:
    cmp #2
    bne @hd_3
    ldx #SHP_HEAD_2
    ldy #(SHP_HEAD_2_END - SHP_HEAD_2)
    jsr emit_slice
    bra @do_crest
@hd_3:
    ldx #SHP_HEAD_3
    ldy #(SHP_HEAD_3_END - SHP_HEAD_3)
    jsr emit_slice

@do_crest:
    ; 6. Crest / ears / dorsal fin / crown (W_SLOTS+4)
    lda a:W_SLOTS+4
    and #$00ff
    cmp #1
    bne @cr_n1
    ldx #SHP_CREST_1
    ldy #(SHP_CREST_1_END - SHP_CREST_1)
    jsr emit_slice
    bra @do_collar
@cr_n1:
    cmp #2
    bne @cr_n2
    ldx #SHP_CREST_2
    ldy #(SHP_CREST_2_END - SHP_CREST_2)
    jsr emit_slice
    bra @do_collar
@cr_n2:
    cmp #3
    bne @do_collar
    lda a:W_SLOTS+3
    and #$00ff
    bne @cr_hx
    ldx #SHP_CREST_3_H0
    ldy #(SHP_CREST_3_H0_END - SHP_CREST_3_H0)
    jsr emit_slice
    bra @do_collar
@cr_hx:
    ldx #SHP_CREST_3_HX
    ldy #(SHP_CREST_3_HX_END - SHP_CREST_3_HX)
    jsr emit_slice

@do_collar:
    ; 7. Collar band (W_SLOTS+7 == 2)
    lda a:W_SLOTS+7
    and #$00ff
    cmp #2
    bne @emit_end
    ldx #SHP_COLLAR
    ldy #(SHP_COLLAR_END - SHP_COLLAR)
    jsr emit_slice

@emit_end:
    lda #OP_END
    jsr emit_b
    sep #$20
    .a8
    lda z:DP_PROG_P
    sta a:W_PROG_LEN
    rep #$20
    .a16
    rts
.endproc

; ---------------------------------------------------------------- 4. Fail-Closed Legality Automaton
.proc automaton_validate
    stz z:DP_AUTO_OK
    stz z:DP_PC
    stz z:DP_NPRIMS
    lda a:W_PROG_LEN
    and #$00ff
    beq @fail_tramp
    cmp #129
    bcs @fail_tramp
    sta z:DP_TMP5           ; prog_len
@lp:
    lda z:DP_PC
    cmp z:DP_TMP5
    bcs @fail_tramp
    tax
    lda a:W_PROG,x
    and #$00ff
    inc z:DP_PC
    cmp #OP_END
    bne @d1
    jmp @saw_end
@d1:
    cmp #OP_PAL
    bne @d2
    jmp @op_pal
@d2:
    cmp #OP_PART
    bne @d3
    jmp @op_part
@d3:
    cmp #OP_RECT
    bne @d4
    jmp @op_rect
@d4:
    cmp #OP_ELLIPSE
    bne @d5
    jmp @op_ell
@d5:
    cmp #OP_POLY3
    bne @d6
    jmp @op_poly
@d6:
    cmp #OP_LINE
    bne @d7
    jmp @op_line
@d7:
    cmp #OP_DOT
    bne @d8
    jmp @op_dot
@d8:
    cmp #OP_ERASE_RECT
    bne @fail_tramp
    jmp @op_erase
@fail_tramp:
    jmp @fail

@saw_end:
    lda z:DP_NPRIMS
    beq @fail_tramp
    lda #$0001
    sta z:DP_AUTO_OK
    rts

@op_pal:
    lda z:DP_PC
    clc
    adc #2
    cmp z:DP_TMP5
    beq @pal_ok1
    bcs @fail_tramp
@pal_ok1:
    ldx z:DP_PC
    lda a:W_PROG,x
    and #$00ff
    cmp #3
    bcs @fail_tramp
    lda a:W_PROG+1,x
    and #$00ff
    cmp #8
    bcs @fail_tramp
    lda z:DP_PC
    clc
    adc #2
    sta z:DP_PC
    jmp @lp

@op_part:
    lda z:DP_PC
    cmp z:DP_TMP5
    bcs @fail_tramp
    tax
    lda a:W_PROG,x
    and #$00ff
    cmp #16
    bcs @fail_tramp
    inc z:DP_PC
    jmp @lp

@op_rect:
    lda z:DP_PC
    clc
    adc #5
    cmp z:DP_TMP5
    beq @rc_ok1
    bcs @fail_tramp
@rc_ok1:
    ldx z:DP_PC
    lda a:W_PROG,x
    and #$00ff
    beq @fail_tramp
    cmp #16
    bcs @fail_tramp
    lda a:W_PROG+3,x        ; w
    and #$00ff
    beq @fail_tramp
    sta z:DP_TMP0
    lda a:W_PROG+1,x        ; x
    and #$00ff
    clc
    adc z:DP_TMP0
    cmp #33
    bcs @fail_rc
    lda a:W_PROG+4,x        ; h
    and #$00ff
    beq @fail_rc
    sta z:DP_TMP0
    lda a:W_PROG+2,x        ; y
    and #$00ff
    clc
    adc z:DP_TMP0
    cmp #33
    bcs @fail_rc
    lda z:DP_PC
    clc
    adc #5
    sta z:DP_PC
    jmp @cnt_prim
@fail_rc:
    jmp @fail

@op_ell:
    lda z:DP_PC
    clc
    adc #5
    cmp z:DP_TMP5
    beq @el_ok1
    bcs @fail_tramp2
@el_ok1:
    ldx z:DP_PC
    lda a:W_PROG,x
    and #$00ff
    beq @fail_tramp2
    cmp #16
    bcs @fail_tramp2
    lda a:W_PROG+1,x
    and #$00ff
    cmp #32
    bcs @fail_tramp2
    lda a:W_PROG+2,x
    and #$00ff
    cmp #32
    bcs @fail_tramp2
    lda a:W_PROG+3,x
    and #$00ff
    beq @fail_tramp2
    cmp #13
    bcs @fail_tramp2
    lda a:W_PROG+4,x
    and #$00ff
    beq @fail_tramp2
    cmp #13
    bcs @fail_tramp2
    lda z:DP_PC
    clc
    adc #5
    sta z:DP_PC
    jmp @cnt_prim

@fail_tramp2:
    jmp @fail

@op_poly:
    lda z:DP_PC
    clc
    adc #7
    cmp z:DP_TMP5
    beq @py_ok1
    bcs @fail_tramp2
@py_ok1:
    ldx z:DP_PC
    lda a:W_PROG,x
    and #$00ff
    beq @fail_tramp2
    cmp #16
    bcs @fail_tramp2
    ldy #1
@py_chk:
    cpy #7
    bcs @py_done
    lda z:DP_PC
    clc
    adc #0
    tya
    clc
    adc z:DP_PC
    tax
    lda a:W_PROG,x
    and #$00ff
    cmp #32
    bcs @fail_tramp2
    iny
    bra @py_chk
@py_done:
    lda z:DP_PC
    clc
    adc #7
    sta z:DP_PC
    jmp @cnt_prim

@op_line:
    lda z:DP_PC
    clc
    adc #5
    cmp z:DP_TMP5
    beq @ln_ok1
    bcs @fail_tramp2
@ln_ok1:
    ldx z:DP_PC
    lda a:W_PROG,x
    and #$00ff
    beq @fail_tramp2
    cmp #16
    bcs @fail_tramp2
    ldy #1
@ln_chk:
    cpy #5
    bcs @ln_done
    tya
    clc
    adc z:DP_PC
    tax
    lda a:W_PROG,x
    and #$00ff
    cmp #32
    bcs @fail_tramp2
    iny
    bra @ln_chk
@ln_done:
    lda z:DP_PC
    clc
    adc #5
    sta z:DP_PC
    jmp @cnt_prim

@op_dot:
    lda z:DP_PC
    clc
    adc #3
    cmp z:DP_TMP5
    beq @dt_ok1
    bcs @fail_tramp3
@dt_ok1:
    ldx z:DP_PC
    lda a:W_PROG,x
    and #$00ff
    beq @fail_tramp3
    cmp #16
    bcs @fail_tramp3
    lda a:W_PROG+1,x
    and #$00ff
    cmp #32
    bcs @fail_tramp3
    lda a:W_PROG+2,x
    and #$00ff
    cmp #32
    bcs @fail_tramp3
    lda z:DP_PC
    clc
    adc #3
    sta z:DP_PC
    bra @cnt_prim

@fail_tramp3:
    jmp @fail

@op_erase:
    lda z:DP_PC
    clc
    adc #4
    cmp z:DP_TMP5
    beq @er_ok1
    bcs @fail_tramp3
@er_ok1:
    ldx z:DP_PC
    lda a:W_PROG+2,x        ; w
    and #$00ff
    beq @fail_tramp3
    sta z:DP_TMP0
    lda a:W_PROG,x          ; x
    and #$00ff
    clc
    adc z:DP_TMP0
    cmp #33
    bcs @fail_tramp3
    lda a:W_PROG+3,x        ; h
    and #$00ff
    beq @fail_tramp3
    sta z:DP_TMP0
    lda a:W_PROG+1,x        ; y
    and #$00ff
    clc
    adc z:DP_TMP0
    cmp #33
    bcs @fail_tramp3
    lda z:DP_PC
    clc
    adc #4
    sta z:DP_PC

@cnt_prim:
    inc z:DP_NPRIMS
    lda z:DP_NPRIMS
    cmp #25
    bcs @fail
    jmp @lp

@fail:
    stz z:DP_AUTO_OK
    rts
.endproc

; ---------------------------------------------------------------- 5. Native 65816 32x32 Rasterizer & 4bpp Packer
; Plot pixel (X = x, Y = y) with color DP_COL into W_CANVAS.
.proc plot_px
    tya
    asl a
    asl a
    asl a
    asl a
    asl a                   ; y * 32
    stx z:DP_TMP7
    clc
    adc z:DP_TMP7
    tax
    sep #$20
    .a8
    lda z:DP_COL
    sta a:W_CANVAS,x
    rep #$20
    .a16
    rts
.endproc

; Compute edge_fn(ax=TMP0, ay=TMP1, bx=TMP2, by=TMP3, px=IDX, py=JDX) -> signed A.
.proc edge_fn_s16
    ; (px - ax) * (by - ay) - (py - ay) * (bx - ax)
    lda z:DP_TMP3
    sec
    sbc z:DP_TMP1
    sta z:DP_MUL_B
    lda z:DP_IDX
    sec
    sbc z:DP_TMP0
    jsr mul_s8_s8
    sta z:DP_TMP4           ; term1

    lda z:DP_TMP2
    sec
    sbc z:DP_TMP0
    sta z:DP_MUL_B
    lda z:DP_JDX
    sec
    sbc z:DP_TMP1
    jsr mul_s8_s8
    sta z:DP_TMP5           ; term2

    lda z:DP_TMP4
    sec
    sbc z:DP_TMP5
    rts
.endproc

.proc rasterize_and_pack
    ; Zero W_CANVAS (1024 B) and W_TILES (512 B)
    ldx #$0000
@zcv:
    stz a:W_CANVAS,x
    inx
    inx
    cpx #1024
    bcc @zcv
    ldx #$0000
@ztl:
    stz a:W_TILES,x
    inx
    inx
    cpx #512
    bcc @ztl

    lda z:DP_AUTO_OK
    bne @start_rast
    rts

@start_rast:
    stz z:DP_PC
@r_lp:
    ldx z:DP_PC
    lda a:W_PROG,x
    and #$00ff
    inc z:DP_PC
    cmp #OP_END
    bne @r_nend
    jmp @r_outline
@r_nend:
    cmp #OP_PAL
    bne @r_npal
    lda z:DP_PC
    clc
    adc #2
    sta z:DP_PC
    bra @r_lp
@r_npal:
    cmp #OP_PART
    bne @r_npart
    inc z:DP_PC
    bra @r_lp
@r_npart:
    cmp #OP_RECT
    bne @r_nrect
    jmp @do_rect
@r_nrect:
    cmp #OP_ELLIPSE
    bne @r_nell
    jmp @do_ellipse
@r_nell:
    cmp #OP_POLY3
    bne @r_npoly
    jmp @do_poly3
@r_npoly:
    cmp #OP_LINE
    bne @r_nline
    jmp @do_line
@r_nline:
    cmp #OP_DOT
    bne @r_ndot
    jmp @do_dot
@r_ndot:
    cmp #OP_ERASE_RECT
    bne @r_unk
    jmp @do_erase
@r_unk:
    jmp @r_outline

@do_rect:
    ldx z:DP_PC
    lda a:W_PROG,x
    and #$00ff
    sta z:DP_COL
    lda a:W_PROG+1,x
    and #$00ff
    sta z:DP_X0
    lda a:W_PROG+2,x
    and #$00ff
    sta z:DP_Y0
    lda a:W_PROG+3,x
    and #$00ff
    clc
    adc z:DP_X0
    sta z:DP_X1
    lda a:W_PROG+4,x
    and #$00ff
    clc
    adc z:DP_Y0
    sta z:DP_Y1
    lda z:DP_PC
    clc
    adc #5
    sta z:DP_PC
@rect_fill:
    ldy z:DP_Y0
@rc_y:
    cpy z:DP_Y1
    bcs @rc_done
    ldx z:DP_X0
@rc_x:
    cpx z:DP_X1
    bcs @rc_yn
    phx
    jsr plot_px
    plx
    inx
    bra @rc_x
@rc_yn:
    iny
    bra @rc_y
@rc_done:
    jmp @r_lp

@do_erase:
    stz z:DP_COL
    ldx z:DP_PC
    lda a:W_PROG,x
    and #$00ff
    sta z:DP_X0
    lda a:W_PROG+1,x
    and #$00ff
    sta z:DP_Y0
    lda a:W_PROG+2,x
    and #$00ff
    clc
    adc z:DP_X0
    sta z:DP_X1
    lda a:W_PROG+3,x
    and #$00ff
    clc
    adc z:DP_Y0
    sta z:DP_Y1
    lda z:DP_PC
    clc
    adc #4
    sta z:DP_PC
    bra @rect_fill

@do_dot:
    ldx z:DP_PC
    lda a:W_PROG,x
    and #$00ff
    sta z:DP_COL
    lda a:W_PROG+1,x
    and #$00ff
    sta z:DP_X0
    lda a:W_PROG+2,x
    and #$00ff
    tay
    ldx z:DP_X0
    jsr plot_px
    lda z:DP_PC
    clc
    adc #3
    sta z:DP_PC
    jmp @r_lp

@do_ellipse:
    ldx z:DP_PC
    lda a:W_PROG,x
    and #$00ff
    sta z:DP_COL
    lda a:W_PROG+1,x
    and #$00ff
    sta z:DP_CX
    lda a:W_PROG+2,x
    and #$00ff
    sta z:DP_CY
    lda a:W_PROG+3,x
    and #$00ff
    sta z:DP_RX
    lda a:W_PROG+4,x
    and #$00ff
    sta z:DP_RY
    lda z:DP_PC
    clc
    adc #5
    sta z:DP_PC

    ; rx2 = SQ_TBL[rx], ry2 = SQ_TBL[ry], rhs = rx2 * ry2 (u8*u8 -> u16 <= 20,736)
    lda z:DP_RX
    asl a
    tax
    lda a:SQ_TBL,x
    sta z:DP_RX2
    lda z:DP_RY
    asl a
    tax
    lda a:SQ_TBL,x
    sta z:DP_RY2
    sta z:DP_MUL_B
    lda z:DP_RX2
    jsr mul_u8_u8
    sta z:DP_RHS

    ; Clamp bounding box [cx-rx..cx+rx] x [cy-ry..cy+ry] to [0..31]
    lda z:DP_CX
    sec
    sbc z:DP_RX
    bpl @ex0_ok
    lda #0
@ex0_ok:
    sta z:DP_MINX
    lda z:DP_CX
    clc
    adc z:DP_RX
    cmp #32
    bcc @ex1_ok
    lda #31
@ex1_ok:
    sta z:DP_MAXX

    lda z:DP_CY
    sec
    sbc z:DP_RY
    bpl @ey0_ok
    lda #0
@ey0_ok:
    sta z:DP_MINY
    lda z:DP_CY
    clc
    adc z:DP_RY
    cmp #32
    bcc @ey1_ok
    lda #31
@ey1_ok:
    sta z:DP_MAXY

    lda z:DP_MINY
    sta z:DP_JDX            ; y
@el_y:
    lda z:DP_MAXY
    cmp z:DP_JDX
    bcc @el_done
    ; dy2_rx2 = SQ_TBL[|y - cy|] * rx2 -> DP_TMP3
    lda z:DP_JDX
    sec
    sbc z:DP_CY
    jsr abs16
    asl a
    tax
    lda a:SQ_TBL,x
    sta z:DP_TMP0
    lda z:DP_RX2
    sta z:DP_MUL_B
    lda z:DP_TMP0
    jsr mul_u8_u8
    sta z:DP_TMP3           ; dy2_rx2

    lda z:DP_MINX
    sta z:DP_IDX            ; x
@el_x:
    lda z:DP_MAXX
    cmp z:DP_IDX
    bcc @el_yn
    lda z:DP_IDX
    sec
    sbc z:DP_CX
    jsr abs16
    asl a
    tax
    lda a:SQ_TBL,x
    sta z:DP_TMP0
    lda z:DP_RY2
    sta z:DP_MUL_B
    lda z:DP_TMP0
    jsr mul_u8_u8
    clc
    adc z:DP_TMP3           ; lhs = dx^2*ry^2 + dy^2*rx^2
    cmp z:DP_RHS
    beq @el_plot
    bcs @el_xn
@el_plot:
    ldx z:DP_IDX
    ldy z:DP_JDX
    jsr plot_px
@el_xn:
    inc z:DP_IDX
    bra @el_x
@el_yn:
    inc z:DP_JDX
    bra @el_y
@el_done:
    jmp @r_lp

@do_poly3:
    ldx z:DP_PC
    lda a:W_PROG,x
    and #$00ff
    sta z:DP_COL
    lda a:W_PROG+1,x
    and #$00ff
    sta z:DP_X0
    lda a:W_PROG+2,x
    and #$00ff
    sta z:DP_Y0
    lda a:W_PROG+3,x
    and #$00ff
    sta z:DP_X1
    lda a:W_PROG+4,x
    and #$00ff
    sta z:DP_Y1
    lda a:W_PROG+5,x
    and #$00ff
    sta z:DP_X2
    lda a:W_PROG+6,x
    and #$00ff
    sta z:DP_Y2
    lda z:DP_PC
    clc
    adc #7
    sta z:DP_PC

    ; Bounding box min/max of (x0,x1,x2) and (y0,y1,y2)
    lda z:DP_X0
    cmp z:DP_X1
    bcc @pxm1
    lda z:DP_X1
@pxm1:
    cmp z:DP_X2
    bcc @pxm2
    lda z:DP_X2
@pxm2:
    sta z:DP_MINX

    lda z:DP_X0
    cmp z:DP_X1
    bcs @pxM1
    lda z:DP_X1
@pxM1:
    cmp z:DP_X2
    bcs @pxM2
    lda z:DP_X2
@pxM2:
    sta z:DP_MAXX

    lda z:DP_Y0
    cmp z:DP_Y1
    bcc @pym1
    lda z:DP_Y1
@pym1:
    cmp z:DP_Y2
    bcc @pym2
    lda z:DP_Y2
@pym2:
    sta z:DP_MINY

    lda z:DP_Y0
    cmp z:DP_Y1
    bcs @pyM1
    lda z:DP_Y1
@pyM1:
    cmp z:DP_Y2
    bcs @pyM2
    lda z:DP_Y2
@pyM2:
    sta z:DP_MAXY

    lda z:DP_MINY
    sta z:DP_JDX            ; y
@py_y:
    lda z:DP_MAXY
    cmp z:DP_JDX
    bcc @py_done
    lda z:DP_MINX
    sta z:DP_IDX            ; x
@py_x:
    lda z:DP_MAXX
    cmp z:DP_IDX
    bcc @py_yn

    ; e0 = edge(x0,y0, x1,y1, x,y)
    lda z:DP_X0
    sta z:DP_TMP0
    lda z:DP_Y0
    sta z:DP_TMP1
    lda z:DP_X1
    sta z:DP_TMP2
    lda z:DP_Y1
    sta z:DP_TMP3
    jsr edge_fn_s16
    sta z:DP_E0

    ; e1 = edge(x1,y1, x2,y2, x,y)
    lda z:DP_X1
    sta z:DP_TMP0
    lda z:DP_Y1
    sta z:DP_TMP1
    lda z:DP_X2
    sta z:DP_TMP2
    lda z:DP_Y2
    sta z:DP_TMP3
    jsr edge_fn_s16
    sta z:DP_E1

    ; e2 = edge(x2,y2, x0,y0, x,y)
    lda z:DP_X2
    sta z:DP_TMP0
    lda z:DP_Y2
    sta z:DP_TMP1
    lda z:DP_X0
    sta z:DP_TMP2
    lda z:DP_Y0
    sta z:DP_TMP3
    jsr edge_fn_s16
    sta z:DP_E2

    ; Plot if (e0>=0 && e1>=0 && e2>=0) || (e0<=0 && e1<=0 && e2<=0)
    lda z:DP_E0
    bmi @chk_neg
    lda z:DP_E1
    bmi @chk_neg
    lda z:DP_E2
    bmi @chk_neg
    bra @py_plot
@chk_neg:
    lda z:DP_E0
    beq @cn1
    bpl @py_xn
@cn1:
    lda z:DP_E1
    beq @cn2
    bpl @py_xn
@cn2:
    lda z:DP_E2
    beq @py_plot
    bpl @py_xn
@py_plot:
    ldx z:DP_IDX
    ldy z:DP_JDX
    jsr plot_px
@py_xn:
    inc z:DP_IDX
    jmp @py_x
@py_yn:
    inc z:DP_JDX
    jmp @py_y
@py_done:
    jmp @r_lp

@do_line:
    ldx z:DP_PC
    lda a:W_PROG,x
    and #$00ff
    sta z:DP_COL
    lda a:W_PROG+1,x
    and #$00ff
    sta z:DP_X0
    lda a:W_PROG+2,x
    and #$00ff
    sta z:DP_Y0
    lda a:W_PROG+3,x
    and #$00ff
    sta z:DP_X1
    lda a:W_PROG+4,x
    and #$00ff
    sta z:DP_Y1
    lda z:DP_PC
    clc
    adc #5
    sta z:DP_PC

    ; Bresenham integer line
    lda z:DP_X1
    sec
    sbc z:DP_X0
    jsr abs16
    sta z:DP_DX
    lda z:DP_X0
    cmp z:DP_X1
    bcc @sx_pos
    lda #$ffff
    bra @sx_st
@sx_pos:
    lda #$0001
@sx_st:
    sta z:DP_SX

    lda z:DP_Y1
    sec
    sbc z:DP_Y0
    jsr abs16
    eor #$ffff
    inc a                   ; dy = -|y1 - y0|
    sta z:DP_DY
    lda z:DP_Y0
    cmp z:DP_Y1
    bcc @sy_pos
    lda #$ffff
    bra @sy_st
@sy_pos:
    lda #$0001
@sy_st:
    sta z:DP_SY

    lda z:DP_DX
    clc
    adc z:DP_DY
    sta z:DP_ERR

@ln_loop:
    ldx z:DP_X0
    ldy z:DP_Y0
    jsr plot_px
    lda z:DP_X0
    cmp z:DP_X1
    bne @ln_step
    lda z:DP_Y0
    cmp z:DP_Y1
    beq @ln_done
@ln_step:
    lda z:DP_ERR
    asl a
    sta z:DP_TMP0           ; e2 = err << 1
    ; if e2 >= dy (signed: e2 - dy >= 0)
    sec
    sbc z:DP_DY
    bvc @ln_nv1
    eor #$8000
@ln_nv1:
    bmi @ln_chk_y
    lda z:DP_ERR
    clc
    adc z:DP_DY
    sta z:DP_ERR
    lda z:DP_X0
    clc
    adc z:DP_SX
    sta z:DP_X0
@ln_chk_y:
    ; if e2 <= dx (signed: dx - e2 >= 0)
    lda z:DP_DX
    sec
    sbc z:DP_TMP0
    bvc @ln_nv2
    eor #$8000
@ln_nv2:
    bmi @ln_loop
    lda z:DP_ERR
    clc
    adc z:DP_DX
    sta z:DP_ERR
    lda z:DP_Y0
    clc
    adc z:DP_SY
    sta z:DP_Y0
    bra @ln_loop
@ln_done:
    jmp @r_lp

; ---- 4-connected ramp-matched dark outline cleanup pass ----
@r_outline:
    ; Copy W_CANVAS -> CANVAS_TMP (1024 B)
    ldx #$0000
@cp_tmp:
    lda a:W_CANVAS,x
    sta a:CANVAS_TMP,x
    inx
    inx
    cpx #1024
    bcc @cp_tmp

    stz z:DP_JDX            ; y = 0..31
@ol_y:
    lda z:DP_JDX
    cmp #32
    bcs @pack_4bpp
    asl a
    asl a
    asl a
    asl a
    asl a
    sta z:DP_TMP4           ; y * 32
    stz z:DP_IDX            ; x = 0..31
@ol_x:
    lda z:DP_IDX
    cmp #32
    bcs @ol_yn
    clc
    adc z:DP_TMP4
    tax                     ; offset = y*32 + x
    lda a:CANVAS_TMP,x
    and #$00ff
    bne @ol_xn              ; already opaque

    ; Check up (y > 0)
    lda z:DP_JDX
    beq @ol_dn
    txa
    sec
    sbc #32
    tay
    lda a:CANVAS_TMP,y
    and #$00ff
    bne @ol_hit
@ol_dn:
    lda z:DP_JDX
    cmp #31
    bcs @ol_lt
    txa
    clc
    adc #32
    tay
    lda a:CANVAS_TMP,y
    and #$00ff
    bne @ol_hit
@ol_lt:
    lda z:DP_IDX
    beq @ol_rt
    dex
    lda a:CANVAS_TMP,x
    inx
    and #$00ff
    bne @ol_hit
@ol_rt:
    lda z:DP_IDX
    cmp #31
    bcs @ol_xn
    inx
    lda a:CANVAS_TMP,x
    dex
    and #$00ff
    beq @ol_xn
@ol_hit:
    tay
    lda a:OUTLINE_TBL,y
    sep #$20
    .a8
    sta a:W_CANVAS,x
    rep #$20
    .a16
@ol_xn:
    inc z:DP_IDX
    bra @ol_x
@ol_yn:
    inc z:DP_JDX
    bra @ol_y

; ---- Pack 4x4 SNES 4bpp VRAM tiles into W_TILES ($1400..$15FF) ----
@pack_4bpp:
    stz z:DP_OPAQUE
    stz z:DP_NONEMPTY
    stz z:DP_TILE_BASE
    stz z:DP_TILE_TY
@ty_lp:
    lda z:DP_TILE_TY
    cmp #4
    bcc @ty_body
    jmp @pack_done
@ty_body:
    stz z:DP_TILE_TX
@tx_lp:
    lda z:DP_TILE_TX
    cmp #4
    bcc @tx_body
    inc z:DP_TILE_TY
    jmp @ty_lp
@tx_body:
    stz z:DP_ANY_NZ
    stz z:DP_TILE_RY
@ry_lp:
    lda z:DP_TILE_RY
    cmp #8
    bcc @ry_body
    jmp @tx_fin
@ry_body:
    ; Canvas row offset = ((ty*8 + ry) * 32) + tx*8
    lda z:DP_TILE_TY
    asl a
    asl a
    asl a
    clc
    adc z:DP_TILE_RY
    asl a
    asl a
    asl a
    asl a
    asl a
    sta z:DP_TMP0
    lda z:DP_TILE_TX
    asl a
    asl a
    asl a
    clc
    adc z:DP_TMP0
    sta z:DP_TMP0           ; start offset in W_CANVAS

    stz z:DP_P0
    stz z:DP_P1
    stz z:DP_P2
    stz z:DP_P3
    ldy #$0000
@rx_lp:
    cpy #8
    bcs @ry_wr
    tya
    clc
    adc z:DP_TMP0
    tax
    lda a:W_CANVAS,x
    and #$00ff
    sta z:DP_TMP1
    beq @rx_sh
    lda #$0001
    sta z:DP_ANY_NZ
    inc z:DP_OPAQUE
@rx_sh:
    asl z:DP_P0
    lda z:DP_TMP1
    and #$0001
    beq @rx_b1
    inc z:DP_P0
@rx_b1:
    asl z:DP_P1
    lda z:DP_TMP1
    and #$0002
    beq @rx_b2
    inc z:DP_P1
@rx_b2:
    asl z:DP_P2
    lda z:DP_TMP1
    and #$0004
    beq @rx_b3
    inc z:DP_P2
@rx_b3:
    asl z:DP_P3
    lda z:DP_TMP1
    and #$0008
    beq @rx_n
    inc z:DP_P3
@rx_n:
    iny
    bra @rx_lp

@ry_wr:
    lda z:DP_TILE_RY
    asl a
    clc
    adc z:DP_TILE_BASE
    tax
    sep #$20
    .a8
    lda z:DP_P0
    sta a:W_TILES,x
    lda z:DP_P1
    sta a:W_TILES+1,x
    lda z:DP_P2
    sta a:W_TILES+16,x
    lda z:DP_P3
    sta a:W_TILES+17,x
    rep #$20
    .a16
    inc z:DP_TILE_RY
    jmp @ry_lp

@tx_fin:
    lda z:DP_ANY_NZ
    beq @tx_nxt
    inc z:DP_NONEMPTY
@tx_nxt:
    lda z:DP_TILE_BASE
    clc
    adc #32
    sta z:DP_TILE_BASE
    inc z:DP_TILE_TX
    jmp @tx_lp

@pack_done:
    lda z:DP_OPAQUE
    sta a:W_OPAQUE
    sep #$20
    .a8
    lda z:DP_NONEMPTY
    sta a:W_NONEMPTY
    rep #$20
    .a16

    ; Final legality: AUTO_OK == 1 && OPAQUE >= 24 && NONEMPTY <= 16
    lda z:DP_AUTO_OK
    beq @leg_no
    lda z:DP_OPAQUE
    cmp #24
    bcc @leg_no
    lda z:DP_NONEMPTY
    cmp #17
    bcs @leg_no
    sep #$20
    .a8
    lda #$01
    sta a:W_LEGAL
    rep #$20
    .a16
    rts
@leg_no:
    sep #$20
    .a8
    stz a:W_LEGAL
    rep #$20
    .a16
    rts
.endproc

; ---------------------------------------------------------------- Bank 1 patch anchor
.segment "SOUND1"
    .byte "T4SSHAP1", 0

; ---------------------------------------------------------------- SNES header & vectors
.segment "HEADER"
    .byte "T4S SHAPE WRITER     " ; 21 bytes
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
