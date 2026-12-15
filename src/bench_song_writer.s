; Native 65816 Song Writer (#83), Harmony-Aware Cadence (#42), and A Good Measure
; Live Read-It-Back Candidate Selector with Runtime-Hook Pose Log (#200, #97).
; 256 KiB SlowROM LoROM ($20), 100% Mode-7 safe (zero $211B-$2120 / $4202/$4203 writes).
;
; Bank 1 ($01:8000, SOUND1): packed t4s-pkg-v1 family 6 song-writer weights:
;   $8000..$8007 : magic "T4SSW01\0"
;   $8008..$8009 : num_cases (u16)
;   $800a..$800b : num_cadence (u16)
;   $8010..$808f : W_CAND[8][16] (i8 feature weights for 8-feature candidate scoring)
;   $8090..$809f : B_CAND[8] (i16 bias per feature class / slot)
;   $80a0..$80df : W_HARM[3][16] (i8 harmony-aware cadence weights: rest=0, G2=1, A2=2)
;   $80e0..$80e5 : B_HARM[3] (i16 bias)
;
; Bank 2 ($02:8000, SOUND2):
;   $8000..$81ff : 8 Read-it-back candidate cases x 64 B:
;                    +0: recipe_slot (u8, offset inside 48-byte recipe 27..39)
;                    +1: rule_fallback_line (u8)
;                    +2: cand_line[3] (3 bytes)
;                    +5: pad (3 bytes)
;                    +8..+55: 3 candidates x 16 bytes signed i8 features (48 B)
;                    +56..+63: base recipe metadata [topic, feel, key, prog, ...]
;   $8200..$82ff : 8 harmony-aware cadence cases x 32 B:
;                    +0..+15: 16 i8 features (pickup, prior_bass, locked_chord_harmony, intent)
;                    +16: target class (0=rest, 1=G2, 2=A2)
;                    +17..+31: pad

.p816
.smart
.include "hw.inc"
.include "ppu_init.inc"

RDNMI        = $4210
HVBJOY       = $4212
JOY1L        = $4218

W_CANARY     = $01b0
W_DONE       = $0200 ; u8  = 1 when finished
W_NMI_CNT    = $0202 ; u16 = VBlank NMI counter
W_CANCELLED  = $0204 ; u8  = 1 if B cancelled mid-scoring
W_FOOTER_MD  = $0205 ; u8  = 1 MODEL ON, 0 RULE WRITER FALLBACK
W_CUR_CASE   = $0206 ; u16
W_NUM_CASES  = $0208 ; u16
W_NUM_CAD    = $020a ; u16
W_POSE_CNT   = $020c ; u16 = number of runtime-hook pose log entries
W_STEP_CNT   = $020e ; u16 = number of completed scoring steps
W_CASE_OFF   = $0210 ; u16
W_CAND_IDX   = $0212 ; u16
W_BEST_IDX   = $0214 ; u16
W_BEST_SCR   = $0216 ; i16
W_ACC        = $0218 ; i16
W_TMP0       = $021a ; u16
W_TMP1       = $021c ; u16
W_OUT_CUR    = $021e ; u16
W_RULE_LINE  = $0220 ; u8
W_REC_SLOT   = $0221 ; u8

; Output areas:
;   $0300..$032f : 48-byte A Good Measure Recipe updated by live Read-it-back choice
;   $0340..$03bf : Case results: 8 cases x 16 B = [chosen_line, chosen_idx, cancelled, footer_md,
;                  score0(i16), score1(i16), score2(i16), rule_line, slot, 0,0,0,0]
;   $0400..$04ff : Matt runtime-hook pose log (#200/#97): up to 64 x 4 B = [case, step, pose, nmi_lo]
;   $0500..$053f : Harmony-aware cadence results (#42): 8 cases x 8 B = [best_cls, target, s0(i16), s1(i16), s2(i16)]
W_RECIPE     = $0300
W_CASE_OUT   = $0340
W_POSE_LOG   = $0400
W_CAD_OUT    = $0500

; Bank 1 tables ($01:8000)
SW_NUM_CASES = $8008
SW_NUM_CAD   = $800a
SW_W_CAND    = $8010 ; 16 bytes signed i8 weights for candidate scoring
SW_B_CAND    = $8090 ; i16 bias
SW_W_HARM    = $80a0 ; 3 x 16 bytes signed i8 weights
SW_B_HARM    = $80e0 ; 3 x i16 bias

MODEL_BANK   = $01
CANARY_VAL   = $ac35

; Matt pose IDs (strictly tied to runtime step commits, never timer-faked)
POSE_PENCIL  = 1
POSE_MOUTH   = 2
POSE_CROSS   = 3
POSE_DONE    = 4
POSE_FALLBK  = 5

.segment "CODE"

.proc rti_stub
    rti
.endproc

.proc nmi_isr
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

; Wait 1 VBlank NMI and return JOY1L in A (16-bit).
.proc poll_pad
    .a16
    .i16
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
    lda JOY1L
    rts
.endproc

; Append 4-byte runtime-hook pose entry [W_CUR_CASE, step_id(A lo), pose_id(A hi), W_NMI_CNT_LO].
.proc log_pose
    .a16
    .i16
    pha
    lda a:W_POSE_CNT
    cmp #64
    bcs @full
    asl
    asl
    tax
    sep #$20
    .a8
    lda a:W_CUR_CASE
    sta a:W_POSE_LOG+0,x
    lda a:W_NMI_CNT
    sta a:W_POSE_LOG+3,x
    rep #$20
    .a16
    pla
    sep #$20
    .a8
    sta a:W_POSE_LOG+1,x ; step
    xba
    sta a:W_POSE_LOG+2,x ; pose
    rep #$20
    .a16
    inc a:W_POSE_CNT
    rts
@full:
    pla
    rts
.endproc

; Signed 8x8 -> 16-bit shift-add multiply (100% Mode-7 safe: zero $211B/$4202 writes).
; Input: W_TMP0 (i8 sign-extended in low byte), W_TMP1 (i8 in low byte). Output: A (i16).
.proc mul_s8_s8
    .a16
    .i16
    sep #$20
    .a8
    lda #0
    sta a:W_TMP1+1 ; sign flag (safe from 16-bit W_TMP0 shifts!)
    lda a:W_TMP0
    bpl @a_pos
    eor #$ff
    inc a
    sta a:W_TMP0
    inc a:W_TMP1+1
@a_pos:
    lda a:W_TMP1
    bpl @b_pos
    eor #$ff
    inc a
    sta a:W_TMP1
    inc a:W_TMP1+1
@b_pos:
    rep #$20
    .a16
    lda #0
    sta a:W_ACC
    lda a:W_TMP0
    and #$00ff
    sta a:W_TMP0 ; multiplicand (16-bit)
    ldy #8
@bit:
    sep #$20
    .a8
    lsr a:W_TMP1
    rep #$20
    .a16
    bcc @no_add
    lda a:W_ACC
    clc
    adc a:W_TMP0
    sta a:W_ACC
@no_add:
    asl a:W_TMP0
    dey
    bne @bit
    lda a:W_TMP1+1
    and #$0001
    beq @done
    lda #0
    sec
    sbc a:W_ACC
    rts
@done:
    lda a:W_ACC
    rts
.endproc

; Dot product of 16 signed i8 features at $02:(8000+X) with 16 signed i8 weights at $01:(Y).
; Returns signed 16-bit dot product in A.
.proc dot16_s8
    .a16
    .i16
    stz a:W_OUT_CUR ; running sum
    lda #16
    sta a:W_CAND_IDX ; loop counter (saved/used locally)
@lp:
    sep #$20
    .a8
    lda f:$028000,x
    sta a:W_TMP0
    lda a:0,y
    sta a:W_TMP1
    rep #$20
    .a16
    phx
    phy
    jsr mul_s8_s8
    clc
    adc a:W_OUT_CUR
    sta a:W_OUT_CUR
    ply
    plx
    inx
    iny
    dec a:W_CAND_IDX
    bne @lp
    lda a:W_OUT_CUR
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

    lda #MODEL_BANK
    pha
    plb

    ; Zero WRAM $0200..$05ff
    rep #$20
    .a16
    ldx #0
@clr:
    stz a:$0200,x
    inx
    inx
    cpx #$0400
    bne @clr

    ; Enable VBlank NMI + auto-joypad for real-time B-cancel and runtime-hook NMI timestamps
    sep #$20
    .a8
    lda #$81
    sta NMITIMEN
    rep #$20
    .a16

    lda a:SW_NUM_CASES
    sta a:W_NUM_CASES
    lda a:SW_NUM_CAD
    sta a:W_NUM_CAD
    lda #1
    sta a:W_FOOTER_MD

    ; --- Part 1: Score all Read-it-back candidate cases (#83 + #200 + #97) ---
    stz a:W_CUR_CASE
@case_lp:
    lda a:W_CUR_CASE
    cmp a:W_NUM_CASES
    bcc @do_case
    jmp @part2_cadence
@do_case:
    ; Case offset = W_CUR_CASE * 64
    asl
    asl
    asl
    asl
    asl
    asl
    sta a:W_CASE_OFF

    ; Read recipe_slot and rule_fallback_line
    tax
    sep #$20
    .a8
    lda f:$028000,x
    sta a:W_REC_SLOT
    lda f:$028001,x
    sta a:W_RULE_LINE
    rep #$20
    .a16

    ; Step 0 commit -> Matt picks up pencil
    jsr poll_pad
    lda #(POSE_PENCIL << 8) | 0
    jsr log_pose

    ; Score candidate 0
    lda a:W_CASE_OFF
    clc
    adc #8
    tax
    ldy #SW_W_CAND
    jsr dot16_s8
    clc
    adc a:SW_B_CAND
    sta a:W_BEST_SCR ; store s0 temporarily in case output +4
    pha ; push s0
    inc a:W_STEP_CNT

    ; Step 1 commit -> Matt mouths candidate 1; check B ($8000) cancel!
    jsr poll_pad
    bit #$8000
    beq @no_can1
    jmp @cancel_case
@no_can1:
    lda #(POSE_MOUTH << 8) | 1
    jsr log_pose

    ; Score candidate 1
    lda a:W_CASE_OFF
    clc
    adc #24
    tax
    ldy #SW_W_CAND
    jsr dot16_s8
    clc
    adc a:SW_B_CAND
    pha ; push s1
    inc a:W_STEP_CNT

    ; Step 2 commit -> Matt crosses out loser; check B ($8000) cancel!
    jsr poll_pad
    bit #$8000
    beq @no_can2
    jmp @cancel_case_s1
@no_can2:
    lda #(POSE_CROSS << 8) | 2
    jsr log_pose

    ; Score candidate 2
    lda a:W_CASE_OFF
    clc
    adc #40
    tax
    ldy #SW_W_CAND
    jsr dot16_s8
    clc
    adc a:SW_B_CAND
    pha ; push s2
    inc a:W_STEP_CNT

    ; Write s2, s1, s0 into W_CASE_OUT[case * 16] and pick argmax!
    lda a:W_CUR_CASE
    asl
    asl
    asl
    asl
    clc
    adc #W_CASE_OUT
    tay
    pla ; s2
    sta a:8,y
    pla ; s1
    sta a:6,y
    pla ; s0
    sta a:4,y

    ; Signed argmax over s0 (+4), s1 (+6), s2 (+8)
    stz a:W_BEST_IDX
    lda a:4,y
    sta a:W_BEST_SCR
    ; Compare s1 > best (signed 16-bit)
    lda a:W_BEST_SCR
    sec
    sbc a:6,y
    bvc @c1_nv
    eor #$8000
@c1_nv:
    bpl @chk_s2
    lda a:6,y
    sta a:W_BEST_SCR
    lda #1
    sta a:W_BEST_IDX
@chk_s2:
    lda a:W_BEST_SCR
    sec
    sbc a:8,y
    bvc @c2_nv
    eor #$8000
@c2_nv:
    bpl @got_best
    lda a:8,y
    sta a:W_BEST_SCR
    lda #2
    sta a:W_BEST_IDX
@got_best:
    ; Look up chosen line ID = $02:(8000 + case_off + 2 + best_idx)
    lda a:W_CASE_OFF
    clc
    adc #2
    clc
    adc a:W_BEST_IDX
    tax
    sep #$20
    .a8
    lda f:$028000,x
    sta a:0,y ; chosen_line
    ; Write chosen line into 48-byte W_RECIPE[W_REC_SLOT]
    pha
    lda a:W_REC_SLOT
    rep #$20
    .a16
    and #$003f
    tax
    sep #$20
    .a8
    pla
    sta a:W_RECIPE,x
    lda a:W_BEST_IDX
    sta a:1,y ; chosen_idx
    lda #0
    sta a:2,y ; cancelled = 0
    lda #1
    sta a:3,y ; footer_md = 1 (MODEL ON)
    lda a:W_RULE_LINE
    sta a:10,y
    lda a:W_REC_SLOT
    sta a:11,y
    rep #$20
    .a16
    lda #(POSE_DONE << 8) | 3
    jsr log_pose
    inc a:W_CUR_CASE
    jmp @case_lp

@cancel_case_s1:
    pla ; pop s1
@cancel_case:
    pla ; pop s0
    ; Clean B-cancel fallback: restore W_RULE_LINE into W_RECIPE and set footer = 0!
    lda a:W_CUR_CASE
    asl
    asl
    asl
    asl
    clc
    adc #W_CASE_OUT
    tay
    sep #$20
    .a8
    lda #1
    sta a:W_CANCELLED
    sta a:2,y ; cancelled = 1
    lda #0
    sta a:W_FOOTER_MD
    sta a:3,y ; footer_md = 0 (RULE WRITER FALLBACK)
    lda #$ff
    sta a:1,y ; chosen_idx = $FF (fallback)
    lda a:W_RULE_LINE
    sta a:0,y ; chosen_line = rule fallback
    sta a:10,y
    lda a:W_REC_SLOT
    sta a:11,y
    rep #$20
    .a16
    and #$003f
    tax
    sep #$20
    .a8
    lda a:W_RULE_LINE
    sta a:W_RECIPE,x
    rep #$20
    .a16
    lda #(POSE_FALLBK << 8) | 3
    jsr log_pose
    inc a:W_CUR_CASE
    jmp @case_lp

    ; --- Part 2: Harmony-aware paired cadence scorer (#42) ---
@part2_cadence:
    stz a:W_CUR_CASE
@cad_lp:
    lda a:W_CUR_CASE
    cmp a:W_NUM_CAD
    bcc @do_cad
    jmp @all_done
@do_cad:
    ; Input offset = $0200 + case * 32
    asl
    asl
    asl
    asl
    asl
    clc
    adc #$0200
    sta a:W_CASE_OFF

    ; Output offset = W_CAD_OUT + case * 8
    lda a:W_CUR_CASE
    asl
    asl
    asl
    clc
    adc #W_CAD_OUT
    pha ; push out_ptr

    ; Score class 0 (rest), 1 (G2), 2 (A2)
    ldx a:W_CASE_OFF
    ldy #SW_W_HARM
    jsr dot16_s8
    clc
    adc a:SW_B_HARM
    pha ; push c0

    ldx a:W_CASE_OFF
    ldy #SW_W_HARM+16
    jsr dot16_s8
    clc
    adc a:SW_B_HARM+2
    pha ; push c1

    ldx a:W_CASE_OFF
    ldy #SW_W_HARM+32
    jsr dot16_s8
    clc
    adc a:SW_B_HARM+4
    sta a:W_TMP0 ; c2
    pla ; c1
    sta a:W_TMP1
    pla ; c0
    sta a:W_BEST_SCR
    pla ; out_ptr
    tay

    lda a:W_BEST_SCR
    sta a:2,y
    lda a:W_TMP1
    sta a:4,y
    lda a:W_TMP0
    sta a:6,y

    stz a:W_BEST_IDX
    lda a:W_BEST_SCR
    sec
    sbc a:W_TMP1
    bvc @h1_nv
    eor #$8000
@h1_nv:
    bpl @h_chk2
    lda a:W_TMP1
    sta a:W_BEST_SCR
    lda #1
    sta a:W_BEST_IDX
@h_chk2:
    lda a:W_BEST_SCR
    sec
    sbc a:W_TMP0
    bvc @h2_nv
    eor #$8000
@h2_nv:
    bpl @h_got
    lda #2
    sta a:W_BEST_IDX
@h_got:
    lda a:W_CASE_OFF
    clc
    adc #16
    tax
    sep #$20
    .a8
    lda a:W_BEST_IDX
    sta a:0,y
    lda f:$028000,x ; target
    sta a:1,y
    rep #$20
    .a16
    inc a:W_CUR_CASE
    jmp @cad_lp

@all_done:
    sep #$20
    .a8
    lda #1
    sta a:W_DONE
@halt:
    bra @halt
.endproc

.segment "SOUND1"
    .byte "T4S-SONG-WRITER-MODEL",0
    .res 2048 - 22

.segment "SOUND2"
    .byte "T4S-SONG-WRITER-CASES",0
    .res 2048 - 22

.segment "HEADER"
    .byte "SONG WRITER LIVE     "
    .byte $20, $00, $08, $00, $01, $00, $00
    .word 0, 0

.segment "VECTORS"
    .word 0, 0, rti_stub, rti_stub, rti_stub, nmi_isr, 0, rti_stub
    .word 0, 0, rti_stub, 0, rti_stub, nmi_isr, reset, rti_stub
