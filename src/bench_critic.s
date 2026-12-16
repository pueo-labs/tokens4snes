; Original 65816 Picture Critic (#75) for t4s-pkg-v1 Family 3 (`critic`).
;
; Runs the exact caption-fit checklist invariant gate first (planned subjects
; and counts, fallback-sign rejection, planned binary and setting relations,
; readable non-clipped sizes, BGR555 contrast and H6 night-ramp floor, SNES
; PPU OAM/scanline/sliver/tile/palette limits, severe unrelated overlap, and
; grounding), extracts 18 quantized scene features natively, evaluates a
; compact multiply-free T3Gray tie-break critic (18 -> 15 ReLU -> 1), and
; enforces the hard legality gate so learned scores can never override exact
; cartridge legality.
;
; Mode-7 safe: zero writes to $211B-$2120 or $4202/$4203.

.p816
.smart

.include "hw.inc"
.include "ppu_init.inc"

REG_RDNMI   = $4210

; ---------------------------------------------------------------- direct page
DP_TMP0     = $00
DP_TMP1     = $02
DP_TMP2     = $04
DP_TMP3     = $06
DP_TMP4     = $08
DP_TMP5     = $0a
DP_TMP6     = $0c
DP_TMP7     = $0e
DP_SCENE    = $10   ; current scene index 0..N_SCENES-1
DP_NSCENES  = $12
DP_PTR0     = $14   ; 3-byte far pointer
DP_PTR1     = $18   ; 3-byte far pointer
DP_OUTP     = $1c   ; 16-bit WRAM pointer to current 32B result slot
DP_OBJA     = $1e   ; 16-bit WRAM pointer to obj A inside $1034..$10D3
DP_OBJB     = $20   ; 16-bit WRAM pointer to obj B inside $1034..$10D3
DP_IDX      = $22
DP_JDX      = $24
DP_KDX      = $26

DP_LEGAL    = $28
DP_EXSCORE  = $2a
DP_WDEF     = $2c
DP_WTGT     = $2e
DP_WPRIO    = $30
DP_DMASK    = $32
DP_CPASS    = $34
DP_CTOT     = $36
DP_EDGE     = $38
DP_ALL_RD   = $3a
DP_ALL_CT   = $3c
DP_ANY_SJ   = $3e
DP_MIN_FG   = $40
DP_MIN_SP   = $42
DP_NO_OV    = $44
DP_MIN_GAP  = $46
DP_ALL_GR   = $48
DP_D_THIRDS = $4a
DP_D_HOR    = $4c
DP_PREF     = $4e
DP_RANK     = $50
DP_ST_FRAME = $52
DP_ACC      = $54
DP_ROW      = $56
DP_WOFF     = $58
DP_NGROUPS  = $5a
DP_INP      = $5c
DP_TBLP     = $5e
DP_TA       = $60   ; 3 words: -a, 0, +a
DP_TB       = $66   ; 3 words: -b, 0, +b
DP_TC       = $6c   ; 3 words: -c, 0, +c
DP_R_SKEY   = $72
DP_R_KIND   = $74
DP_R_DKEY   = $76
DP_R_TOP    = $78
DP_KEYA     = $7a
DP_KEYB     = $7c

; ---------------------------------------------------------------- WRAM map
W_DONE        = $0200   ; u8 (1 = done)
W_N_DONE      = $0202   ; u16 LE
W_TOTAL_FRM   = $0204   ; u16 LE (incremented in NMI)

FEATS_BUF     = $0400   ; 18 bytes i8
HID_BUF       = $0420   ; 15 bytes i8
W_RESULTS     = $0500   ; up to 64 * 32 = 2048 bytes ($0500..$0CFF)

CUR_SCENE     = $1000   ; 256 bytes copy of current scene from Bank 1
SC_KIT        = CUR_SCENE + $00
SC_TIME       = CUR_SCENE + $01
SC_N_PLAN     = CUR_SCENE + $02
SC_N_REL      = CUR_SCENE + $03
SC_N_OBJS     = CUR_SCENE + $04
SC_N_DRESSED  = CUR_SCENE + $05
SC_HW_FLAGS   = CUR_SCENE + $06
SC_PRIMARY    = CUR_SCENE + $07
SC_MAX_SPR    = CUR_SCENE + $08
SC_MAX_SLIV   = CUR_SCENE + $09
SC_HORIZON    = CUR_SCENE + $0a
SC_SEAMS      = CUR_SCENE + $0b
SC_REPEATS    = CUR_SCENE + $0c
SC_LMASS      = CUR_SCENE + $0d
SC_RMASS      = CUR_SCENE + $0e
SC_DET_CNT    = CUR_SCENE + $0f
SC_DRESSED    = CUR_SCENE + $10
SC_PLAN_ITEMS = CUR_SCENE + $18
SC_PLAN_RELS  = CUR_SCENE + $24
SC_OBJS       = CUR_SCENE + $34

T3_TABLES     = $1200   ; up to 6 * 54 = 324 bytes

; Bank 1 fixed layout (patched at T4SCRIT1 anchor at $01:8000)
B1_NSCENES    = $8008
B1_WHID_T3    = $8010   ; 15 * 6 = 90 bytes
B1_BHID       = $806a   ; 15 * 2 = 30 bytes
B1_WSCORE_T3  = $8088   ; 5 bytes
B1_BSCORE     = $808d   ; 2 bytes

; Defect codes
DEF_NONE          = 0
DEF_MISSING_SUBJ  = 1
DEF_FALLBACK_SIGN = 2
DEF_PLAN_REL      = 3
DEF_CLIPPED       = 4
DEF_CONTRAST      = 5
DEF_SNES_LIMITS   = 6
DEF_OVERLAP       = 7
DEF_GROUND        = 8

; Relation codes
R_ON        = 1
R_BY        = 2
R_IN        = 3
R_UNDER     = 4
R_NEARWATER = 5

; Object flag bits
CF_PROP          = $01
CF_TC            = $02
CF_WALL          = $04
CF_GROUND_BAD    = $08
CF_NEAR_WATER    = $10
CF_RAMP_COLLAPSE = $20
CF_DEPENDENT     = $40
CF_BG_EXEMPT     = $80

; Thresholds matching composer_critic.rs
MIN_OPAQUE_PX    = 8
MIN_RAMP_SPAN    = 2400
MIN_FG_CONTRAST  = 2000
MAX_LINE_SPR     = 32
MAX_LINE_SLIV    = 34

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
    ; Zero direct page $00..$7F
    ldx #$0000
@zdp:
    stz z:$00,x
    inx
    inx
    cpx #$0080
    bcc @zdp

    ; Zero status + WRAM result region ($0500..$0CFF)
    sep #$20
    .a8
    stz a:W_DONE
    rep #$20
    .a16
    stz a:W_N_DONE
    stz a:W_TOTAL_FRM

    cli

    ; Load N_SCENES from Bank $01:$8008
    lda f:$018008
    cmp #65
    bcc @ns_ok
    lda #64
@ns_ok:
    sta z:DP_NSCENES
    stz z:DP_SCENE

@scene_loop:
    lda z:DP_SCENE
    cmp z:DP_NSCENES
    bcc @do_scene
    jmp @all_done

@do_scene:
    lda a:W_TOTAL_FRM
    sta z:DP_ST_FRAME

    ; Copy 256-byte scene from $01:(81 + scene):00 to CUR_SCENE ($1000)
    lda z:DP_SCENE
    clc
    adc #$0081
    xba                     ; low byte = $00, high byte = $81 + scene
    sta z:DP_PTR0
    sep #$20
    .a8
    lda #$01
    sta z:DP_PTR0+2
    rep #$20
    .a16
    ldy #$0000
@cp_sc:
    lda [DP_PTR0],y
    sta a:CUR_SCENE,y
    iny
    iny
    cpy #$0100
    bcc @cp_sc

    ; Run exact checklist gate + feature extraction + T3 learned tie-breaker
    jsr eval_exact_and_features
    jsr eval_learned_t3
    jsr compute_final_rank

    ; Write 32-byte result at W_RESULTS + scene * 32
    lda z:DP_SCENE
    asl a
    asl a
    asl a
    asl a
    asl a
    clc
    adc #W_RESULTS
    tax

    sep #$20
    .a8
    lda z:DP_LEGAL
    sta a:0,x
    lda z:DP_EXSCORE
    sta a:1,x
    lda z:DP_WDEF
    sta a:2,x
    lda z:DP_WTGT
    sta a:3,x
    lda z:DP_DMASK
    sta a:4,x
    lda z:DP_CPASS
    sta a:5,x
    lda z:DP_CTOT
    sta a:6,x
    lda #$01
    sta a:7,x
    rep #$20
    .a16

    lda z:DP_PREF
    sta a:8,x
    lda z:DP_RANK
    sta a:10,x

    ; Copy 18 feature bytes to +12..+29
    stx z:DP_OUTP
    ldy #$0000
@cp_ft:
    sep #$20
    .a8
    lda a:FEATS_BUF,y
    ldx z:DP_OUTP
    sta a:12,x
    rep #$20
    .a16
    inc z:DP_OUTP
    iny
    cpy #18
    bcc @cp_ft

    ; Store elapsed frames at +30..+31
    lda z:DP_SCENE
    asl a
    asl a
    asl a
    asl a
    asl a
    clc
    adc #W_RESULTS
    tax
    lda a:W_TOTAL_FRM
    sec
    sbc z:DP_ST_FRAME
    sta a:30,x

    inc z:DP_SCENE
    jmp @scene_loop

@all_done:
    lda z:DP_NSCENES
    sta a:W_N_DONE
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
    inc a:W_TOTAL_FRM
    pla
    rti

irq:
    rti

; ---------------------------------------------------------------- Tables
OBJ_OFFS:
    .word SC_OBJS + 0
    .word SC_OBJS + 20
    .word SC_OBJS + 40
    .word SC_OBJS + 60
    .word SC_OBJS + 80
    .word SC_OBJS + 100
    .word SC_OBJS + 120
    .word SC_OBJS + 140

BIT_TBL:
    .byte $00, $01, $02, $04, $08, $10, $20, $40, $80

PRIO_TBL:
    .byte 0, 105, 120, 100, 90, 85, 110, 80, 75

T3_GOFF:
    .word 0, 54, 108, 162, 216, 270

; ---------------------------------------------------------------- Helpers
; Sign-extend low byte of A to signed 16-bit, setting N/Z flags honestly.
.proc sext8
    and #$00ff
    bit #$0080
    beq @pos
    ora #$ff00
@pos:
    cmp #0
    rts
.endproc

; Arithmetic right shift by 1 (floor shift matching Rust i16 >> 1).
.proc asr1
    cmp #$8000
    ror a
    rts
.endproc

; Signed 16-bit abs(A).
.proc abs16
    cmp #0
    bpl @ok
    eor #$ffff
    inc a
@ok:
    rts
.endproc

; Clamp signed 16-bit A into [-127, 127], returning low byte in A (u16).
.proc clamp_i8
    sta z:DP_TMP0
    ; if A < -127 -> -127
    sec
    sbc #$ff81
    bvc @nv1
    eor #$8000
@nv1:
    bpl @chk_hi
    lda #$ff81
    rts
@chk_hi:
    lda z:DP_TMP0
    ; if 127 < A -> 127
    lda #127
    sec
    sbc z:DP_TMP0
    bvc @nv2
    eor #$8000
@nv2:
    bpl @keep
    lda #127
    rts
@keep:
    lda z:DP_TMP0
    rts
.endproc

; Clamp signed 16-bit A into [DP_TMP4, DP_TMP5].
.proc clamp_s16
    sta z:DP_TMP0
    sec
    sbc z:DP_TMP4
    bvc @nv1
    eor #$8000
@nv1:
    bpl @chk_hi
    lda z:DP_TMP4
    rts
@chk_hi:
    lda z:DP_TMP5
    sec
    sbc z:DP_TMP0
    bvc @nv2
    eor #$8000
@nv2:
    bpl @keep
    lda z:DP_TMP5
    rts
@keep:
    lda z:DP_TMP0
    rts
.endproc

; Signed min(A, DP_TMP1) -> A
.proc min_s16
    sta z:DP_TMP0
    sec
    sbc z:DP_TMP1
    bvc @nv
    eor #$8000
@nv:
    bmi @ret_a
    lda z:DP_TMP1
    rts
@ret_a:
    lda z:DP_TMP0
    rts
.endproc

; Signed max(A, DP_TMP1) -> A
.proc max_s16
    sta z:DP_TMP0
    sec
    sbc z:DP_TMP1
    bvc @nv
    eor #$8000
@nv:
    bpl @ret_a
    lda z:DP_TMP1
    rts
@ret_a:
    lda z:DP_TMP0
    rts
.endproc

; Unsigned |A - DP_TMP1| -> A
.proc abs_diff_u16
    cmp z:DP_TMP1
    bcs @a_ge
    sta z:DP_TMP0
    lda z:DP_TMP1
    sec
    sbc z:DP_TMP0
    rts
@a_ge:
    sec
    sbc z:DP_TMP1
    rts
.endproc

; Record defect: A = defect code (1..8), Y = target byte.
.proc record_defect
    tax
    lda a:BIT_TBL,x
    and #$00ff
    ora z:DP_DMASK
    sta z:DP_DMASK
    lda a:PRIO_TBL,x
    and #$00ff
    cmp z:DP_WPRIO
    bcc @done
    beq @done
    sta z:DP_WPRIO
    txa
    sta z:DP_WDEF
    tya
    and #$00ff
    sta z:DP_WTGT
@done:
    rts
.endproc

; Find first object with key == A. Returns WRAM ptr in A, or 0 if not found.
.proc find_obj_by_key
    sta z:DP_TMP7
    lda a:SC_N_OBJS
    and #$00ff
    cmp #9
    bcc @n_ok
    lda #8
@n_ok:
    sta z:DP_TMP6
    ldy #$0000
@lp:
    cpy z:DP_TMP6
    bcs @not_found
    tya
    asl a
    tax
    lda a:OBJ_OFFS,x
    tax
    lda a:0,x
    and #$00ff
    cmp z:DP_TMP7
    beq @found
    iny
    bra @lp
@found:
    txa
    rts
@not_found:
    lda #$0000
    rts
.endproc

; Check if DP_KEYA and DP_KEYB are related in SC_PLAN_RELS (direct or shared target).
; Returns A = 1 if related, 0 otherwise.
.proc check_objs_related
    lda a:SC_N_REL
    and #$00ff
    cmp #5
    bcc @nr_ok
    lda #4
@nr_ok:
    sta z:DP_TMP6
    ldy #$0000
@dir_lp:
    cpy z:DP_TMP6
    bcs @chk_shared
    tya
    asl a
    asl a
    tax
    lda a:SC_PLAN_RELS+1,x
    and #$00ff
    cmp #R_NEARWATER
    beq @dir_nxt
    lda a:SC_PLAN_RELS,x
    and #$00ff
    sta z:DP_TMP0           ; s
    lda a:SC_PLAN_RELS+2,x
    and #$00ff
    sta z:DP_TMP1           ; d
    lda z:DP_TMP0
    cmp z:DP_KEYA
    bne @dir_rev
    lda z:DP_TMP1
    cmp z:DP_KEYB
    beq @yes
@dir_rev:
    lda z:DP_TMP0
    cmp z:DP_KEYB
    bne @dir_nxt
    lda z:DP_TMP1
    cmp z:DP_KEYA
    beq @yes
@dir_nxt:
    iny
    bra @dir_lp

@chk_shared:
    ldy #$0000
@sh_i:
    cpy z:DP_TMP6
    bcs @no
    tya
    asl a
    asl a
    tax
    lda a:SC_PLAN_RELS+1,x
    and #$00ff
    cmp #R_NEARWATER
    beq @sh_i_nxt
    lda a:SC_PLAN_RELS,x
    and #$00ff
    cmp z:DP_KEYA
    bne @sh_i_nxt
    lda a:SC_PLAN_RELS+2,x
    and #$00ff
    sta z:DP_TMP2           ; d1
    ; inner scan for s2 == KEYB and d2 == d1
    sty z:DP_TMP3
    ldy #$0000
@sh_j:
    cpy z:DP_TMP6
    bcs @sh_i_rest
    tya
    asl a
    asl a
    tax
    lda a:SC_PLAN_RELS+1,x
    and #$00ff
    cmp #R_NEARWATER
    beq @sh_j_nxt
    lda a:SC_PLAN_RELS,x
    and #$00ff
    cmp z:DP_KEYB
    bne @sh_j_nxt
    lda a:SC_PLAN_RELS+2,x
    and #$00ff
    cmp z:DP_TMP2
    beq @yes
@sh_j_nxt:
    iny
    bra @sh_j
@sh_i_rest:
    ldy z:DP_TMP3
@sh_i_nxt:
    iny
    bra @sh_i

@yes:
    lda #$0001
    rts
@no:
    lda #$0000
    rts
.endproc

; ---------------------------------------------------------------- Exact Checklist + Features
.proc eval_exact_and_features
    stz z:DP_DMASK
    stz z:DP_WDEF
    lda #$00ff
    sta z:DP_WTGT
    stz z:DP_WPRIO
    stz z:DP_CPASS
    stz z:DP_CTOT
    stz z:DP_EDGE

    ; ---- 1. Planned subjects & exact counts ----
    lda a:SC_N_PLAN
    and #$00ff
    cmp #7
    bcc @np_ok
    lda #6
@np_ok:
    sta z:DP_TMP5           ; n_plan
    stz z:DP_IDX
@p1_lp:
    lda z:DP_IDX
    cmp z:DP_TMP5
    bcs @p1_done
    inc z:DP_CTOT
    asl a
    tax
    lda a:SC_PLAN_ITEMS,x
    and #$00ff
    sta z:DP_TMP0           ; pkey
    lda a:SC_PLAN_ITEMS+1,x
    and #$00ff
    sta z:DP_TMP1           ; want

    ; Count objects with o.key == pkey
    stz z:DP_TMP2           ; got
    lda a:SC_N_OBJS
    and #$00ff
    cmp #9
    bcc @p1_no_ok
    lda #8
@p1_no_ok:
    sta z:DP_TMP3
    ldy #$0000
@p1_cnt:
    cpy z:DP_TMP3
    bcs @p1_chk
    tya
    asl a
    tax
    lda a:OBJ_OFFS,x
    tax
    lda a:0,x
    and #$00ff
    cmp z:DP_TMP0
    bne @p1_cnxt
    inc z:DP_TMP2
@p1_cnxt:
    iny
    bra @p1_cnt
@p1_chk:
    lda z:DP_TMP2
    cmp z:DP_TMP1
    bcc @p1_miss
    inc z:DP_CPASS
    bra @p1_nxt
@p1_miss:
    lda #DEF_MISSING_SUBJ
    ldy z:DP_TMP0
    jsr record_defect
@p1_nxt:
    inc z:DP_IDX
    bra @p1_lp
@p1_done:

    ; ---- 2. Fallback sign / unrequested substitution check ----
    lda a:SC_N_OBJS
    and #$00ff
    cmp #9
    bcc @p2_no_ok
    lda #8
@p2_no_ok:
    sta z:DP_TMP4           ; n_objs
    stz z:DP_IDX
@p2_lp:
    lda z:DP_IDX
    cmp z:DP_TMP4
    bcs @p2_done
    asl a
    tax
    lda a:OBJ_OFFS,x
    tax
    lda a:0,x
    and #$00ff
    sta z:DP_TMP0           ; o.key
    lda a:1,x
    and #$00ff
    sta z:DP_TMP1           ; o.flags

    ; Is o.key in SC_PLAN_ITEMS[0..n_plan]?
    ldy #$0000
@p2_inpl:
    cpy z:DP_TMP5
    bcs @p2_not_pl
    tya
    asl a
    tax
    lda a:SC_PLAN_ITEMS,x
    and #$00ff
    cmp z:DP_TMP0
    beq @p2_nxt
    iny
    bra @p2_inpl

@p2_not_pl:
    ; Allowed only if (flags & CF_PROP) != 0 AND o.key in SC_DRESSED[0..n_dressed]
    lda z:DP_TMP1
    and #CF_PROP
    beq @p2_fail
    lda a:SC_N_DRESSED
    and #$00ff
    cmp #5
    bcc @p2_nd_ok
    lda #4
@p2_nd_ok:
    sta z:DP_TMP2
    ldy #$0000
@p2_dr:
    cpy z:DP_TMP2
    bcs @p2_fail
    lda a:SC_DRESSED,y
    and #$00ff
    cmp z:DP_TMP0
    beq @p2_nxt
    iny
    bra @p2_dr

@p2_fail:
    lda #DEF_FALLBACK_SIGN
    ldy z:DP_TMP0
    jsr record_defect
@p2_nxt:
    inc z:DP_IDX
    bra @p2_lp
@p2_done:

    ; ---- 3. Planned relations ----
    lda a:SC_N_REL
    and #$00ff
    cmp #5
    bcc @p3_nr_ok
    lda #4
@p3_nr_ok:
    sta z:DP_TMP5
    stz z:DP_IDX
@p3_lp:
    lda z:DP_IDX
    cmp z:DP_TMP5
    bcc @p3_body
    jmp @p3_done
@p3_body:
    inc z:DP_CTOT
    asl a
    asl a
    tax
    lda a:SC_PLAN_RELS,x
    and #$00ff
    sta z:DP_R_SKEY
    lda a:SC_PLAN_RELS+1,x
    and #$00ff
    sta z:DP_R_KIND
    lda a:SC_PLAN_RELS+2,x
    and #$00ff
    sta z:DP_R_DKEY
    lda a:SC_PLAN_RELS+3,x
    and #$00ff
    sta z:DP_R_TOP

    lda z:DP_R_SKEY
    jsr find_obj_by_key
    beq @p3_fail_tramp
    sta z:DP_OBJA

    lda z:DP_R_KIND
    cmp #R_NEARWATER
    bne @p3_bin
    ldx z:DP_OBJA
    lda a:1,x
    and #CF_NEAR_WATER
    beq @p3_fail_tramp
    jmp @p3_pass

@p3_fail_tramp:
    jmp @p3_fail

@p3_bin:
    lda z:DP_R_DKEY
    jsr find_obj_by_key
    beq @p3_fail_tramp
    sta z:DP_OBJB

    ; Compute a_cx (TMP0), a_foot (TMP1), b_foot (TMP2)
    ldx z:DP_OBJA
    lda a:6,x               ; a.w
    and #$00ff
    lsr a
    clc
    adc a:2,x               ; a.x + (a.w >> 1)
    sta z:DP_TMP0           ; a_cx
    lda a:7,x               ; a.h
    and #$00ff
    clc
    adc a:4,x               ; a.y + a.h
    dec a
    sta z:DP_TMP1           ; a_foot

    ldx z:DP_OBJB
    lda a:7,x               ; b.h
    and #$00ff
    clc
    adc a:4,x               ; b.y + b.h
    dec a
    sta z:DP_TMP2           ; b_foot

    lda z:DP_R_KIND
    cmp #R_ON
    bne @p3_not_on
    ; R_ON: |a_foot - (b.y + top_hint - 1)| <= 2 && a_cx > b.x && a_cx < b.x + b.w
    ldx z:DP_OBJB
    lda a:4,x
    clc
    adc z:DP_R_TOP
    dec a                   ; top - 1
    sta z:DP_TMP3
    lda z:DP_TMP1
    sec
    sbc z:DP_TMP3
    jsr abs16
    cmp #3
    bcs @p3_fail_tramp
    ; a_cx > b.x  <=>  b.x < a_cx
    ldx z:DP_OBJB
    lda a:2,x
    sec
    sbc z:DP_TMP0
    bvc @on_nv1
    eor #$8000
@on_nv1:
    bpl @p3_fail_tramp
    ; a_cx < b.x + b.w
    lda a:6,x
    and #$00ff
    clc
    adc a:2,x
    sta z:DP_TMP3           ; b.x + b.w
    lda z:DP_TMP0
    sec
    sbc z:DP_TMP3
    bvc @on_nv2
    eor #$8000
@on_nv2:
    bpl @p3_fail_tramp
    jmp @p3_pass

@p3_not_on:
    cmp #R_IN
    bne @p3_not_in
    ; R_IN: a.x >= b.x && a.x+a.w <= b.x+b.w && a.y >= b.y && a_foot <= b_foot
    ldx z:DP_OBJA
    ldy z:DP_OBJB
    ; a.x < b.x -> fail
    lda a:2,x
    sec
    sbc a:2,y
    bvc @in_nv1
    eor #$8000
@in_nv1:
    bmi @p3_fail_in
    ; (b.x+b.w) < (a.x+a.w) -> fail
    lda a:6,x
    and #$00ff
    clc
    adc a:2,x
    sta z:DP_TMP3           ; a.x+a.w
    lda a:6,y
    and #$00ff
    clc
    adc a:2,y
    sec
    sbc z:DP_TMP3
    bvc @in_nv2
    eor #$8000
@in_nv2:
    bmi @p3_fail_in
    ; a.y < b.y -> fail
    lda a:4,x
    sec
    sbc a:4,y
    bvc @in_nv3
    eor #$8000
@in_nv3:
    bmi @p3_fail_in
    ; b_foot < a_foot -> fail
    lda z:DP_TMP2
    sec
    sbc z:DP_TMP1
    bvc @in_nv4
    eor #$8000
@in_nv4:
    bmi @p3_fail_in
    jmp @p3_pass
@p3_fail_in:
    jmp @p3_fail

@p3_not_in:
    cmp #R_BY
    bne @p3_not_by
    ; R_BY: max(a.x - (b.x+b.w), b.x - (a.x+a.w)) <= 32 && |a_foot - b_foot| <= 20
    ldx z:DP_OBJA
    ldy z:DP_OBJB
    lda a:6,y
    and #$00ff
    clc
    adc a:2,y
    sta z:DP_TMP3           ; b.x+b.w
    lda a:2,x
    sec
    sbc z:DP_TMP3
    sta z:DP_TMP4           ; g1
    lda a:6,x
    and #$00ff
    clc
    adc a:2,x
    sta z:DP_TMP3           ; a.x+a.w
    lda a:2,y
    sec
    sbc z:DP_TMP3
    sta z:DP_TMP1           ; wait! preserve a_foot in TMP1? Use TMP6!
    ; Oops: reload a_foot carefully. Let's compute gap in A vs DP_TMP4.
    pha                     ; push g2
    lda z:DP_TMP4
    sta z:DP_TMP3           ; g1
    pla                     ; g2
    ; max(g1, g2):
    sta z:DP_TMP4           ; g2
    sec
    sbc z:DP_TMP3
    bvc @by_nv1
    eor #$8000
@by_nv1:
    bpl @by_g2
    lda z:DP_TMP3
    bra @by_chk_gap
@by_g2:
    lda z:DP_TMP4
@by_chk_gap:
    ; fail if 32 < gap (signed)
    sta z:DP_TMP3
    lda #32
    sec
    sbc z:DP_TMP3
    bvc @by_nv2
    eor #$8000
@by_nv2:
    bmi @p3_fail
    ; recompute |a_foot - b_foot| <= 20
    ldx z:DP_OBJA
    lda a:7,x
    and #$00ff
    clc
    adc a:4,x
    dec a
    sec
    sbc z:DP_TMP2
    jsr abs16
    cmp #21
    bcs @p3_fail
    bra @p3_pass

@p3_not_by:
    cmp #R_UNDER
    bne @p3_fail
    ; R_UNDER: b_foot < a.y
    ldx z:DP_OBJA
    lda z:DP_TMP2
    sec
    sbc a:4,x
    bvc @un_nv
    eor #$8000
@un_nv:
    bpl @p3_fail

@p3_pass:
    inc z:DP_CPASS
    bra @p3_nxt
@p3_fail:
    lda #DEF_PLAN_REL
    ldy z:DP_R_SKEY
    jsr record_defect
@p3_nxt:
    inc z:DP_IDX
    jmp @p3_lp
@p3_done:

    ; ---- 4 & 5. Readability & BGR555 Contrast / H6 Night-Ramp ----
    inc z:DP_CTOT
    lda #$0001
    sta z:DP_ALL_RD
    sta z:DP_ALL_CT
    stz z:DP_ANY_SJ
    lda #31000
    sta z:DP_MIN_FG
    sta z:DP_MIN_SP

    lda a:SC_N_OBJS
    and #$00ff
    cmp #9
    bcc @p4_no_ok
    lda #8
@p4_no_ok:
    sta z:DP_TMP5
    stz z:DP_IDX
@p4_lp:
    lda z:DP_IDX
    cmp z:DP_TMP5
    bcc @p4_body
    jmp @p4_done
@p4_body:
    asl a
    tax
    lda a:OBJ_OFFS,x
    sta z:DP_OBJA
    tax
    lda a:1,x               ; flags
    and #$00ff
    sta z:DP_TMP0
    ; skip if (flags & CF_WALL) != 0
    bit #CF_WALL
    beq @p4_nw
    jmp @p4_nxt
@p4_nw:
    ; skip if (flags & CF_PROP) != 0 && (flags & CF_TC) == 0
    bit #CF_PROP
    beq @p4_chk
    bit #CF_TC
    bne @p4_chk
    jmp @p4_nxt

@p4_chk:
    lda #$0001
    sta z:DP_ANY_SJ

    ; vx0 = max(0, x) -> TMP2
    ldx z:DP_OBJA
    stz z:DP_TMP1
    lda a:2,x
    jsr max_s16
    sta z:DP_TMP2           ; vx0
    ; vx1 = min(256, x + w) -> TMP3
    ldx z:DP_OBJA
    lda #256
    sta z:DP_TMP1
    lda a:6,x
    and #$00ff
    clc
    adc a:2,x
    jsr min_s16
    sec
    sbc z:DP_TMP2
    stz z:DP_TMP1
    jsr max_s16
    sta z:DP_TMP2           ; vw

    ; vy0 = max(0, y) -> TMP3
    ldx z:DP_OBJA
    stz z:DP_TMP1
    lda a:4,x
    jsr max_s16
    sta z:DP_TMP3           ; vy0
    ; vy1 = min(160, y + h)
    ldx z:DP_OBJA
    lda #160
    sta z:DP_TMP1
    lda a:7,x
    and #$00ff
    clc
    adc a:4,x
    jsr min_s16
    sec
    sbc z:DP_TMP3
    stz z:DP_TMP1
    jsr max_s16
    sta z:DP_TMP3           ; vh

    ; Check vw >= 8, vh >= 8, vw >= w - (w>>2), vh >= h - (h>>2), opaque >= MIN_OPAQUE_PX
    lda z:DP_TMP2
    cmp #8
    bcc @p4_clip
    lda z:DP_TMP3
    cmp #8
    bcc @p4_clip
    ldx z:DP_OBJA
    lda a:6,x
    and #$00ff
    sta z:DP_TMP4
    lsr a
    lsr a
    sta z:DP_TMP1
    lda z:DP_TMP4
    sec
    sbc z:DP_TMP1           ; min_w
    cmp z:DP_TMP2
    beq @p4_w_ok
    bcs @p4_clip
@p4_w_ok:
    lda a:7,x
    and #$00ff
    sta z:DP_TMP4
    lsr a
    lsr a
    sta z:DP_TMP1
    lda z:DP_TMP4
    sec
    sbc z:DP_TMP1           ; min_h
    cmp z:DP_TMP3
    beq @p4_h_ok
    bcs @p4_clip
@p4_h_ok:
    lda a:10,x              ; opaque_px
    cmp #MIN_OPAQUE_PX
    bcs @p4_rd_ok
@p4_clip:
    stz z:DP_ALL_RD
    ldx z:DP_OBJA
    lda a:0,x
    and #$00ff
    tay
    lda #DEF_CLIPPED
    jsr record_defect
@p4_rd_ok:

    ; Check edge_touch: x < 0 || x+w > 256 || y < 0 || y+h > 160
    ldx z:DP_OBJA
    lda a:2,x
    bmi @p4_et
    lda a:6,x
    and #$00ff
    clc
    adc a:2,x
    cmp #257
    bcs @p4_et
    lda a:4,x
    bmi @p4_et
    lda a:7,x
    and #$00ff
    clc
    adc a:4,x
    cmp #161
    bcc @p4_no_et
@p4_et:
    lda #$0001
    sta z:DP_EDGE
@p4_no_et:

    ; Contrast & H6 ramp span
    ldx z:DP_OBJA
    ; span = max_l.saturating_sub(min_l)
    lda a:16,x              ; max_l
    cmp a:12,x              ; min_l
    bcs @sp_sub
    lda #$0000
    bra @sp_got
@sp_sub:
    sec
    sbc a:12,x
@sp_got:
    sta z:DP_TMP2           ; span
    cmp z:DP_MIN_SP
    bcs @sp_nmin
    sta z:DP_MIN_SP
@sp_nmin:
    ; fg_c = max(|max_l - bg_l|, |mid_l - bg_l|)
    lda a:18,x              ; bg_l
    sta z:DP_TMP1
    lda a:16,x              ; max_l
    jsr abs_diff_u16
    sta z:DP_TMP3           ; d1
    ldx z:DP_OBJA
    lda a:18,x
    sta z:DP_TMP1
    lda a:14,x              ; mid_l
    jsr abs_diff_u16
    cmp z:DP_TMP3
    bcs @fg_got
    lda z:DP_TMP3
@fg_got:
    sta z:DP_TMP3           ; fg_c
    cmp z:DP_MIN_FG
    bcs @fg_nmin
    sta z:DP_MIN_FG
@fg_nmin:
    ; Check ramp_bad
    ldx z:DP_OBJA
    lda a:1,x
    and #CF_RAMP_COLLAPSE
    bne @p4_cbad
    lda a:9,x               ; used_colors
    and #$00ff
    cmp #2
    bcc @p4_chk_fg
    lda z:DP_TMP2           ; span
    cmp #MIN_RAMP_SPAN
    bcc @p4_cbad
    lda a:16,x              ; max_l
    cmp #MIN_RAMP_SPAN
    bcc @p4_cbad
@p4_chk_fg:
    lda z:DP_TMP3           ; fg_c
    cmp #MIN_FG_CONTRAST
    bcs @p4_nxt
@p4_cbad:
    stz z:DP_ALL_CT
    lda a:0,x
    and #$00ff
    tay
    lda #DEF_CONTRAST
    jsr record_defect

@p4_nxt:
    inc z:DP_IDX
    jmp @p4_lp
@p4_done:
    lda z:DP_ALL_RD
    beq @p4_sk1
    inc z:DP_CPASS
@p4_sk1:
    inc z:DP_CTOT
    lda z:DP_ALL_CT
    beq @p4_sk2
    inc z:DP_CPASS
@p4_sk2:
    lda z:DP_ANY_SJ
    bne @p4_has_sj
    stz z:DP_MIN_FG
    stz z:DP_MIN_SP
@p4_has_sj:

    ; ---- 6. SNES PPU hardware limits ----
    inc z:DP_CTOT
    lda a:SC_HW_FLAGS
    and #$00ff
    bne @p6_fail
    lda a:SC_MAX_SPR
    and #$00ff
    cmp #MAX_LINE_SPR + 1
    bcs @p6_fail
    lda a:SC_MAX_SLIV
    and #$00ff
    cmp #MAX_LINE_SLIV + 1
    bcs @p6_fail
    inc z:DP_CPASS
    bra @p6_done
@p6_fail:
    lda a:SC_MAX_SLIV
    and #$00ff
    tay
    lda #DEF_SNES_LIMITS
    jsr record_defect
@p6_done:

    ; ---- 7. Severe unrelated overlap & min_gap ----
    inc z:DP_CTOT
    lda #$0001
    sta z:DP_NO_OV
    lda #80
    sta z:DP_MIN_GAP

    lda a:SC_N_OBJS
    and #$00ff
    cmp #9
    bcc @p7_no_ok
    lda #8
@p7_no_ok:
    sta z:DP_TMP5
    stz z:DP_IDX
@p7_i:
    lda z:DP_IDX
    cmp z:DP_TMP5
    bcc @p7_ibody
    jmp @p7_done
@p7_ibody:
    asl a
    tax
    lda a:OBJ_OFFS,x
    sta z:DP_OBJA
    tax
    lda a:1,x
    and #(CF_WALL | CF_BG_EXEMPT)
    beq @p7_jstart
    jmp @p7_inxt
@p7_jstart:
    lda a:0,x
    and #$00ff
    sta z:DP_KEYA
    lda z:DP_IDX
    inc a
    sta z:DP_JDX
@p7_j:
    lda z:DP_JDX
    cmp z:DP_TMP5
    bcc @p7_jbody
    jmp @p7_inxt
@p7_jbody:
    asl a
    tax
    lda a:OBJ_OFFS,x
    sta z:DP_OBJB
    tax
    lda a:1,x
    and #(CF_WALL | CF_BG_EXEMPT)
    beq @p7_jok
    jmp @p7_jnxt
@p7_jok:
    lda a:0,x
    and #$00ff
    sta z:DP_KEYB
    jsr check_objs_related
    beq @p7_unrel
    jmp @p7_jnxt

@p7_unrel:
    ; gx = max(a.x - (b.x+b.w), b.x - (a.x+a.w)) -> TMP2
    ldx z:DP_OBJA
    ldy z:DP_OBJB
    lda a:6,y
    and #$00ff
    clc
    adc a:2,y
    sta z:DP_TMP0           ; b.x+b.w
    lda a:2,x
    sec
    sbc z:DP_TMP0
    sta z:DP_TMP1           ; g1
    lda a:6,x
    and #$00ff
    clc
    adc a:2,x
    sta z:DP_TMP0           ; a.x+a.w
    lda a:2,y
    sec
    sbc z:DP_TMP0           ; g2
    jsr max_s16
    sta z:DP_TMP2           ; gx

    ; gy = max(a.y - (b.y+b.h), b.y - (a.y+a.h)) -> TMP3
    ldx z:DP_OBJA
    ldy z:DP_OBJB
    lda a:7,y
    and #$00ff
    clc
    adc a:4,y
    sta z:DP_TMP0
    lda a:4,x
    sec
    sbc z:DP_TMP0
    sta z:DP_TMP1
    lda a:7,x
    and #$00ff
    clc
    adc a:4,x
    sta z:DP_TMP0
    lda a:4,y
    sec
    sbc z:DP_TMP0
    jsr max_s16
    sta z:DP_TMP1
    lda z:DP_TMP2
    jsr max_s16             ; g = max(gx, gy)
    ; min_gap = min(min_gap, g)
    sta z:DP_TMP1
    lda z:DP_MIN_GAP
    jsr min_s16
    sta z:DP_MIN_GAP

    ; ow = min(a.x+a.w, b.x+b.w) - max(a.x, b.x)
    ldx z:DP_OBJA
    ldy z:DP_OBJB
    lda a:6,x
    and #$00ff
    clc
    adc a:2,x
    sta z:DP_TMP1           ; a.x+a.w
    lda a:6,y
    and #$00ff
    clc
    adc a:2,y
    jsr min_s16
    sta z:DP_TMP2           ; right
    ldx z:DP_OBJA
    ldy z:DP_OBJB
    lda a:2,x
    sta z:DP_TMP1
    lda a:2,y
    jsr max_s16             ; left
    sta z:DP_TMP0
    lda z:DP_TMP2
    sec
    sbc z:DP_TMP0
    sta z:DP_TMP2           ; ow
    bmi @p7_jnxt
    beq @p7_jnxt

    ; oh = min(a.y+a.h, b.y+b.h) - max(a.y, b.y)
    ldx z:DP_OBJA
    ldy z:DP_OBJB
    lda a:7,x
    and #$00ff
    clc
    adc a:4,x
    sta z:DP_TMP1
    lda a:7,y
    and #$00ff
    clc
    adc a:4,y
    jsr min_s16
    sta z:DP_TMP3
    ldx z:DP_OBJA
    ldy z:DP_OBJB
    lda a:4,x
    sta z:DP_TMP1
    lda a:4,y
    jsr max_s16
    sta z:DP_TMP0
    lda z:DP_TMP3
    sec
    sbc z:DP_TMP0
    sta z:DP_TMP3           ; oh
    bmi @p7_jnxt
    beq @p7_jnxt

    ; Severe iff ow > (min(a.w, b.w) >> 1) && oh > (min(a.h, b.h) >> 1)
    ldx z:DP_OBJA
    ldy z:DP_OBJB
    lda a:6,x
    and #$00ff
    sta z:DP_TMP0
    lda a:6,y
    and #$00ff
    cmp z:DP_TMP0
    bcc @mw_b
    lda z:DP_TMP0
@mw_b:
    lsr a                   ; mw >> 1
    cmp z:DP_TMP2
    bcs @p7_jnxt            ; not > (mw >> 1)
    lda a:7,x
    and #$00ff
    sta z:DP_TMP0
    lda a:7,y
    and #$00ff
    cmp z:DP_TMP0
    bcc @mh_b
    lda z:DP_TMP0
@mh_b:
    lsr a                   ; mh >> 1
    cmp z:DP_TMP3
    bcs @p7_jnxt            ; not > (mh >> 1)
    stz z:DP_NO_OV
    lda z:DP_KEYB
    tay
    lda #DEF_OVERLAP
    jsr record_defect

@p7_jnxt:
    inc z:DP_JDX
    jmp @p7_j
@p7_inxt:
    inc z:DP_IDX
    jmp @p7_i
@p7_done:
    lda z:DP_NO_OV
    beq @p7_sk
    inc z:DP_CPASS
@p7_sk:

    ; ---- 8. Grounding ----
    inc z:DP_CTOT
    lda #$0001
    sta z:DP_ALL_GR
    stz z:DP_IDX
@p8_lp:
    lda z:DP_IDX
    cmp z:DP_TMP5
    bcs @p8_done
    asl a
    tax
    lda a:OBJ_OFFS,x
    tax
    lda a:1,x
    and #CF_DEPENDENT
    bne @p8_nxt
    lda a:1,x
    and #CF_GROUND_BAD
    beq @p8_nxt
    stz z:DP_ALL_GR
    lda a:0,x
    and #$00ff
    tay
    lda #DEF_GROUND
    jsr record_defect
@p8_nxt:
    inc z:DP_IDX
    bra @p8_lp
@p8_done:
    lda z:DP_ALL_GR
    beq @p8_sk
    inc z:DP_CPASS
@p8_sk:

    ; ---- Primary object geometry + soft exact_score + 18 features ----
    lda a:SC_N_OBJS
    and #$00ff
    beq @no_prim
    dec a
    sta z:DP_TMP0           ; n_objs - 1
    lda a:SC_PRIMARY
    and #$00ff
    cmp z:DP_TMP0
    bcc @pr_ok
    lda z:DP_TMP0
@pr_ok:
    asl a
    tax
    lda a:OBJ_OFFS,x
    sta z:DP_OBJA
    bra @got_prim
@no_prim:
    lda #SC_OBJS            ; zeroed object
    sta z:DP_OBJA
@got_prim:
    ; p_cx -> TMP2, p_cy -> TMP3
    ldx z:DP_OBJA
    lda a:6,x
    and #$00ff
    lsr a
    clc
    adc a:2,x
    sta z:DP_TMP2           ; p_cx
    lda a:7,x
    and #$00ff
    lsr a
    clc
    adc a:4,x
    sta z:DP_TMP3           ; p_cy

    ; d_thirds
    stz z:DP_D_THIRDS
    lda a:6,x
    and #$00ff
    cmp #140
    bcs @dt_done
    lda z:DP_TMP2
    sec
    sbc #85
    jsr abs16
    sta z:DP_TMP1
    lda z:DP_TMP2
    sec
    sbc #171
    jsr abs16
    jsr min_s16
    sta z:DP_D_THIRDS
@dt_done:

    ; d_hor (if kit == 0)
    stz z:DP_D_HOR
    lda a:SC_KIT
    and #$00ff
    bne @dh_done
    lda a:SC_HORIZON
    and #$00ff
    sec
    sbc #53
    jsr abs16
    sta z:DP_TMP1
    lda a:SC_HORIZON
    and #$00ff
    sec
    sbc #107
    jsr abs16
    jsr min_s16
    sta z:DP_D_HOR
@dh_done:

    ; lr_diff -> TMP4, lr_sum -> TMP5
    lda a:SC_RMASS
    and #$00ff
    sta z:DP_TMP1
    lda a:SC_LMASS
    and #$00ff
    jsr abs_diff_u16
    sta z:DP_TMP4           ; lr_diff
    lda a:SC_LMASS
    and #$00ff
    clc
    adc z:DP_TMP1
    sta z:DP_TMP5           ; lr_sum

    ; legal & exact_score
    lda z:DP_DMASK
    beq @is_legal_sc
    jmp @not_legal
@is_legal_sc:
    lda #$0001
    sta z:DP_LEGAL
    ; soft penalty in TMP6
    stz z:DP_TMP6
    ; (d_thirds >> 2).min(12)
    lda z:DP_D_THIRDS
    lsr a
    lsr a
    cmp #12
    bcc @sp1
    lda #12
@sp1:
    clc
    adc z:DP_TMP6
    sta z:DP_TMP6
    ; (d_hor >> 2).min(10)
    lda z:DP_D_HOR
    lsr a
    lsr a
    cmp #10
    bcc @sp2
    lda #10
@sp2:
    clc
    adc z:DP_TMP6
    sta z:DP_TMP6
    ; (seams << 1).min(16)
    lda a:SC_SEAMS
    and #$00ff
    asl a
    cmp #16
    bcc @sp3
    lda #16
@sp3:
    clc
    adc z:DP_TMP6
    sta z:DP_TMP6
    ; (repeats << 1).min(12)
    lda a:SC_REPEATS
    and #$00ff
    asl a
    cmp #12
    bcc @sp4
    lda #12
@sp4:
    clc
    adc z:DP_TMP6
    sta z:DP_TMP6
    ; if lr_diff > ((lr_sum * 3) >> 2) -> += 8
    lda z:DP_TMP5
    asl a
    clc
    adc z:DP_TMP5
    lsr a
    lsr a                   ; lr_thresh
    cmp z:DP_TMP4
    bcs @sp5
    lda z:DP_TMP6
    clc
    adc #8
    sta z:DP_TMP6
@sp5:
    lda z:DP_EDGE
    beq @sp6
    lda z:DP_TMP6
    clc
    adc #10
    sta z:DP_TMP6
@sp6:
    lda z:DP_TMP6
    cmp #45
    bcc @sp7
    lda #45
@sp7:
    sta z:DP_TMP0
    lda #100
    sec
    sbc z:DP_TMP0
    sta z:DP_EXSCORE
    bra @build_feats

@not_legal:
    stz z:DP_LEGAL
    lda z:DP_CPASS
    asl a
    asl a
    cmp #35
    bcc @nl1
    lda #35
@nl1:
    sta z:DP_EXSCORE
    lda z:DP_DMASK
    and #$0022              ; bit 1 (FALLBACK_SIGN) | bit 5 (SNES_LIMITS)
    beq @build_feats
    lda z:DP_EXSCORE
    cmp #15
    bcc @build_feats
    lda #15
    sta z:DP_EXSCORE

@build_feats:
    ; f[0] = clamp_i8(64 - min(127, d_thirds << 1))
    lda z:DP_D_THIRDS
    asl a
    cmp #127
    bcc @f0_ok
    lda #127
@f0_ok:
    sta z:DP_TMP0
    lda #64
    sec
    sbc z:DP_TMP0
    jsr clamp_i8
    sep #$20
    .a8
    sta a:FEATS_BUF+0
    rep #$20
    .a16

    ; f[1] = clamp_i8(64 - min(127, |p_cy - 88| << 1))
    lda z:DP_TMP3
    sec
    sbc #88
    jsr abs16
    asl a
    cmp #127
    bcc @f1_ok
    lda #127
@f1_ok:
    sta z:DP_TMP0
    lda #64
    sec
    sbc z:DP_TMP0
    jsr clamp_i8
    sep #$20
    .a8
    sta a:FEATS_BUF+1
    rep #$20
    .a16

    ; f[2] = clamp_i8((p_cx - 128) >> 1)
    lda z:DP_TMP2
    sec
    sbc #128
    jsr asr1
    jsr clamp_i8
    sep #$20
    .a8
    sta a:FEATS_BUF+2
    rep #$20
    .a16

    ; f[3] = clamp_s16(min(p.x, 256 - (p.x + p.w)), -64, 64)
    ldx z:DP_OBJA
    lda a:6,x
    and #$00ff
    clc
    adc a:2,x
    sta z:DP_TMP0
    lda #256
    sec
    sbc z:DP_TMP0
    sta z:DP_TMP1
    lda a:2,x
    jsr min_s16
    ldy #$ffc0              ; -64
    sty z:DP_TMP4
    ldy #64
    sty z:DP_TMP5
    jsr clamp_s16
    sep #$20
    .a8
    sta a:FEATS_BUF+3
    rep #$20
    .a16

    ; f[4] = clamp_s16(min(p.y, 160 - (p.y + p.h)), -64, 64)
    ldx z:DP_OBJA
    lda a:7,x
    and #$00ff
    clc
    adc a:4,x
    sta z:DP_TMP0
    lda #160
    sec
    sbc z:DP_TMP0
    sta z:DP_TMP1
    lda a:4,x
    jsr min_s16
    ldy #$ffc0
    sty z:DP_TMP4
    ldy #64
    sty z:DP_TMP5
    jsr clamp_s16
    sep #$20
    .a8
    sta a:FEATS_BUF+4
    rep #$20
    .a16

    ; f[5] = coast ? clamp_i8(64 - min(127, d_hor * 3)) : 32
    lda a:SC_KIT
    and #$00ff
    bne @f5_nc
    lda z:DP_D_HOR
    asl a
    clc
    adc z:DP_D_HOR
    cmp #127
    bcc @f5_ok
    lda #127
@f5_ok:
    sta z:DP_TMP0
    lda #64
    sec
    sbc z:DP_TMP0
    jsr clamp_i8
    bra @f5_st
@f5_nc:
    lda #32
@f5_st:
    sep #$20
    .a8
    sta a:FEATS_BUF+5
    rep #$20
    .a16

    ; f[6] = clamp_i8(64 - min(127, lr_diff))
    lda a:SC_RMASS
    and #$00ff
    sta z:DP_TMP1
    lda a:SC_LMASS
    and #$00ff
    jsr abs_diff_u16
    cmp #127
    bcc @f6_ok
    lda #127
@f6_ok:
    sta z:DP_TMP0
    lda #64
    sec
    sbc z:DP_TMP0
    jsr clamp_i8
    sep #$20
    .a8
    sta a:FEATS_BUF+6
    rep #$20
    .a16

    ; f[7] = clamp_i8(((lmass + rmass) >> 1) - 48)
    lda a:SC_LMASS
    and #$00ff
    sta z:DP_TMP0
    lda a:SC_RMASS
    and #$00ff
    clc
    adc z:DP_TMP0
    lsr a
    sec
    sbc #48
    jsr clamp_i8
    sep #$20
    .a8
    sta a:FEATS_BUF+7
    rep #$20
    .a16

    ; f[8] = clamp_i8((min_fg_contrast >> 6) - 32)
    lda z:DP_MIN_FG
    lsr a
    lsr a
    lsr a
    lsr a
    lsr a
    lsr a
    sec
    sbc #32
    jsr clamp_i8
    sep #$20
    .a8
    sta a:FEATS_BUF+8
    rep #$20
    .a16

    ; f[9] = clamp_i8((min_ramp_span >> 6) - 40)
    lda z:DP_MIN_SP
    lsr a
    lsr a
    lsr a
    lsr a
    lsr a
    lsr a
    sec
    sbc #40
    jsr clamp_i8
    sep #$20
    .a8
    sta a:FEATS_BUF+9
    rep #$20
    .a16

    ; f[10] = clamp_i8(64 - min(127, seams << 4))
    lda a:SC_SEAMS
    and #$00ff
    asl a
    asl a
    asl a
    asl a
    cmp #127
    bcc @f10_ok
    lda #127
@f10_ok:
    sta z:DP_TMP0
    lda #64
    sec
    sbc z:DP_TMP0
    jsr clamp_i8
    sep #$20
    .a8
    sta a:FEATS_BUF+10
    rep #$20
    .a16

    ; f[11] = clamp_i8(64 - min(127, repeats << 4))
    lda a:SC_REPEATS
    and #$00ff
    asl a
    asl a
    asl a
    asl a
    cmp #127
    bcc @f11_ok
    lda #127
@f11_ok:
    sta z:DP_TMP0
    lda #64
    sec
    sbc z:DP_TMP0
    jsr clamp_i8
    sep #$20
    .a8
    sta a:FEATS_BUF+11
    rep #$20
    .a16

    ; f[12] = clamp_i8(det_count * 12 - 24)
    lda a:SC_DET_CNT
    and #$00ff
    asl a
    asl a                   ; *4
    sta z:DP_TMP0
    asl a                   ; *8
    clc
    adc z:DP_TMP0           ; *12
    sec
    sbc #24
    jsr clamp_i8
    sep #$20
    .a8
    sta a:FEATS_BUF+12
    rep #$20
    .a16

    ; f[13] = clamp_s16(min_gap - 16, -64, 64)
    lda z:DP_MIN_GAP
    sec
    sbc #16
    ldy #$ffc0
    sty z:DP_TMP4
    ldy #64
    sty z:DP_TMP5
    jsr clamp_s16
    sep #$20
    .a8
    sta a:FEATS_BUF+13
    rep #$20
    .a16

    ; f[14] = clamp_s16((34 - max_line_sliv) * 3, -64, 96)
    lda a:SC_MAX_SLIV
    and #$00ff
    sta z:DP_TMP0
    lda #34
    sec
    sbc z:DP_TMP0
    sta z:DP_TMP0
    asl a
    clc
    adc z:DP_TMP0
    ldy #$ffc0
    sty z:DP_TMP4
    ldy #96
    sty z:DP_TMP5
    jsr clamp_s16
    sep #$20
    .a8
    sta a:FEATS_BUF+14
    rep #$20
    .a16

    ; f[15] = time == 2 ? 64 : time == 1 ? 0 : -32
    lda a:SC_TIME
    and #$00ff
    cmp #2
    beq @f15_2
    cmp #1
    beq @f15_1
    lda #$ffe0              ; -32
    bra @f15_st
@f15_1:
    lda #0
    bra @f15_st
@f15_2:
    lda #64
@f15_st:
    sep #$20
    .a8
    sta a:FEATS_BUF+15
    rep #$20
    .a16

    ; f[16] = clamp_s16(p.w + p.h - 64, -64, 64)
    ldx z:DP_OBJA
    lda a:6,x
    and #$00ff
    sta z:DP_TMP0
    lda a:7,x
    and #$00ff
    clc
    adc z:DP_TMP0
    sec
    sbc #64
    ldy #$ffc0
    sty z:DP_TMP4
    ldy #64
    sty z:DP_TMP5
    jsr clamp_s16
    sep #$20
    .a8
    sta a:FEATS_BUF+16
    rep #$20
    .a16

    ; f[17] = 64
    sep #$20
    .a8
    lda #64
    sta a:FEATS_BUF+17
    rep #$20
    .a16
    rts
.endproc

; ---------------------------------------------------------------- T3Gray Learned Critic
; Build DP_NGROUPS T3 27-entry i16 lookup tables from WRAM i8 array at DP_INP into T3_TABLES.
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
    sta z:DP_TA+4           ; +a
    eor #$ffff
    inc a
    sta z:DP_TA+0           ; -a
    stz z:DP_TA+2           ; 0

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

    ; 3x3x3 nested sums -> 27 words (54 bytes) at DP_TBLP
    ldy z:DP_TBLP
    stz z:DP_TMP0           ; d0 = 0,2,4
@d0:
    stz z:DP_TMP1           ; d1 = 0,2,4
@d1:
    ldx z:DP_TMP0
    lda z:DP_TA,x
    ldx z:DP_TMP1
    clc
    adc z:DP_TB,x
    sta z:DP_TMP2           ; sa + sb
    ; d2 = 0, 2, 4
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

.proc eval_learned_t3
    ; Layer 1: 18 -> 15 (T3Gray, 6 groups) + ReLU + >>3 clamp 127
    lda #FEATS_BUF
    sta z:DP_INP
    lda #6
    sta z:DP_NGROUPS
    jsr build_t3_tables

    stz z:DP_ROW
    stz z:DP_WOFF
@l1_row:
    lda z:DP_ROW
    cmp #15
    bcs @l2
    ; Load BHID[row] from $01:806A + row*2
    asl a
    tax
    lda f:$010000 + B1_BHID,x
    sta z:DP_ACC

    ; Sum 6 T3 groups
    stz z:DP_IDX
@l1_grp:
    lda z:DP_IDX
    cmp #6
    bcs @l1_act
    lda z:DP_WOFF
    clc
    adc z:DP_IDX
    tax
    lda f:$010000 + B1_WHID_T3,x
    and #$00ff              ; pre-doubled 0..=52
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
    bra @l1_grp

@l1_act:
    lda z:DP_ACC
    bmi @l1_zero
    beq @l1_zero
    lsr a
    lsr a
    lsr a
    cmp #127
    bcc @l1_st
    lda #127
    bra @l1_st
@l1_zero:
    lda #$0000
@l1_st:
    ldx z:DP_ROW
    sep #$20
    .a8
    sta a:HID_BUF,x
    rep #$20
    .a16

    lda z:DP_WOFF
    clc
    adc #6
    sta z:DP_WOFF
    inc z:DP_ROW
    bra @l1_row

@l2:
    ; Layer 2: 15 -> 1 (T3Gray, 5 groups) clamped [-2048, 2048]
    lda #HID_BUF
    sta z:DP_INP
    lda #5
    sta z:DP_NGROUPS
    jsr build_t3_tables

    lda f:$010000 + B1_BSCORE
    sta z:DP_ACC
    stz z:DP_IDX
@l2_grp:
    lda z:DP_IDX
    cmp #5
    bcs @l2_done
    tax
    lda f:$010000 + B1_WSCORE_T3,x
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
    bra @l2_grp

@l2_done:
    ldy #$f800              ; -2048
    sty z:DP_TMP4
    ldy #2048
    sty z:DP_TMP5
    lda z:DP_ACC
    jsr clamp_s16
    sta z:DP_PREF
    rts
.endproc

; Hard legality gate: illegal scenes ALWAYS rank -32000 + exact_score (< -31900).
.proc compute_final_rank
    lda z:DP_LEGAL
    bne @is_legal
    lda #$8300              ; -32000
    clc
    adc z:DP_EXSCORE
    sta z:DP_RANK
    rts
@is_legal:
    lda z:DP_EXSCORE
    asl a
    asl a
    asl a
    asl a
    asl a
    asl a                   ; exact_score * 64
    clc
    adc z:DP_PREF
    sta z:DP_RANK
    rts
.endproc

; ---------------------------------------------------------------- Bank 1 patch anchor
.segment "SOUND1"
    .byte "T4SCRIT1", 0

; ---------------------------------------------------------------- SNES header & vectors
.segment "HEADER"
    .byte "T4S PICTURE CRITIC   " ; 21 bytes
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
