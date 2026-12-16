; Jackdaw (#159): a bird you teach by praise, with a learner you can read in SRAM.
; Original 65816 assembly. Builds cleanly on BOTH:
;   - 4 MiB FastROM HiROM ($31, cfg/hirom4m.cfg): cold trials/percepts bank at $C3:0000
;   - 6 MiB FastROM ExHiROM ($35, D24, cfg/exhirom6m.cfg, -D JACKDAW_EXHIROM):
;     hot code/font in lower FastROM ($80/$C1), cold trials/percepts in upper SlowROM ($41:0000).
;
; Aesthetic: period 1991-1995 clock-tower stone (Mode 1 BG3):
;   Field = slate/weathered stone ($2529), Ink = chalk white ($77BD),
;   Highlight = verdigris ($3E8A).
; Controls (pad only):
;   A      : Praise current cue/action (+1 Tsetlin update, advance lesson)
;   B      : Discourage ("no", -1 Tsetlin update, advance lesson)
;   Y      : Whistle / unpraised observation (0 reward = strict no-op, advance)
;   X      : Offer object / cycle percept manually
;   L / R  : Open / cycle "nest of thoughts" readable clause viewer
;   START  : Commit two-copy battery SRAM ($B0:6000 / $B0:7000, torn-write safe)
;   SELECT : "Forget me" clean-slate reset (TA=64, LFSR=$ACE1, lessons=0)
; Mode-7 safe: zero writes to $211B-$2120 or $4202/$4203.

.p816
.smart
.include "hw.inc"
.include "ppu_init.inc"

RDNMI        = $4210
HVBJOY       = $4212
JOY1L        = $4218
MDMAEN       = $420b

FONT_BANK    = $c1          ; $C1:0000 = 50 2bpp glyphs (800 B)
SRAM_P0      = $b06000      ; Two-copy journal Page 0 (512 B)
SRAM_P1      = $b07000      ; Two-copy journal Page 1 (512 B)

; Direct page ($20..$7F, D=$0000)
DP_LAST_PAD  = $20 ; u16
DP_EDGE      = $22 ; u16
DP_LFSR      = $24 ; u16 visible Galois LFSR ($B400)
DP_PERC      = $26 ; u8
DP_ACT       = $27 ; u8
DP_REW       = $28 ; i8
DP_CLAUSE    = $29 ; u8
DP_DIR       = $2a ; i8
DP_FIRE      = $2b ; u8
DP_TMP0      = $2c ; u16
DP_TMP1      = $2e ; u16
DP_CRC       = $30 ; u16
DP_PTR_LO    = $32 ; 24-bit cold-bank pointer
DP_PTR_HI    = $33
DP_PTR_BK    = $34
DP_PAL_ATTR  = $36 ; u16
DP_LIT_VAL   = $40 ; 16 bytes
DP_C_FIRE    = $50 ; 16 bytes
DP_VOTES     = $60 ; 4 bytes

; WRAM state ($0200..$05FF; verified by jackdaw-check)
W_CANARY     = $01b0 ; u16 = $AC35
W_READY      = $0200 ; u8  = 1 when booted
W_BOARD_KIND = $0201 ; u8  = 4 (HiROM 4M) or 6 (ExHiROM 6M)
W_COLD_SIG   = $0202 ; u16 = $4A44 ("JD") read from cold bank
W_LESSONS    = $0204 ; u16 = total controller lesson steps run
W_CUE_IDX    = $0206 ; u16 = current index in cold trial schedule
W_LAST_PRED  = $0208 ; u8  = bird's last predicted action (0..3)
W_THOUGHT_ON = $0209 ; u8  = 1 when thought viewer opened via L/R
W_THOUGHT_A  = $020a ; u8  = action shown in thought viewer (0..3)
W_ACTIVE_PG  = $020b ; u8  = 0, 1, or $FF
W_SRAM_GEN   = $020c ; u16 = two-copy SRAM generation
W_SRAM_OK    = $020e ; u8  = 1 if cold boot loaded valid SRAM
W_FORGOT     = $020f ; u8  = 1 if SELECT forget-me ran
W_TA_CRC     = $0210 ; u16 = CRC-16 of 256-byte TA table
W_FINAL_LFSR = $0212 ; u16 = mirror of DP_LFSR
W_NMI_CNT    = $0214 ; u16
W_HUD_DIRTY  = $0216 ; u8
W_COMMITS    = $0218 ; u16

W_THOUGHT_TX = $0240 ; 32 B readable rule text rendered by thought viewer
W_TA_MIRROR  = $0300 ; 256 B Tsetlin TA[16][16]
W_ACT_TRACE  = $0400 ; 256 B predicted action before each controller lesson
W_SRAM_WORK  = $0500 ; 280 B SRAM page staging buffer
W_BG3_MAP    = $1000 ; 2 KiB BG3 tilemap mirror

CANARY_VAL   = $ac35
LFSR_SEED    = $ace1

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
    sta $420d               ; FastROM MEMSEL=1
    lda #$80
    sta INIDISP
    ppu_quiet
    stz NMITIMEN
    stz HDMAEN
.ifdef JACKDAW_EXHIROM
    jml f:fast_entry
.else
    jml f:fast_entry + $800000
.endif
.endproc

marker_str:
    .byte "TOKENS4SNES-JACKDAW",0

.ifdef JACKDAW_EXHIROM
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

; Advance 16-bit Galois LFSR ($B400) once; returns low byte in A (A8).
.proc next_lfsr
    .a8
    .i16
    rep #$20
    .a16
    lda z:DP_LFSR
    lsr a
    bcc @no_xor
    eor #$b400
@no_xor:
    sta z:DP_LFSR
    sep #$20
    .a8
    rts
.endproc

; Exact TsetlinMachine evaluation (bit-identical to learners.rs & bench_learners.s).
.proc tsetlin_eval
    .a8
    .i16
    lda z:DP_PERC
    sta z:DP_TMP0
    ldx #0
@bit_lp:
    lsr z:DP_TMP0
    bcc @b0
    lda #1
    sta z:DP_LIT_VAL,x
    stz z:DP_LIT_VAL+8,x
    bra @bnx
@b0:
    stz z:DP_LIT_VAL,x
    lda #1
    sta z:DP_LIT_VAL+8,x
@bnx:
    inx
    cpx #8
    bne @bit_lp

    ldy #0
    ldx #0
@cl_lp:
    lda #1
    sta z:DP_FIRE
    stz z:DP_TMP0
    stz z:DP_TMP0+1
@lit_lp:
    lda a:W_TA_MIRROR,x
    cmp #65
    bcc @lit_ok
    phx
    ldx z:DP_TMP0
    lda z:DP_LIT_VAL,x
    plx                     ; note: plx modifies N/Z flags!
    cmp #0
    bne @lit_ok
    stz z:DP_FIRE
@lit_ok:
    inx
    inc z:DP_TMP0
    lda z:DP_TMP0
    cmp #16
    bne @lit_lp
    lda z:DP_FIRE
    sta a:DP_C_FIRE,y
    iny
    cpy #16
    bne @cl_lp

    ldx #0
    ldy #0
@v_lp:
    lda #4
    clc
    adc a:DP_C_FIRE,y
    clc
    adc a:DP_C_FIRE+2,y
    sec
    sbc a:DP_C_FIRE+1,y
    sec
    sbc a:DP_C_FIRE+3,y
    sta z:DP_VOTES,x
    iny
    iny
    iny
    iny
    inx
    cpx #4
    bne @v_lp

    lda z:DP_VOTES+0
    sta z:DP_TMP0
    lda #0
    sta z:DP_TMP1
    ldx #1
@am_lp:
    lda z:DP_VOTES,x
    cmp z:DP_TMP0
    beq @am_nx
    bcc @am_nx
    sta z:DP_TMP0
    txa
    sta z:DP_TMP1
@am_nx:
    inx
    cpx #4
    bne @am_lp
    lda z:DP_TMP1
    rts
.endproc

.proc update_one_clause
    .a8
    .i16
    rep #$20
    .a16
    lda z:DP_CLAUSE
    and #$000f
    tay
    asl
    asl
    asl
    asl
    tax
    sep #$20
    .a8
    lda a:DP_C_FIRE,y
    sta z:DP_FIRE

    lda z:DP_DIR
    bmi @type2
    lda z:DP_FIRE
    beq @t1_nofire
    stz z:DP_TMP1
    stz z:DP_TMP1+1
@t1_f_lp:
    jsr next_lfsr
    sta z:DP_TMP0
    ldy z:DP_TMP1
    lda a:DP_LIT_VAL,y
    beq @t1_false
    lda z:DP_TMP0
    cmp #80
    bcs @t1_nx
    lda a:W_TA_MIRROR,x
    cmp #128
    bcs @t1_nx
    inc a
    sta a:W_TA_MIRROR,x
    bra @t1_nx
@t1_false:
    lda z:DP_TMP0
    cmp #224
    bcs @t1_nx
    lda a:W_TA_MIRROR,x
    cmp #2
    bcc @t1_nx
    dec a
    sta a:W_TA_MIRROR,x
@t1_nx:
    inx
    inc z:DP_TMP1
    lda z:DP_TMP1
    cmp #16
    bne @t1_f_lp
    rts

@t1_nofire:
    stz z:DP_TMP1
@t1_nf_lp:
    jsr next_lfsr
    cmp #160
    bcs @t1_nf_nx
    lda a:W_TA_MIRROR,x
    cmp #2
    bcc @t1_nf_nx
    dec a
    sta a:W_TA_MIRROR,x
@t1_nf_nx:
    inx
    inc z:DP_TMP1
    lda z:DP_TMP1
    cmp #16
    bne @t1_nf_lp
    rts

@type2:
    lda z:DP_FIRE
    beq @t2_done
    stz z:DP_TMP1
    stz z:DP_TMP1+1
@t2_lp:
    ldy z:DP_TMP1
    lda a:DP_LIT_VAL,y
    bne @t2_nx
    lda a:W_TA_MIRROR,x
    cmp #65
    bcs @t2_nx
    inc a
    sta a:W_TA_MIRROR,x
@t2_nx:
    inx
    inc z:DP_TMP1
    lda z:DP_TMP1
    cmp #16
    bne @t2_lp
@t2_done:
    rts
.endproc

.proc tsetlin_update
    .a8
    .i16
    lda z:DP_REW
    bne @has_rew
    rts
@has_rew:
    jsr tsetlin_eval
    lda z:DP_REW
    bpl @praise
    lda z:DP_ACT
    rep #$20
    .a16
    and #$0003
    tax
    sep #$20
    .a8
    lda z:DP_VOTES,x
    cmp #3
    bcs @do_disc
    rts
@do_disc:
    lda z:DP_ACT
    asl
    asl
    sta z:DP_CLAUSE
    lda #$ff
    sta z:DP_DIR
    jsr update_one_clause
    inc z:DP_CLAUSE
    lda #1
    sta z:DP_DIR
    jsr update_one_clause
    inc z:DP_CLAUSE
    lda #$ff
    sta z:DP_DIR
    jsr update_one_clause
    inc z:DP_CLAUSE
    lda #1
    sta z:DP_DIR
    jsr update_one_clause
    rts
@praise:
    stz z:DP_CLAUSE
@all_cl:
    lda z:DP_CLAUSE
    lsr
    lsr
    rep #$20
    .a16
    and #$0003
    tax
    sep #$20
    .a8
    txa
    cmp z:DP_ACT
    beq @is_target
    lda z:DP_VOTES,x
    cmp #3
    bcc @skip_cl
    lda z:DP_CLAUSE
    and #1
    bne @dir_pos
    lda #$ff
    bra @do_upd
@is_target:
    lda z:DP_VOTES,x
    cmp #6
    bcs @skip_cl
    lda z:DP_CLAUSE
    and #1
    beq @dir_pos
    lda #$ff
    bra @do_upd
@dir_pos:
    lda #1
@do_upd:
    sta z:DP_DIR
    jsr update_one_clause
@skip_cl:
    inc z:DP_CLAUSE
    lda z:DP_CLAUSE
    cmp #16
    bne @all_cl
@done:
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

; Validate a 272-byte Jackdaw SRAM page already copied into W_SRAM_WORK:
;   +0..3   : "JDW1" commit magic
;   +4..5   : generation (u16)
;   +6..7   : DP_LFSR (u16)
;   +8..9   : W_LESSONS (u16)
;   +10..265: 256 B TA[16][16]
;   +266..267: CRC-16 over bytes 4..266
; Returns Carry SET if valid, Carry CLEAR if invalid.
.proc validate_sram_work
    .a8
    .i16
    lda a:W_SRAM_WORK+0
    cmp #'J'
    bne @bad
    lda a:W_SRAM_WORK+1
    cmp #'D'
    bne @bad
    lda a:W_SRAM_WORK+2
    cmp #'W'
    bne @bad
    lda a:W_SRAM_WORK+3
    cmp #'1'
    bne @bad
    ldx #(W_SRAM_WORK + 4)
    ldy #262
    jsr crc16_wram
    rep #$20
    .a16
    lda a:W_SRAM_WORK+266
    cmp z:DP_CRC
    sep #$20
    .a8
    bne @bad
    sec
    rts
@bad:
    clc
    rts
.endproc

; Accept W_SRAM_WORK into active WRAM state.
.proc accept_sram_work
    .a8
    .i16
    rep #$20
    .a16
    lda a:W_SRAM_WORK+4
    sta a:W_SRAM_GEN
    lda a:W_SRAM_WORK+6
    sta z:DP_LFSR
    lda a:W_SRAM_WORK+8
    sta a:W_LESSONS
    sep #$20
    .a8
    ldx #0
@cp:
    lda a:W_SRAM_WORK+10,x
    sta a:W_TA_MIRROR,x
    inx
    cpx #256
    bne @cp
    lda #1
    sta a:W_SRAM_OK
    rts
.endproc

; Cold-boot load two-copy battery SRAM ($B0:6000 Page 0 vs $B0:7000 Page 1).
.proc sram_boot_load
    .a8
    .i16
    lda #$ff
    sta a:W_ACTIVE_PG
    stz a:W_SRAM_OK

    ; Probe Page 0
    ldx #0
@rd0:
    lda f:SRAM_P0,x
    sta a:W_SRAM_WORK,x
    inx
    cpx #268
    bne @rd0
    jsr validate_sram_work
    bcc @try_p1
    jsr accept_sram_work
    stz a:W_ACTIVE_PG

@try_p1:
    ldx #0
@rd1:
    lda f:SRAM_P1,x
    sta a:W_SRAM_WORK,x
    inx
    cpx #268
    bne @rd1
    jsr validate_sram_work
    bcc @done
    lda a:W_ACTIVE_PG
    cmp #$ff
    beq @take_p1
    ; Asymmetric rollover: accept Page 1 iff pg0.gen + 1 == pg1.gen
    rep #$20
    .a16
    lda a:W_SRAM_GEN
    inc a
    cmp a:W_SRAM_WORK+4
    sep #$20
    .a8
    bne @done
@take_p1:
    jsr accept_sram_work
    lda #1
    sta a:W_ACTIVE_PG
@done:
    rts
.endproc

; Commit active Tsetlin learner state atomically to the INACTIVE SRAM journal page!
; Zeroes commit magic first, writes body+CRC, then writes "JDW1" commit magic last.
.proc sram_commit
    .a8
    .i16
    ; Build page in W_SRAM_WORK
    rep #$20
    .a16
    lda a:W_SRAM_GEN
    inc a
    sta a:W_SRAM_WORK+4
    lda z:DP_LFSR
    sta a:W_SRAM_WORK+6
    lda a:W_LESSONS
    sta a:W_SRAM_WORK+8
    sep #$20
    .a8
    ldx #0
@cp:
    lda a:W_TA_MIRROR,x
    sta a:W_SRAM_WORK+10,x
    inx
    cpx #256
    bne @cp
    ldx #(W_SRAM_WORK + 4)
    ldy #262
    jsr crc16_wram
    rep #$20
    .a16
    lda z:DP_CRC
    sta a:W_SRAM_WORK+266
    sep #$20
    .a8

    lda #'J'
    sta a:W_SRAM_WORK+0
    lda #'D'
    sta a:W_SRAM_WORK+1
    lda #'W'
    sta a:W_SRAM_WORK+2
    lda #'1'
    sta a:W_SRAM_WORK+3

    ; Target inactive page: if W_ACTIVE_PG == 0 -> write Page 1, else write Page 0!
    lda a:W_ACTIVE_PG
    beq @wr_p1

    ; Write Page 0 ($B0:6000): invalidate magic first!
    lda #0
    sta f:SRAM_P0+0
    sta f:SRAM_P0+1
    sta f:SRAM_P0+2
    sta f:SRAM_P0+3
    ldx #4
@lp0:
    lda a:W_SRAM_WORK,x
    sta f:SRAM_P0,x
    inx
    cpx #268
    bne @lp0
    lda #'J'
    sta f:SRAM_P0+0
    lda #'D'
    sta f:SRAM_P0+1
    lda #'W'
    sta f:SRAM_P0+2
    lda #'1'
    sta f:SRAM_P0+3
    stz a:W_ACTIVE_PG
    bra @finish

@wr_p1:
    lda #0
    sta f:SRAM_P1+0
    sta f:SRAM_P1+1
    sta f:SRAM_P1+2
    sta f:SRAM_P1+3
    ldx #4
@lp1:
    lda a:W_SRAM_WORK,x
    sta f:SRAM_P1,x
    inx
    cpx #268
    bne @lp1
    lda #'J'
    sta f:SRAM_P1+0
    lda #'D'
    sta f:SRAM_P1+1
    lda #'W'
    sta f:SRAM_P1+2
    lda #'1'
    sta f:SRAM_P1+3
    lda #1
    sta a:W_ACTIVE_PG

@finish:
    rep #$20
    .a16
    lda a:W_SRAM_WORK+4
    sta a:W_SRAM_GEN
    inc a:W_COMMITS
    sep #$20
    .a8
    rts
.endproc

; Render readable positive clause of action W_THOUGHT_A (0..3) into W_THOUGHT_TX (32 B).
; Format: "WHEN <LIT1> <LIT2> -> <ACT>" so players can read the bird's real TA clauses!
.proc format_thought
    .a8
    .i16
    ldx #0
    lda #' '
@clr:
    sta a:W_THOUGHT_TX,x
    inx
    cpx #32
    bne @clr

    ; Prefix "WHEN "
    lda #'W'
    sta a:W_THOUGHT_TX+0
    lda #'H'
    sta a:W_THOUGHT_TX+1
    lda #'E'
    sta a:W_THOUGHT_TX+2
    lda #'N'
    sta a:W_THOUGHT_TX+3
    lda #' '
    sta a:W_THOUGHT_TX+4

    ; Inspect positive clause c = W_THOUGHT_A * 4 (TA offset = c * 16 = W_THOUGHT_A * 64)
    rep #$20
    .a16
    lda a:W_THOUGHT_A
    and #$0003
    asl
    asl
    asl
    asl
    asl
    asl
    sta z:DP_TMP0           ; base TA offset
    sep #$20
    .a8

    ldx #5                  ; write cursor inside W_THOUGHT_TX (max 21)
    ldy #0                  ; lit = 0..15
@lit_lp:
    cpy #16
    bcs @put_act
    cpx #19
    bcs @put_act
    rep #$20
    .a16
    tya
    clc
    adc z:DP_TMP0
    phx
    tax
    sep #$20
    .a8
    lda a:W_TA_MIRROR,x
    plx
    cmp #65
    bcc @lit_nx
    ; Included literal! If lit >= 8, emit '!' then 3-char percept code (needs 5 cols <= 22).
    tya
    cmp #8
    bcc @pos_lit
    cpx #18
    bcs @put_act
    lda #'!'
    sta a:W_THOUGHT_TX,x
    inx
    tya
    sec
    sbc #8
@pos_lit:
    ; Copy 3-char percept tag from perc_tags[idx * 3]
    sta z:DP_TMP1
    asl a
    clc
    adc z:DP_TMP1
    phx
    rep #$20
    .a16
    and #$00ff
    tax
    sep #$20
    .a8
    lda f:perc_tags+0,x
    sta z:DP_FIRE
    lda f:perc_tags+1,x
    sta z:DP_DIR
    lda f:perc_tags+2,x
    sta z:DP_CLAUSE
    plx
    lda z:DP_FIRE
    sta a:W_THOUGHT_TX,x
    inx
    lda z:DP_DIR
    sta a:W_THOUGHT_TX,x
    inx
    lda z:DP_CLAUSE
    sta a:W_THOUGHT_TX,x
    inx
    lda #' '
    sta a:W_THOUGHT_TX,x
    inx
@lit_nx:
    iny
    bra @lit_lp

@put_act:
    ; Emit ":<ACT4>" at columns 23..30
    lda #':'
    sta a:W_THOUGHT_TX+22
    lda a:W_THOUGHT_A
    and #$03
    asl
    asl
    asl                     ; action * 8
    rep #$20
    .a16
    and #$00ff
    tax
    sep #$20
    .a8
    ldy #0
@act_cp:
    lda f:act_tags,x
    sta a:W_THOUGHT_TX+23,y
    inx
    iny
    cpy #8
    bne @act_cp
    rts
.endproc

perc_tags:
    .byte "BEL","KEY","CUP","RAI","WHI","PTL","PTR","DSK"
act_tags:
    .byte "FETCHKEY","RINGBELL","HOPPERCH","TILTCUP "

.proc ascii_to_tile
    .a8
    cmp #' '
    beq @sp
    cmp #'A'
    bcc @chk_d
    cmp #'Z'+1
    bcs @sp
    sec
    sbc #'A'-1
    rts
@chk_d:
    cmp #'0'
    bcc @chk_s
    cmp #'9'+1
    bcs @chk_s
    sec
    sbc #'0'-27
    rts
@chk_s:
    cmp #':'
    beq @s_col
    cmp #'!'
    beq @s_bang
    cmp #'-'
    beq @s_dash
@sp:
    lda #0
    rts
@s_col:
    lda #37
    rts
@s_dash:
    lda #38
    rts
@s_bang:
    lda #39
    rts
.endproc

; Write 32-byte ROM string at str_table+X to W_BG3_MAP row Y.
.proc draw_rom_row_32
    .a8
    .i16
    rep #$20
    .a16
    tya
    asl
    asl
    asl
    asl
    asl
    asl
    tay
    sep #$20
    .a8
    lda #32
    sta z:DP_TMP0
@lp:
    lda f:str_table,x
    jsr ascii_to_tile
    rep #$20
    .a16
    and #$00ff
    ora z:DP_PAL_ATTR
    sta a:W_BG3_MAP,y
    sep #$20
    .a8
    inx
    iny
    iny
    dec z:DP_TMP0
    bne @lp
    rts
.endproc

; Write 32-byte WRAM string at bank-0 X to W_BG3_MAP row Y.
.proc draw_row_32
    .a8
    .i16
    ; Y = row (0..27), X = src WRAM/ROM ptr (32 bytes)
    rep #$20
    .a16
    tya
    asl
    asl
    asl
    asl
    asl
    asl                     ; row * 64
    tay
    sep #$20
    .a8
    lda #32
    sta z:DP_TMP0
@lp:
    lda a:0,x
    jsr ascii_to_tile
    rep #$20
    .a16
    and #$00ff
    ora z:DP_PAL_ATTR
    sta a:W_BG3_MAP,y
    sep #$20
    .a8
    inx
    iny
    iny
    dec z:DP_TMP0
    bne @lp
    rts
.endproc

.proc dma_hud
    .a8
    .i16
    lda #$80
    sta VMAIN
    lda #$00
    sta VMADD
    lda #$10
    sta VMADD+1             ; VRAM $1000
    lda #$01
    sta $4300
    lda #$18
    sta $4301
    lda #<W_BG3_MAP
    sta $4302
    lda #>W_BG3_MAP
    sta $4303
    stz $4304
    lda #$00
    sta $4305
    lda #$08
    sta $4306               ; 2048 B
    lda #$01
    sta MDMAEN
    rts
.endproc

.proc refresh_hud
    .a8
    .i16
    rep #$20
    .a16
    ldx #0
    lda #$2000
@clr:
    sta a:W_BG3_MAP,x
    inx
    inx
    cpx #2048
    bne @clr
    lda #$2400              ; verdigris highlight
    sta z:DP_PAL_ATTR
    sep #$20
    .a8
    ldx #0
    ldy #2
    jsr draw_rom_row_32

    rep #$20
    .a16
    lda #$2000              ; chalk white ink
    sta z:DP_PAL_ATTR
    sep #$20
    .a8
    ldx #32
    ldy #24
    jsr draw_rom_row_32

    lda a:W_THOUGHT_ON
    beq @no_th
    jsr format_thought
    rep #$20
    .a16
    lda #$2400
    sta z:DP_PAL_ATTR
    sep #$20
    .a8
    ldx #W_THOUGHT_TX
    ldy #14
    jsr draw_row_32
@no_th:
    lda #1
    sta a:W_HUD_DIRTY
    rts
.endproc

str_table:
    .byte "  JACKDAW - CLOCK TOWER ROOST   "
    .byte "A:PRAISE B:NO L:THOUGHTS ST:SAVE"

.proc load_cold_cue
    .a8
    .i16
    ; Cold schedule at COLD_BANK:$0010, 200 x 2 B = [percepts, expected_action]
    rep #$20
    .a16
    lda a:W_CUE_IDX
    cmp #200
    bcc @ok
    lda #0
    sta a:W_CUE_IDX
@ok:
    asl a
    clc
    adc #$0010
    sta z:DP_PTR_LO
    sep #$20
    .a8
.ifdef JACKDAW_EXHIROM
    lda #$41
.else
    lda #$c3
.endif
    sta z:DP_PTR_BK
    ldy #0
    lda [DP_PTR_LO],y
    sta z:DP_PERC
    iny
    lda [DP_PTR_LO],y
    sta z:DP_ACT
    rts
.endproc

.proc sync_diag
    .a8
    .i16
    ldx #W_TA_MIRROR
    ldy #256
    jsr crc16_wram
    rep #$20
    .a16
    lda z:DP_CRC
    sta a:W_TA_CRC
    lda z:DP_LFSR
    sta a:W_FINAL_LFSR
    sep #$20
    .a8
    rts
.endproc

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
    cpx #$0400
    bne @clr
    sep #$20
    .a8

    ; Board kind & cold-archive signature check ($C3:0000 on 4M, $41:0000 on 6M)
.ifdef JACKDAW_EXHIROM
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

    ; Default clean-slate TA = 64, LFSR = $ACE1
    ldx #0
    lda #64
@init_ta:
    sta a:W_TA_MIRROR,x
    inx
    cpx #256
    bne @init_ta
    rep #$20
    .a16
    lda #LFSR_SEED
    sta z:DP_LFSR
    sep #$20
    .a8

    ; Cold-boot load two-copy battery SRAM if valid
    jsr sram_boot_load
    jsr sync_diag

    ; Setup Mode 1 BG3 palette: Field = slate ($2529), Ink = chalk ($77BD), Highlight = verdigris ($3E8A)
    stz CGADD
    lda #$29
    sta CGDATA
    lda #$25
    sta CGDATA
    lda #$bd
    sta CGDATA
    lda #$77
    sta CGDATA
    lda #$8a
    sta CGDATA
    lda #$3e
    sta CGDATA
    lda #$bd
    sta CGDATA
    lda #$77
    sta CGDATA
    ; Pal 1 (highlight)
    lda #$29
    sta CGDATA
    lda #$25
    sta CGDATA
    lda #$8a
    sta CGDATA
    lda #$3e
    sta CGDATA
    lda #$bd
    sta CGDATA
    lda #$77
    sta CGDATA
    lda #$8a
    sta CGDATA
    lda #$3e
    sta CGDATA

    ; DMA 2bpp font from $C1:0000 (800 B) -> VRAM $0000
    lda #$80
    sta VMAIN
    stz VMADD
    stz VMADD+1
    lda #$01
    sta $4300
    lda #$18
    sta $4301
    stz $4302
    stz $4303
    lda #FONT_BANK
    sta $4304
    lda #$20
    sta $4305
    lda #$03
    sta $4306
    lda #$01
    sta MDMAEN

    lda #$09                ; Mode 1, BG3 priority
    sta BGMODE
    lda #$10                ; BG3 tilemap at $1000
    sta BG3SC
    stz BG34NBA             ; BG3 tiles at $0000
    stz BG3HOFS
    stz BG3HOFS
    stz BG3VOFS
    stz BG3VOFS
    lda #$04                ; BG3 visible
    sta TM
    rep #$20
    .a16
    stz z:DP_LAST_PAD
    sep #$20
    .a8

    jsr refresh_hud
    jsr dma_hud
    stz a:W_HUD_DIRTY
    lda #$0f
    sta INIDISP
    lda #1
    sta a:W_READY
    lda #$81
    sta NMITIMEN

@main_loop:
    jsr poll_frame
    lda a:W_HUD_DIRTY
    beq @no_dma
    jsr dma_hud
    stz a:W_HUD_DIRTY
@no_dma:

    ; Check SELECT ($2000) -> "forget me" clean-slate reset!
    rep #$20
    .a16
    lda z:DP_EDGE
    bit #$2000
    beq @chk_start
    sep #$20
    .a8
    ldx #0
    lda #64
@fg:
    sta a:W_TA_MIRROR,x
    inx
    cpx #256
    bne @fg
    rep #$20
    .a16
    lda #LFSR_SEED
    sta z:DP_LFSR
    stz a:W_LESSONS
    stz a:W_CUE_IDX
    sep #$20
    .a8
    lda #1
    sta a:W_FORGOT
    jsr sync_diag
    jsr refresh_hud
    jmp @main_loop

@chk_start:
    .a16
    ; START ($1000) -> commit two-copy battery SRAM!
    lda z:DP_EDGE
    bit #$1000
    beq @chk_l
    sep #$20
    .a8
    jsr sram_commit
    jsr sync_diag
    jsr refresh_hud
    jmp @main_loop

@chk_l:
    .a16
    ; L ($0020) / R ($0010) -> open / cycle readable "nest of thoughts" viewer!
    lda z:DP_EDGE
    bit #$0030
    beq @chk_x
    pha
    sep #$20
    .a8
    lda a:W_THOUGHT_ON
    bne @cyc_th
    pla
    pla
    lda #1
    sta a:W_THOUGHT_ON
    stz a:W_THOUGHT_A
    bra @draw_th
@cyc_th:
    rep #$20
    .a16
    pla
    bit #$0020              ; L decrements, R increments
    beq @cyc_inc
    sep #$20
    .a8
    lda a:W_THOUGHT_A
    dec a
    and #$03
    sta a:W_THOUGHT_A
    bra @draw_th
@cyc_inc:
    sep #$20
    .a8
    lda a:W_THOUGHT_A
    inc a
    and #$03
    sta a:W_THOUGHT_A
@draw_th:
    jsr sync_diag
    jsr refresh_hud
    jmp @main_loop

@chk_x:
    .a16
    ; X ($0040) -> toggle thought viewer open/closed cleanly
    lda z:DP_EDGE
    bit #$0040
    beq @chk_lesson
    sep #$20
    .a8
    lda a:W_THOUGHT_ON
    eor #1
    sta a:W_THOUGHT_ON
    jsr sync_diag
    jsr refresh_hud
    jmp @main_loop

@chk_lesson:
    .a16
    ; A ($0080) = Praise (+1), B ($8000) = No (-1), Y ($4000) = Whistle/unpraised (0)
    lda z:DP_EDGE
    bit #$0080
    bne @do_praise
    bit #$8000
    bne @do_no
    bit #$4000
    bne @do_observe
    sep #$20
    .a8
    jmp @main_loop

@do_praise:
    sep #$20
    .a8
    lda #1
    sta z:DP_REW
    bra @run_lesson
@do_no:
    sep #$20
    .a8
    lda #$ff
    sta z:DP_REW
    bra @run_lesson
@do_observe:
    sep #$20
    .a8
    stz z:DP_REW

@run_lesson:
    jsr load_cold_cue
    jsr tsetlin_eval
    sta a:W_LAST_PRED
    rep #$20
    .a16
    lda a:W_LESSONS
    cmp #256
    bcs @no_tr
    tax
    sep #$20
    .a8
    lda a:W_LAST_PRED
    sta a:W_ACT_TRACE,x
    bra @upd_now
@no_tr:
    sep #$20
    .a8
@upd_now:
    jsr tsetlin_update
    rep #$20
    .a16
    inc a:W_LESSONS
    inc a:W_CUE_IDX
    lda z:DP_LFSR
    sta a:W_FINAL_LFSR
    sep #$20
    .a8
    ; Refresh thought viewer + BG3 HUD if open
    lda a:W_THOUGHT_ON
    beq @skip_r
    jsr format_thought
    jsr refresh_hud
@skip_r:
    jmp @main_loop
.endproc

.segment "HEADER"
.ifdef JACKDAW_EXHIROM
    .byte "JACKDAW 6M EXHIROM   "
    .byte $35, $02, $0d, $05, $01, $00, $00
.else
    .byte "JACKDAW 4M HIROM     "
    .byte $31, $02, $0c, $05, $01, $00, $00
.endif
    .word 0, 0

.segment "VECTORS"
    .word 0, 0, rti_stub, rti_stub, rti_stub, nmi_handler, 0, rti_stub
    .word 0, 0, rti_stub, 0, rti_stub, nmi_handler, reset, rti_stub

.ifdef JACKDAW_EXHIROM
.segment "FASTHEADER"
    .byte "JACKDAW 6M EXHIROM   "
    .byte $35, $02, $0d, $05, $01, $00, $00
    .word 0, 0

.segment "FASTVECTORS"
    .word 0, 0, rti_stub, rti_stub, rti_stub, nmi_handler, 0, rti_stub
    .word 0, 0, rti_stub, 0, rti_stub, nmi_handler, reset, rti_stub
.endif
