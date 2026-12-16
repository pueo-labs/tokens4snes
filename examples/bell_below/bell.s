; The Bell Below (#222): native text input, layered town, SPC700 return-visit bell motif,
; and bounded 65816 learned witness-juxtaposition inference with authored fallback.
; Original 65816 assembly. 32 KiB SlowROM LoROM ($20) + 8 KiB battery SRAM ($70:0000).
;
; Aesthetic: period 1991-1995 dusk town square (Mode 1: BG1 town square + BG2 bell tower
; silhouette + BG3 high-legibility parchment text/keyboard/notebook + OBJ witness portrait):
;   Opening dusk:       sky $28E6, stone $5AD4, lantern gold $1EFE
;   Return (RESTORE):   dawn $29AE, lit stone $6F7B, bright gold $1EFE
;   Return (SEAL):      fog $1C84, dim stone $4210, ash $318C
;
; Controls (pad only):
;   L / R      : Cycle focus (0=SCENE, 1=COMMAND LINE, 2=NOTEBOOK)
;   UP / DOWN  : Scene location (0=Bram/Tower, 1=Ines/Registry, 2=Plaque) OR
;                toggle Command input mode (0=Pad Keyboard A..Z, 1=Verb/Discovered Strip)
;   LEFT/RIGHT : Select letter (keyboard) or legal verb/discovered word (strip)
;   A          : Inspect scene / talk to witness OR append letter/word to command line
;   Y          : Backspace command line
;   B          : Mute bell ($00 to SPC700) & clear command line
;   SELECT     : Toggle MODEL OFF (0=learned 65816 juxtaposition model, 1=authored fallback)
;   START      : Submit typed command (ASK/SHOW/CHECK/FILE + discovered objects)
; Mode-7 safe: zero writes to $211B-$2120 or $4202/$4203.

.p816
.smart
.include "hw.inc"
.include "ppu_init.inc"

RDNMI        = $4210
HVBJOY       = $4212
JOY1L        = $4218
SRAM_BELL    = $700000

; Direct page ($20..$5F, D=$0000)
DP_LAST_PAD  = $20          ; u16
DP_EDGE      = $22          ; u16
DP_EPOCH     = $24          ; u8
DP_TMP0      = $26          ; u16
DP_TMP1      = $28          ; u16
DP_TMP2      = $2a          ; u16
DP_PAL_ATTR  = $2c          ; u16
DP_CRC       = $2e          ; u16
DP_MUL_A     = $30          ; i8
DP_MUL_B     = $31          ; i8
DP_ACC       = $32          ; i16
DP_BEST      = $34          ; i16
DP_SECOND    = $36          ; i16
DP_BEST_CLS  = $38          ; u8
DP_CLS       = $39          ; u8

; WRAM state ($0200..$02FF)
W_CANARY     = $01b0        ; u16 = $AC35
W_READY      = $0200        ; u8  = 1 when booted
W_FOCUS      = $0201        ; u8  = 0=SCENE, 1=CMD, 2=NOTEBOOK
W_LOCATION   = $0202        ; u8  = 0=Tower(Bram), 1=Registry(Ines), 2=Square(Plaque)
W_INPUT_MODE = $0203        ; u8  = 0=Pad Keyboard A..Z/SPACE, 1=Verb/Discovered Strip
W_CUR_KEY    = $0204        ; u8  = 0..26 (A..Z, 26=' ')
W_CUR_CHIP   = $0205        ; u8  = 0..8 strip index
W_CLUES      = $0206        ; u8  = bit0=KEY(Bram), bit1=LEDGER(Ines), bit2=BELL(Plaque), bit3=JUXT
W_ENDING     = $0207        ; u8  = 0=open, 1=RESTORE MARTA, 2=SEAL REGISTER
W_RETURN_VIS = $0208        ; u8  = 1 if cold boot restored completed SRAM ending
W_MODEL_OFF  = $0209        ; u8  = 0=learned 65816 model ON, 1=authored fallback
W_USED_MODEL = $020a        ; u8  = 1 if last juxtaposition used learned model
W_JUXT_CLASS = $020b        ; u8  = 0=none, 1=CONFESS_KEY, 2=POINT_REG, 3=DEFENSIVE
W_PARSE_ERR  = $020c        ; u8  = count of recoverable parser errors
W_CMD_LEN    = $020d        ; u8  = 0..24 typed chars
W_BELL_MOTIF = $020e        ; u8  = last bell motif sent (1=open, 2=dawn, 3=seal, 0=mute)
W_HUD_DIRTY  = $020f        ; u8  = 1 triggers BG3 DMA
W_NMI_CNT    = $0210        ; u16
W_JUXT_SCORE = $0212        ; i16 = top learned score
W_JUXT_MARG  = $0214        ; i16 = top1 - top2 margin
W_SRAM_OK    = $0216        ; u8  = 1 if valid SRAM loaded
W_VISITS     = $0217        ; u8  = visit counter persisted in SRAM
W_FEATURES   = $0220        ; 8 B i8 feature vector for 65816 juxtaposition classifier
W_SCORES     = $0228        ; 4 x i16 = 8 B class scores
W_SRAM_BUF   = $0230        ; 16 B SRAM record
W_CMD_BUF    = $0240        ; 32 B null-terminated typed command
W_REPLY_BUF  = $0260        ; 32 B active visible witness/parser reply on BG3
W_BG3_MAP    = $1000        ; 2 KiB BG3 tilemap mirror

CANARY_VAL   = $ac35
MARGIN_MIN   = 8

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
    lda a:RDNMI
    rep #$20
    .a16
    inc a:W_NMI_CNT
    plb
    pla
    plp
    rti
.endproc

; Upload 281-byte bell_motif SPC700 bank (driver + DIR $0300 + bell BRR $0310) -> ARAM $0200.
.proc upload_spc
    .a8
    .i16
@wait_ipl:
    lda a:$2140
    cmp #$aa
    bne @wait_ipl
    lda a:$2141
    cmp #$bb
    bne @wait_ipl

    lda #$00
    sta a:$2142
    lda #$02
    sta a:$2143
    lda #$01
    sta a:$2141
    lda #$cc
    sta a:$2140
@wait_k:
    cmp a:$2140
    bne @wait_k

    ldx #0
    stz z:DP_TMP0
@tx:
    cpx #281
    bcs @tx_done
    lda f:apu_data,x
    sta a:$2141
    lda z:DP_TMP0
    sta a:$2140
@wb:
    cmp a:$2140
    bne @wb
    inc z:DP_TMP0
    inx
    bra @tx

@tx_done:
    lda #$00
    sta a:$2142
    lda #$02
    sta a:$2143
    stz a:$2141
    lda z:DP_TMP0
    clc
    adc #$02
    bne @nz
    inc a
@nz:
    sta a:$2140
@wboot:
    lda a:$2143
    cmp #$a5
    bne @wboot
    lda a:$2140
    sta z:DP_EPOCH
    rts
.endproc

; Send bell motif event A (0=mute, 1=open, 2=dawn, 3=seal) to SPC700.
.proc send_bell
    .a8
    .i16
    sta a:W_BELL_MOTIF
    sta a:$2141
    lda z:DP_EPOCH
    inc a
    bne @nz
    inc a
@nz:
    sta z:DP_EPOCH
    sta a:$2140
    ldy #0
@wack:
    dey
    beq @out
    cmp a:$2140
    bne @wack
@out:
    rts
.endproc

.proc poll_frame
    .a8
    .i16
    rep #$20
    .a16
    lda a:W_NMI_CNT
@w:
    cmp a:W_NMI_CNT
    beq @w
    sep #$20
    .a8
@jb:
    lda a:HVBJOY
    and #$01
    bne @jb
    rep #$20
    .a16
    lda z:DP_LAST_PAD
    eor #$ffff
    and a:JOY1L
    sta z:DP_EDGE
    lda a:JOY1L
    sta z:DP_LAST_PAD
    sep #$20
    .a8
    rts
.endproc

; Mode-7-safe signed 8x8 -> signed 16-bit multiply: DP_MUL_A * DP_MUL_B -> DP_TMP0 (i16).
.proc mul_s8_s8
    .a8
    .i16
    stz z:DP_TMP1           ; sign flag
    lda z:DP_MUL_A
    bpl @pa
    eor #$ff
    inc a
    sta z:DP_MUL_A
    inc z:DP_TMP1
@pa:
    lda z:DP_MUL_B
    bpl @pb
    eor #$ff
    inc a
    sta z:DP_MUL_B
    inc z:DP_TMP1
@pb:
    rep #$20
    .a16
    stz z:DP_TMP0
    lda z:DP_MUL_B
    and #$00ff
    sta z:DP_TMP2
    sep #$20
    .a8
    ldx #8
@lp:
    lsr z:DP_MUL_A
    bcc @skip
    rep #$20
    .a16
    lda z:DP_TMP0
    clc
    adc z:DP_TMP2
    sta z:DP_TMP0
    sep #$20
    .a8
@skip:
    rep #$20
    .a16
    asl z:DP_TMP2
    sep #$20
    .a8
    dex
    bne @lp
    lda z:DP_TMP1
    and #$01
    beq @done
    rep #$20
    .a16
    lda #0
    sec
    sbc z:DP_TMP0
    sta z:DP_TMP0
    sep #$20
    .a8
@done:
    rts
.endproc

; CRC-16 CCITT over WRAM [X .. X+Y). Result in DP_CRC.
.proc crc16_wram
    .a8
    .i16
    rep #$20
    .a16
    lda #$ffff
    sta z:DP_CRC
    sep #$20
    .a8
@b:
    cpy #0
    beq @dn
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
    bra @b
@dn:
    rts
.endproc

.proc save_sram_bell
    .a8
    .i16
    lda #'B'
    sta a:W_SRAM_BUF+0
    lda #'B'
    sta a:W_SRAM_BUF+1
    lda #'0'
    sta a:W_SRAM_BUF+2
    lda #'1'
    sta a:W_SRAM_BUF+3
    lda a:W_ENDING
    sta a:W_SRAM_BUF+4
    lda a:W_CLUES
    sta a:W_SRAM_BUF+5
    lda a:W_JUXT_CLASS
    sta a:W_SRAM_BUF+6
    lda a:W_VISITS
    sta a:W_SRAM_BUF+7
    ldx #8
@z:
    stz a:W_SRAM_BUF,x
    inx
    cpx #14
    bne @z
    ldx #W_SRAM_BUF
    ldy #14
    jsr crc16_wram
    rep #$20
    .a16
    lda z:DP_CRC
    sta a:W_SRAM_BUF+14
    sep #$20
    .a8
    ldx #0
@wr:
    lda a:W_SRAM_BUF,x
    sta f:SRAM_BELL,x
    inx
    cpx #16
    bne @wr
    rts
.endproc

.proc load_sram_bell
    .a8
    .i16
    ldx #0
@rd:
    lda f:SRAM_BELL,x
    sta a:W_SRAM_BUF,x
    inx
    cpx #16
    bne @rd
    lda a:W_SRAM_BUF+0
    cmp #'B'
    bne @no
    lda a:W_SRAM_BUF+1
    cmp #'B'
    bne @no
    lda a:W_SRAM_BUF+2
    cmp #'0'
    bne @no
    lda a:W_SRAM_BUF+3
    cmp #'1'
    bne @no
    ldx #W_SRAM_BUF
    ldy #14
    jsr crc16_wram
    rep #$20
    .a16
    lda z:DP_CRC
    cmp a:W_SRAM_BUF+14
    sep #$20
    .a8
    bne @no
    lda a:W_SRAM_BUF+4
    sta a:W_ENDING
    lda a:W_SRAM_BUF+5
    sta a:W_CLUES
    lda a:W_SRAM_BUF+6
    sta a:W_JUXT_CLASS
    lda a:W_SRAM_BUF+7
    inc a
    sta a:W_VISITS
    lda #1
    sta a:W_SRAM_OK
    lda a:W_ENDING
    beq @done
    lda #1
    sta a:W_RETURN_VIS
@done:
    rts
@no:
    lda #1
    sta a:W_VISITS
    stz a:W_SRAM_OK
    stz a:W_RETURN_VIS
    rts
.endproc

; Copy NUL-terminated ROM string at address X (bank 0) -> W_REPLY_BUF (32 B).
.proc set_reply
    .a8
    .i16
    phx
    ldx #0
@clr:
    stz a:W_REPLY_BUF,x
    inx
    cpx #32
    bne @clr
    plx
    ldy #0
@cp:
    lda a:0,x
    beq @dn
    sta a:W_REPLY_BUF,y
    inx
    iny
    cpy #31
    bcc @cp
@dn:
    lda #1
    sta a:W_HUD_DIRTY
    rts
.endproc

; Append ROM string at X into W_CMD_BUF if room (<= 24 chars).
.proc append_cmd_str
    .a8
    .i16
@lp:
    lda a:0,x
    beq @dn
    pha
    lda a:W_CMD_LEN
    cmp #24
    bcs @full
    rep #$20
    .a16
    and #$00ff
    tay
    sep #$20
    .a8
    pla
    sta a:W_CMD_BUF,y
    lda #0
    sta a:W_CMD_BUF+1,y
    inc a:W_CMD_LEN
    inx
    bra @lp
@full:
    pla
@dn:
    lda #1
    sta a:W_HUD_DIRTY
    rts
.endproc

; Check if 3-byte prefix in W_CMD_BUF matches [A, X_lo, Y_lo]. Carry set if match.
; Simple helper: check if substring at ROM address X (len Y) occurs in W_CMD_BUF.
; Entry: X = ROM string addr, Y = pattern len (1..8). Exit: Carry set = found.
.proc cmd_contains
    .a8
    .i16
    stx z:DP_TMP0           ; pattern base
    sty z:DP_TMP1           ; pattern len
    ldx #0                  ; start pos in W_CMD_BUF
@outer:
    cpx #24
    bcs @not_found
    lda a:W_CMD_BUF,x
    beq @not_found
    phx
    ldy #0
@inner:
    cpy z:DP_TMP1
    bcs @found
    lda a:W_CMD_BUF,x
    beq @next_start
    phx
    phy
    rep #$20
    .a16
    tya
    clc
    adc z:DP_TMP0
    tax
    sep #$20
    .a8
    lda a:0,x
    ply
    plx
    cmp a:W_CMD_BUF,x
    bne @next_start
    inx
    iny
    bra @inner
@next_start:
    plx
    inx
    bra @outer
@found:
    plx
    sec
    rts
@not_found:
    clc
    rts
.endproc

; Native 65816 learned integer witness-juxtaposition classifier (4 classes x 8 i8 weights + 4 i16 biases).
; Features in W_FEATURES[0..7]:
;   f0 = is_bram (location==0), f1 = is_ines (location==1), f2 = has_key_word,
;   f3 = has_ledger_word, f4 = has_bell_word, f5 = verb_show, f6 = verb_ask,
;   f7 = both_clues_discovered
; ROM model_tbl layout (40 B): 4 classes x (8 B i8 weights + 2 B i16 bias).
.proc run_juxtaposition_model
    .a8
    .i16
    rep #$20
    .a16
    lda #$8000
    sta z:DP_BEST
    sta z:DP_SECOND
    sep #$20
    .a8
    stz z:DP_BEST_CLS
    stz z:DP_CLS

@cls_lp:
    lda z:DP_CLS
    cmp #4
    bcc @eval_cls
    jmp @cls_done

@eval_cls:
    ; Base offset = cls * 10 = cls*8 + cls*2
    rep #$20
    .a16
    and #$0003
    asl a
    sta z:DP_ACC            ; cls*2
    asl a
    asl a                   ; cls*8
    clc
    adc z:DP_ACC            ; cls*10
    tax
    ; Load i16 bias from model_tbl + cls*10 + 8
    lda f:model_tbl+8,x
    sta z:DP_ACC
    sep #$20
    .a8

    ldy #0
@dot_lp:
    cpy #8
    bcs @dot_done
    lda f:model_tbl,x
    sta z:DP_MUL_A
    lda a:W_FEATURES,y
    sta z:DP_MUL_B
    phx
    phy
    jsr mul_s8_s8
    ply
    plx
    rep #$20
    .a16
    lda z:DP_ACC
    clc
    adc z:DP_TMP0
    sta z:DP_ACC
    sep #$20
    .a8
    inx
    iny
    bra @dot_lp

@dot_done:
    ; Store score in W_SCORES[cls*2] and update signed top1 / top2
    lda z:DP_CLS
    rep #$20
    .a16
    and #$0003
    asl a
    tax
    lda z:DP_ACC
    sta a:W_SCORES,x

    ; Signed compare DP_ACC vs DP_BEST (flip sign bit for unsigned comparison!)
    eor #$8000
    sta z:DP_TMP0
    lda z:DP_BEST
    eor #$8000
    cmp z:DP_TMP0
    bcs @chk_sec            ; DP_BEST >= DP_ACC
    lda z:DP_BEST
    sta z:DP_SECOND
    lda z:DP_ACC
    sta z:DP_BEST
    sep #$20
    .a8
    lda z:DP_CLS
    sta z:DP_BEST_CLS
    bra @nx_cls

@chk_sec:
    .a16
    lda z:DP_SECOND
    eor #$8000
    cmp z:DP_TMP0
    bcs @nx_cls8
    lda z:DP_ACC
    sta z:DP_SECOND
@nx_cls8:
    sep #$20
    .a8
@nx_cls:
    inc z:DP_CLS
    jmp @cls_lp

@cls_done:
    rep #$20
    .a16
    lda z:DP_BEST
    sta a:W_JUXT_SCORE
    sec
    sbc z:DP_SECOND
    sta a:W_JUXT_MARG
    sep #$20
    .a8
    rts
.endproc

; Execute typed command in W_CMD_BUF (100% deterministic authority + bounded learned inference!).
.proc submit_command
    .a8
    .i16
    lda a:W_CMD_LEN
    bne @nonempty
    ldx #str_empty & $ffff
    jsr set_reply
    rts
@nonempty:
    ; Check FILE verb first (final account -> SRAM!)
    ldx #kw_file & $ffff
    ldy #4
    jsr cmd_contains
    bcc @chk_ask_show
    ; Deterministic authority: all 3 base clues ($07) required before filing!
    lda a:W_CLUES
    and #$07
    cmp #$07
    beq @can_file
    ldx #str_need3 & $ffff
    jsr set_reply
    rts
@can_file:
    ldx #kw_restore & $ffff
    ldy #7
    jsr cmd_contains
    bcc @chk_seal
    lda #1
    sta a:W_ENDING
    jsr save_sram_bell
    lda #2                  ; Dawn chime motif!
    jsr send_bell
    ldx #str_filed_res & $ffff
    jsr set_reply
    rts
@chk_seal:
    ldx #kw_seal & $ffff
    ldy #4
    jsr cmd_contains
    bcc @bad_file
    lda #2
    sta a:W_ENDING
    jsr save_sram_bell
    lda #3                  ; Shuttered low toll motif!
    jsr send_bell
    ldx #str_filed_seal & $ffff
    jsr set_reply
    rts
@bad_file:
    inc a:W_PARSE_ERR
    ldx #str_file_hint & $ffff
    jsr set_reply
    rts

@chk_ask_show:
    ; Clear 8-byte feature vector
    ldx #0
@cf:
    stz a:W_FEATURES,x
    inx
    cpx #8
    bne @cf

    ; Check SHOW or ASK or CHECK
    ldx #kw_show & $ffff
    ldy #4
    jsr cmd_contains
    bcc @chk_ask
    lda #1
    sta a:W_FEATURES+5      ; verb_show = 1
@chk_ask:
    ldx #kw_ask & $ffff
    ldy #3
    jsr cmd_contains
    bcc @chk_check
    lda #1
    sta a:W_FEATURES+6      ; verb_ask = 1
@chk_check:
    ldx #kw_check & $ffff
    ldy #5
    jsr cmd_contains
    bcc @chk_verb_any
    lda #1
    sta a:W_FEATURES+6
@chk_verb_any:
    lda a:W_FEATURES+5
    ora a:W_FEATURES+6
    bne @has_verb
    ; Recoverable parser error!
    inc a:W_PARSE_ERR
    ldx #str_parse_err & $ffff
    jsr set_reply
    rts

@has_verb:
    ; Populate location & object features (gated by discovered clues!)
    lda a:W_LOCATION
    bne @not_bram
    lda #1
    sta a:W_FEATURES+0
    bra @chk_objs
@not_bram:
    cmp #1
    bne @chk_objs
    lda #1
    sta a:W_FEATURES+1
@chk_objs:
    ldx #kw_key & $ffff
    ldy #3
    jsr cmd_contains
    bcc @o_led
    lda #1
    sta a:W_FEATURES+2
@o_led:
    ldx #kw_ledger & $ffff
    ldy #6
    jsr cmd_contains
    bcc @o_bel
    lda #1
    sta a:W_FEATURES+3
@o_bel:
    ldx #kw_bell & $ffff
    ldy #4
    jsr cmd_contains
    bcc @chk_gate
    lda #1
    sta a:W_FEATURES+4

@chk_gate:
    ; Require BOTH conflicting testimonies ($03) already discovered for juxtaposition!
    lda a:W_CLUES
    and #$03
    cmp #$03
    beq @both_disc
    ldx #str_need_both & $ffff
    jsr set_reply
    rts
@both_disc:
    lda #1
    sta a:W_FEATURES+7

    ; Check MODEL OFF -> authored fallback vs native 65816 learned classifier!
    lda a:W_MODEL_OFF
    bne @authored_fb
    jsr run_juxtaposition_model
    rep #$20
    .a16
    lda a:W_JUXT_MARG
    cmp #MARGIN_MIN
    sep #$20
    .a8
    bcc @authored_fb
    lda #1
    sta a:W_USED_MODEL
    lda z:DP_BEST_CLS
    sta a:W_JUXT_CLASS
    bra @emit_juxt

@authored_fb:
    stz a:W_USED_MODEL
    lda #3                  ; deterministic authored fallback
    sta a:W_JUXT_CLASS

@emit_juxt:
    lda a:W_CLUES
    ora #$08                ; mark juxtaposition done
    sta a:W_CLUES
    lda a:W_JUXT_CLASS
    cmp #1
    beq @r_confess
    cmp #2
    beq @r_reg
    ldx #str_juxt_fb & $ffff
    jsr set_reply
    rts
@r_confess:
    ldx #str_juxt_conf & $ffff
    jsr set_reply
    rts
@r_reg:
    ldx #str_juxt_reg & $ffff
    jsr set_reply
    rts
.endproc

; Map ASCII byte in A -> tile ID (0=space, 1..26=A..Z, 27..36=0..9, 37=:, 38=-, 39=/)
.proc map_ascii
    .a8
    .i16
    cmp #' '
    beq @sp
    cmp #'A'
    bcc @dig
    cmp #'Z'+1
    bcs @sp
    sec
    sbc #'A'-1
    rts
@dig:
    cmp #'0'
    bcc @sym
    cmp #'9'+1
    bcs @sym
    sec
    sbc #'0'-27
    rts
@sym:
    cmp #':'
    beq @col
    cmp #'-'
    beq @dsh
@sp:
    lda #0
    rts
@col:
    lda #37
    rts
@dsh:
    lda #38
    rts
.endproc

.proc draw_str
    .a8
    .i16
@lp:
    lda a:0,x
    beq @dn
    jsr map_ascii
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
    bra @lp
@dn:
    rts
.endproc

; Render high-legibility BG3 HUD (rows 15..26 below the layered BG1+BG2 town square!).
.proc render_hud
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

    ; Row 2: Title / Return-Visit Headline in highlight palette
    lda #$2400
    sta z:DP_PAL_ATTR
    sep #$20
    .a8
    lda a:W_RETURN_VIS
    beq @hdr_open
    lda a:W_ENDING
    cmp #1
    beq @hdr_dawn
    ldx #str_hdr_seal & $ffff
    bra @hdr_go
@hdr_dawn:
    ldx #str_hdr_dawn & $ffff
    bra @hdr_go
@hdr_open:
    ldx #str_hdr_open & $ffff
@hdr_go:
    ldy #(2*32+2)*2
    jsr draw_str

    ; Row 16: Active Focus + Location
    rep #$20
    .a16
    lda #$2000
    sta z:DP_PAL_ATTR
    sep #$20
    .a8
    lda a:W_FOCUS
    beq @f_sc
    cmp #1
    beq @f_cm
    ldx #str_foc_nb & $ffff
    bra @f_go
@f_sc:
    ldx #str_foc_sc & $ffff
    bra @f_go
@f_cm:
    ldx #str_foc_cm & $ffff
@f_go:
    ldy #(16*32+2)*2
    jsr draw_str

    ; Row 18: Active Reply / Witness Line
    ldx #W_REPLY_BUF
    ldy #(18*32+2)*2
    jsr draw_str

    ; Row 20: Typed Command Line
    ldx #str_cmd_pfx & $ffff
    ldy #(20*32+2)*2
    jsr draw_str
    ldx #W_CMD_BUF
    ldy #(20*32+7)*2
    jsr draw_str

    ; Row 22: Notebook discovered-clue summary covering all 8 bitmask states
    rep #$20
    .a16
    lda a:W_CLUES
    and #$0007
    asl a
    tax
    lda f:nb_clue_tbl,x
    tax
    sep #$20
    .a8
    ldy #(22*32+2)*2
    jsr draw_str
    rts
.endproc

.proc dma_bg3_map
    .a8
    .i16
@act:
    lda a:HVBJOY
    bmi @act
@blk:
    lda a:HVBJOY
    bpl @blk
    lda #$80
    sta a:VMAIN
    ldx #$4000
    stx a:VMADD
    lda #$01
    sta a:$4300
    lda #$18
    sta a:$4301
    ldx #W_BG3_MAP
    stx a:$4302
    stz a:$4304
    ldx #2048
    stx a:$4305
    lda #$01
    sta a:$420b
    stz a:W_HUD_DIRTY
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
    sep #$20
    .a8
    lda #$00
    pha
    plb
    lda #$80
    sta a:INIDISP
    ppu_quiet
    stz a:NMITIMEN
    stz a:HDMAEN

    rep #$20
    .a16
    lda #CANARY_VAL
    sta a:W_CANARY
    ldx #0
@clr:
    stz a:$0200,x
    inx
    inx
    cpx #$0200
    bne @clr
    lda #$ffff
    sta z:DP_LAST_PAD
    sep #$20
    .a8

    jsr load_sram_bell

    ; Mode 1 Layered Town: BG1 (square/archway) + BG2 (bell tower) + BG3 (text/HUD)
    lda #$09                ; Mode 1, BG3 priority
    sta a:BGMODE
    lda #$07                ; BG1 + BG2 + BG3 enabled!
    sta a:TM
    lda #$10                ; BG1 tilemap $1000
    sta a:BG1SC
    lda #$18                ; BG2 tilemap $1800
    sta a:BG2SC
    lda #$40                ; BG3 tilemap $4000
    sta a:BG3SC
    lda #$00                ; BG1/BG2 tiles at $0000
    sta a:BG12NBA
    lda #$02                ; BG3 2bpp font at $2000
    sta a:BG34NBA
    ; Set BG1/BG2/BG3 horizontal scroll = 0 and vertical scroll = -1 ($FFFF)
    stz a:BG1HOFS
    stz a:BG1HOFS
    stz a:BG2HOFS
    stz a:BG2HOFS
    stz a:BG3HOFS
    stz a:BG3HOFS
    lda #$ff
    sta a:BG1VOFS
    sta a:BG1VOFS
    sta a:BG2VOFS
    sta a:BG2VOFS
    sta a:BG3VOFS
    sta a:BG3VOFS

    ; Upload 4bpp town tiles -> VRAM $0000 (1024 B)
    lda #$80
    sta a:VMAIN
    ldx #$0000
    stx a:VMADD
    lda #$01
    sta a:$4300
    lda #$18
    sta a:$4301
    ldx #town_tiles & $ffff
    stx a:$4302
    stz a:$4304
    ldx #1024
    stx a:$4305
    lda #$01
    sta a:$420b

    ; Upload BG1 (town square) -> VRAM $1000 (1024 B) and clear lower 1024 B ($1200..$13FF)
    ldx #$1000
    stx a:VMADD
    ldx #bg1_map_data & $ffff
    stx a:$4302
    ldx #1024
    stx a:$4305
    lda #$01
    sta a:$420b
    rep #$20
    .a16
    ldx #512
@clr_bg1:
    stz a:VMDATAL
    dex
    bne @clr_bg1
    sep #$20
    .a8

    ; Upload BG2 (bell tower) -> VRAM $1800 (1024 B) and clear lower 1024 B ($1A00..$1BFF)
    ldx #$1800
    stx a:VMADD
    ldx #bg2_map_data & $ffff
    stx a:$4302
    ldx #1024
    stx a:$4305
    lda #$01
    sta a:$420b
    rep #$20
    .a16
    ldx #512
@clr_bg2:
    stz a:VMDATAL
    dex
    bne @clr_bg2
    sep #$20
    .a8

    ; Upload 2bpp BG3 font -> VRAM $2000 (800 B)
    ldx #$2000
    stx a:VMADD
    ldx #font_data & $ffff
    stx a:$4302
    ldx #800
    stx a:$4305
    lda #$01
    sta a:$420b

    ; Load period palette matching Opening Dusk vs Return RESTORE (Dawn) vs Return SEAL (Fog)!
    stz a:CGADD
    lda a:W_RETURN_VIS
    beq @pal_open
    lda a:W_ENDING
    cmp #1
    beq @pal_dawn
    ldx #pal_seal & $ffff
    bra @pal_cp
@pal_dawn:
    ldx #pal_dawn & $ffff
    bra @pal_cp
@pal_open:
    ldx #pal_open & $ffff
@pal_cp:
    ldy #0
@plp:
    lda a:0,x
    sta a:CGDATA
    inx
    iny
    cpy #32
    bne @plp

    jsr upload_spc

    ; Play the opening OR return-visit SPC700 bell motif!
    lda a:W_RETURN_VIS
    beq @m_open
    lda a:W_ENDING
    cmp #1
    beq @m_dawn
    lda #3
    bra @m_go
@m_dawn:
    lda #2
    bra @m_go
@m_open:
    lda #1
@m_go:
    jsr send_bell

    ldx #str_welcome & $ffff
    jsr set_reply
    lda #1
    sta a:W_READY
    jsr render_hud
    jsr dma_bg3_map
    lda #$0f
    sta a:INIDISP
    lda #$81
    sta a:NMITIMEN

    jsr poll_frame
    rep #$20
    .a16
    stz z:DP_LAST_PAD
    sep #$20
    .a8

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
    ; R ($0010): next focus (0->1->2->0)
    bit #$0010
    beq @chk_l
    sep #$20
    .a8
    lda a:W_FOCUS
    inc a
    cmp #3
    bcc @st_fr
    lda #0
@st_fr:
    sta a:W_FOCUS
    lda #1
    sta a:W_HUD_DIRTY
    jmp @flush

@chk_l:
    .a16
    ; L ($0020): prev focus (2->1->0->2)
    bit #$0020
    beq @chk_b
    sep #$20
    .a8
    lda a:W_FOCUS
    bne @dec_fl
    lda #3
@dec_fl:
    dec a
    sta a:W_FOCUS
    lda #1
    sta a:W_HUD_DIRTY
    jmp @flush

@chk_b:
    .a16
    ; B ($8000): immediate mute bell ($00) + clear command line!
    bit #$8000
    beq @chk_sel
    sep #$20
    .a8
    lda #0
    jsr send_bell
    stz a:W_CMD_LEN
    stz a:W_CMD_BUF
    lda #1
    sta a:W_HUD_DIRTY
    jmp @flush

@chk_sel:
    .a16
    ; SELECT ($2000): toggle MODEL OFF
    bit #$2000
    beq @chk_start
    sep #$20
    .a8
    lda a:W_MODEL_OFF
    eor #$01
    sta a:W_MODEL_OFF
    lda #1
    sta a:W_HUD_DIRTY
    jmp @flush

@chk_start:
    .a16
    ; START ($1000): submit typed command!
    bit #$1000
    beq @chk_up
    sep #$20
    .a8
    jsr submit_command
    jmp @flush

@chk_up:
    .a16
    ; UP ($0800): Scene location prev OR Command input mode toggle
    bit #$0800
    beq @chk_dn
    sep #$20
    .a8
    lda a:W_FOCUS
    cmp #1
    beq @tog_im
    lda a:W_LOCATION
    bne @dec_loc
    lda #3
@dec_loc:
    dec a
    sta a:W_LOCATION
    lda #1
    sta a:W_HUD_DIRTY
    jmp @flush
@tog_im:
    lda a:W_INPUT_MODE
    eor #$01
    sta a:W_INPUT_MODE
    lda #1
    sta a:W_HUD_DIRTY
    jmp @flush

@chk_dn:
    .a16
    ; DOWN ($0400): Scene location next OR Command input mode toggle
    bit #$0400
    beq @chk_right
    sep #$20
    .a8
    lda a:W_FOCUS
    cmp #1
    beq @tog_im
    lda a:W_LOCATION
    inc a
    cmp #3
    bcc @st_ln
    lda #0
@st_ln:
    sta a:W_LOCATION
    lda #1
    sta a:W_HUD_DIRTY
    jmp @flush

@chk_right:
    .a16
    bit #$0100
    beq @chk_left
    sep #$20
    .a8
    lda a:W_INPUT_MODE
    bne @r_chip
    lda a:W_CUR_KEY
    inc a
    cmp #27
    bcc @st_kr
    lda #0
@st_kr:
    sta a:W_CUR_KEY
    lda #1
    sta a:W_HUD_DIRTY
    jmp @flush
@r_chip:
    lda a:W_CUR_CHIP
    inc a
    cmp #9
    bcc @st_cr
    lda #0
@st_cr:
    sta a:W_CUR_CHIP
    lda #1
    sta a:W_HUD_DIRTY
    jmp @flush

@chk_left:
    .a16
    bit #$0200
    beq @chk_y
    sep #$20
    .a8
    lda a:W_INPUT_MODE
    bne @l_chip
    lda a:W_CUR_KEY
    bne @dec_kl
    lda #27
@dec_kl:
    dec a
    sta a:W_CUR_KEY
    lda #1
    sta a:W_HUD_DIRTY
    jmp @flush
@l_chip:
    lda a:W_CUR_CHIP
    bne @dec_cl
    lda #9
@dec_cl:
    dec a
    sta a:W_CUR_CHIP
    lda #1
    sta a:W_HUD_DIRTY
    jmp @flush

@chk_y:
    .a16
    ; Y ($4000): backspace in W_CMD_BUF
    bit #$4000
    beq @chk_a
    sep #$20
    .a8
    lda a:W_CMD_LEN
    beq @y_dn
    dec a
    sta a:W_CMD_LEN
    rep #$20
    .a16
    and #$00ff
    tax
    sep #$20
    .a8
    stz a:W_CMD_BUF,x
    lda #1
    sta a:W_HUD_DIRTY
@y_dn:
    jmp @flush

@chk_a:
    .a16
    ; A ($0080): Scene talk/inspect OR Command append letter/chip!
    bit #$0080
    bne :+
    jmp @flush8
:
    sep #$20
    .a8
    lda a:W_FOCUS
    beq @scene_act
    cmp #1
    beq @cmd_act
    jmp @flush

@scene_act:
    lda a:W_LOCATION
    beq @talk_bram
    cmp #1
    beq @talk_ines
    ; Location 2: Plaque -> bit 2
    lda a:W_CLUES
    ora #$04
    sta a:W_CLUES
    ldx #str_plaque & $ffff
    jsr set_reply
    jmp @flush
@talk_bram:
    lda a:W_CLUES
    ora #$01
    sta a:W_CLUES
    ldx #str_bram & $ffff
    jsr set_reply
    jmp @flush
@talk_ines:
    lda a:W_CLUES
    ora #$02
    sta a:W_CLUES
    ldx #str_ines & $ffff
    jsr set_reply
    jmp @flush

@cmd_act:
    lda a:W_INPUT_MODE
    bne @add_chip
    ; Keyboard mode: append 'A'+W_CUR_KEY (or ' ' if 26)
    lda a:W_CMD_LEN
    cmp #24
    bcs @flush
    rep #$20
    .a16
    and #$00ff
    tax
    sep #$20
    .a8
    lda a:W_CUR_KEY
    cmp #26
    beq @is_sp
    clc
    adc #'A'
    bra @st_ch
@is_sp:
    lda #' '
@st_ch:
    sta a:W_CMD_BUF,x
    stz a:W_CMD_BUF+1,x
    inc a:W_CMD_LEN
    lda #1
    sta a:W_HUD_DIRTY
    jmp @flush

@add_chip:
    ; Strip mode: chips 0..3 = verbs (always legal), 4..6 = discovered facts (gated!), 7..8 = RESTORE/SEAL (gated on $07!)
    lda a:W_CUR_CHIP
    cmp #4
    bcc @chip_ok
    cmp #4
    bne @c5
    lda a:W_CLUES
    and #$01
    bne @chip_ok
    jmp @flush
@c5:
    cmp #5
    bne @c6
    lda a:W_CLUES
    and #$02
    bne @chip_ok
    jmp @flush
@c6:
    cmp #6
    bne @c78
    lda a:W_CLUES
    and #$04
    bne @chip_ok
    jmp @flush
@c78:
    lda a:W_CLUES
    and #$07
    cmp #$07
    beq @chip_ok
    jmp @flush
@chip_ok:
    lda a:W_CUR_CHIP
    rep #$20
    .a16
    and #$000f
    asl a
    tax
    lda a:chip_ptrs,x
    tax
    sep #$20
    .a8
    jsr append_cmd_str
    bra @flush

@flush8:
    sep #$20
    .a8
@flush:
    lda a:W_HUD_DIRTY
    beq @nx
    jsr render_hud
    jsr dma_bg3_map
@nx:
    jmp @main_loop
.endproc

; Strip word pointers (verbs + discovered words only, never the answer!)
chip_ptrs:
    .word ch_ask, ch_show, ch_check, ch_file
    .word ch_key, ch_ledger, ch_bell, ch_restore, ch_seal
ch_ask:     .asciiz "ASK "
ch_show:    .asciiz "SHOW "
ch_check:   .asciiz "CHECK "
ch_file:    .asciiz "FILE "
ch_key:     .asciiz "KEY "
ch_ledger:  .asciiz "LEDGER "
ch_bell:    .asciiz "BELL "
ch_restore: .asciiz "RESTORE"
ch_seal:    .asciiz "SEAL"

kw_file:    .byte "FILE"
kw_restore: .byte "RESTORE"
kw_seal:    .byte "SEAL"
kw_show:    .byte "SHOW"
kw_ask:     .byte "ASK"
kw_check:   .byte "CHECK"
kw_key:     .byte "KEY"
kw_ledger:  .byte "LEDGER"
kw_bell:    .byte "BELL"

str_hdr_open:   .asciiz "THE BELL BELOW - DUSK"
str_hdr_dawn:   .asciiz "DAWN SQUARE - MARTA RESTORED"
str_hdr_seal:   .asciiz "FOG SQUARE - REGISTER SEALED"
str_foc_sc:     .asciiz "FOCUS: SCENE"
str_foc_cm:     .asciiz "FOCUS: COMMAND LINE"
str_foc_nb:     .asciiz "FOCUS: NOTEBOOK"
str_cmd_pfx:    .asciiz "CMD:"
str_welcome:    .asciiz "A BELL RANG AT MIDNIGHT"
str_bram:       .asciiz "BRAM: TOWER LOCKED AT DUSK"
str_ines:       .asciiz "INES: KEY SIGNED OUT AT TEN"
str_plaque:     .asciiz "MARTA ERASED FROM REGISTER"
str_empty:      .asciiz "TYPE OR PICK A COMMAND"
str_parse_err:  .asciiz "TRY ASK SHOW CHECK OR FILE"
str_need_both:  .asciiz "NEED BOTH WITNESS CLUES"
str_need3:      .asciiz "CHECK ALL THREE SITES FIRST"
str_file_hint:  .asciiz "FILE RESTORE OR FILE SEAL"
str_filed_res:  .asciiz "FILED: RESTORE MARTA"
str_filed_seal: .asciiz "FILED: SEAL REGISTER"
str_juxt_conf:  .asciiz "BRAM: I LENT MARTA THE KEY"
str_juxt_reg:   .asciiz "INES: THE INK IS STILL WET"
str_juxt_fb:    .asciiz "AUTHORED: CHECK THE REGISTER"
str_nb_0:       .asciiz "CLUES: NONE YET"
str_nb_1:       .asciiz "CLUES: KEY"
str_nb_2_only:  .asciiz "CLUES: LEDGER"
str_nb_2:       .asciiz "CLUES: KEY LEDGER"
str_nb_4_only:  .asciiz "CLUES: BELL"
str_nb_5:       .asciiz "CLUES: KEY BELL"
str_nb_6:       .asciiz "CLUES: LEDGER BELL"
str_nb_3:       .asciiz "CLUES: KEY LEDGER BELL"

nb_clue_tbl:
    .word str_nb_0 & $ffff
    .word str_nb_1 & $ffff
    .word str_nb_2_only & $ffff
    .word str_nb_2 & $ffff
    .word str_nb_4_only & $ffff
    .word str_nb_5 & $ffff
    .word str_nb_6 & $ffff
    .word str_nb_3 & $ffff

; Three distinct period 1991-1995 palettes (32 B each = BG3 ink + BG1/BG2 layered town)
; Opening dusk: sky $28E6, cream $6F7B, stone $5AD4, gold $1EFE
pal_open:
    .word $28e6, $6f7b, $5ad4, $1efe, $28e6, $1efe, $39ce, $6f7b
    .word $28e6, $3528, $5ad4, $1635, $1884, $4631, $1efe, $6f7b
; Dawn return (RESTORE MARTA): warm dawn sky $29AE, bright cream $77DF, warm stone $6B9B, gold $1EFE
pal_dawn:
    .word $29ae, $77df, $6b9b, $1efe, $29ae, $1efe, $4e52, $77df
    .word $29ae, $4a35, $6b9b, $1efe, $292a, $5ad4, $1efe, $77df
; Shuttered return (SEAL REGISTER): cold fog sky $1C84, dim ink $56B5, cold stone $4210, ash $2D6B
pal_seal:
    .word $1c84, $56b5, $4210, $2d6b, $1c84, $4631, $294a, $56b5
    .word $1c84, $2929, $4210, $294a, $1084, $2d6b, $4631, $56b5

; Host-packed assets patched at build time by bell_below.rs!
marker_str:
    .byte "TOKENS4SNES-BELL-BELOW",0
apu_marker:
    .byte "BELL-APU-SLOT",0
apu_data:
    .res 281, 0
model_marker:
    .byte "BELL-MODEL-SLOT",0
model_tbl:
    .res 40, 0
font_marker:
    .byte "BELL-FONT-SLOT",0
font_data:
    .res 800, 0
tiles_marker:
    .byte "BELL-TILES-SLOT",0
town_tiles:
    .res 1024, 0
bg1_map_data:
    .res 1024, 0
bg2_map_data:
    .res 1024, 0

.segment "HEADER"
    .byte "THE BELL BELOW       "
    .byte $20, $02, $05, $03, $01, $00, $00
    .word $0000, $0000

.segment "VECTORS"
    .word $0000, $0000
    .word rti_stub, rti_stub, rti_stub, nmi_handler
    .word $0000, rti_stub
    .word $0000, $0000
    .word rti_stub, $0000, rti_stub, rti_stub
    .word reset, rti_stub
