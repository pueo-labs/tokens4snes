; Native 65816 Wire Format v2 Frame Validator (#140, aligned with #136).
; 32 KiB SlowROM LoROM ($20), 100% Mode-7 safe (zero $211B-$2120 / $4202-$4206 writes).
;
; Validates a table of up to 160 Wire Format v2 frames against the exact Rust
; `tool_wire::decode_wire_frame` grammar:
;   Speakers:   Usr = 0, Sys = 1, Ast = 2
;   Controls:   Call = 3, ResOk = 4, ResErr = 5, Reply = 6, End = 7, EndUnsure = 8
;   Tools:      10..=28 (19 closed catalog tools with fixed arity and slot kind)
;   Slots:      N1..N4 = 32..=35, W1..W4 = 36..=39, R1..R2 = 40..=41,
;               C1 = 42, F1..F3 = 43..=45
;   Reserved:   9, 29..=31, 46..=255 -> rejected before dispatch
;
; Output records at WRAM $0400 + idx * 16:
;   [0]    err        (0 = ok, 1..=14 = rejection code)
;   [1]    kind       (0 = Usr, 1 = Sys, 2 = AstReply, 3 = AstTool, $FF = err)
;   [2]    speaker    (0..=2)
;   [3]    tool       (10..=28 for AstTool, 0 otherwise)
;   [4]    slot_count (arg count for AstTool, slot count for utterances)
;   [5]    ok_flag    (1 = ResOk, 0 otherwise)
;   [6]    res_slot   (40..=41 for ResOk, 0 otherwise)
;   [7]    unsure     (1 = EndUnsure, 0 = End)
;   [8..12] slots[0..4] (first 4 arg or utterance slots, 0-padded)
;   [12..16] zero

.p816
.smart
.include "hw.inc"
.include "ppu_init.inc"

; Direct page ($20..$3F)
DP_IDX       = $20 ; u16 case index
DP_IN        = $22 ; u16 byte offset in case_data (idx * 32)
DP_OUT       = $24 ; u16 byte offset in W_OUT (idx * 16)
DP_LEN       = $26 ; u16 packet length (low byte)
DP_POS       = $28 ; u16 cursor inside payload
DP_ARITY     = $2a ; u16 expected tool arg count
DP_KIND      = $2c ; u16 expected arg slot kind (0=none, 1=num, 2=word)
DP_SLOTS     = $2e ; u16 slots/args recorded so far
DP_RES       = $30 ; u16 result slot (40 or 41)
DP_TMP       = $32 ; u16 temp byte
DP_LIMIT     = $34 ; u16 max slots allowed for utterance

W_DONE_CPU   = $0010 ; u8  = 1 when finished (cpu::Cpu exit flag)
W_CANARY     = $01b0 ; u16 = $AC35
W_DONE       = $0200 ; u8  = 1 when finished
W_COUNT      = $0202 ; u16 = number of cases validated
W_OUT        = $0400 ; 160 * 16 B = $0400..$0DFF

CANARY_VAL   = $ac35
MAX_CASES    = 160

TOK_USR        = 0
TOK_SYS        = 1
TOK_AST        = 2
TOK_CALL       = 3
TOK_RES_OK     = 4
TOK_RES_ERR    = 5
TOK_REPLY      = 6
TOK_END        = 7
TOK_END_UNSURE = 8
TOK_TOOL_MIN   = 10
TOK_TOOL_MAX   = 28
TOK_N1         = 32
TOK_N4         = 35
TOK_W1         = 36
TOK_W4         = 39
TOK_R1         = 40
TOK_R2         = 41
TOK_C1         = 42
TOK_F3         = 45

.segment "CODE"

.proc rti_stub
    rti
.endproc

; Read payload byte at (DP_IN + DP_POS) into 8-bit A.
; Preserves DP_IN, DP_OUT, DP_POS. Returns in .a8 / .i16.
.proc read_pkt_byte
    rep #$20
    .a16
    .i16
    lda z:DP_IN
    clc
    adc z:DP_POS
    tax
    sep #$20
    .a8
    lda a:case_data+2, x
    rts
.endproc

; Record 8-bit A into W_OUT[DP_OUT + 8 + DP_SLOTS] if DP_SLOTS < 4,
; and increment DP_SLOTS. Expects .a8 / .i16, returns in .a8 / .i16.
.proc push_slot_byte
    .a8
    .i16
    sta z:DP_TMP
    rep #$20
    .a16
    lda z:DP_SLOTS
    cmp #4
    bcs @skip_store
    clc
    adc z:DP_OUT
    tax
    sep #$20
    .a8
    lda z:DP_TMP
    sta a:W_OUT+8, x
    rep #$20
    .a16
@skip_store:
    inc z:DP_SLOTS
    sep #$20
    .a8
    rts
.endproc

; Write rejection code in 8-bit A into W_OUT[DP_OUT + 0], set kind=$FF,
; and clear remaining record bytes. Expects .a8 / .i16, returns in .a16 / .i16.
.proc fail_case
    .a8
    .i16
    sta z:DP_TMP
    ldx a:DP_OUT
    lda #0
    sta a:W_OUT+2, x
    sta a:W_OUT+3, x
    sta a:W_OUT+4, x
    sta a:W_OUT+5, x
    sta a:W_OUT+6, x
    sta a:W_OUT+7, x
    sta a:W_OUT+8, x
    sta a:W_OUT+9, x
    sta a:W_OUT+10, x
    sta a:W_OUT+11, x
    lda z:DP_TMP
    sta a:W_OUT+0, x
    lda #$ff
    sta a:W_OUT+1, x
    rep #$20
    .a16
    rts
.endproc

; Validate one packet at case_data + DP_IN and populate W_OUT + DP_OUT.
; Expects .a16 / .i16, returns in .a16 / .i16.
.proc validate_one
    .a16
    .i16
    stz z:DP_POS
    stz z:DP_SLOTS
    stz z:DP_RES

    ldx a:DP_IN
    lda a:case_data, x
    and #$00ff
    sta z:DP_LEN

    ; Length must be 2..=24
    cmp #2
    bcc @err_len
    cmp #25
    bcs @err_len

    jsr read_pkt_byte       ; .a8: byte 0 = speaker
    .a8
    cmp #TOK_USR
    beq @do_usr
    cmp #TOK_SYS
    bne @not_sys
    jmp @do_sys
@not_sys:
    cmp #TOK_AST
    bne @err_spk
    jmp @do_ast

@err_len:
    sep #$20
    .a8
    lda #1
    jmp fail_case

@err_spk:
    .a8
    lda #2
    jmp fail_case

; ---- Usr: [Usr, (N1..N4 | W1..W4)* <= 8, End] ----
@do_usr:
    .a8
    ldx a:DP_OUT
    lda #0
    sta a:W_OUT+1, x        ; kind = 0 (Usr)
    sta a:W_OUT+2, x        ; speaker = 0 (Usr)
    rep #$20
    .a16
    lda #1
    sta z:DP_POS
@usr_lp:
    lda z:DP_POS
    inc a
    cmp z:DP_LEN
    beq @usr_end            ; last byte must be End
    jsr read_pkt_byte       ; .a8
    .a8
    cmp #TOK_N1
    bcc @err_usr
    cmp #(TOK_W4 + 1)
    bcs @err_usr
    jsr push_slot_byte
    rep #$20
    .a16
    lda z:DP_SLOTS
    cmp #9
    bcs @err_usr_16
    inc z:DP_POS
    bra @usr_lp

@usr_end:
    .a16
    jsr read_pkt_byte       ; .a8
    .a8
    cmp #TOK_END
    bne @err_usr
    ldx a:DP_OUT
    lda z:DP_SLOTS
    sta a:W_OUT+4, x
    rep #$20
    .a16
    rts

@err_usr_16:
    .a16
    sep #$20
@err_usr:
    .a8
    lda #3
    jmp fail_case

; ---- Sys: [Sys, (N1..N4 | W1..W4 | C1 | F1..F3)* <= 12, End] ----
@do_sys:
    .a8
    ldx a:DP_OUT
    lda #1
    sta a:W_OUT+1, x        ; kind = 1 (Sys)
    sta a:W_OUT+2, x        ; speaker = 1 (Sys)
    rep #$20
    .a16
    lda #1
    sta z:DP_POS
@sys_lp:
    lda z:DP_POS
    inc a
    cmp z:DP_LEN
    beq @sys_end
    jsr read_pkt_byte       ; .a8
    .a8
    cmp #TOK_N1
    bcc @err_sys
    cmp #(TOK_W4 + 1)
    bcc @sys_ok_slot
    cmp #TOK_C1
    bcc @err_sys            ; rejects R1 (40) and R2 (41)
    cmp #(TOK_F3 + 1)
    bcs @err_sys
@sys_ok_slot:
    jsr push_slot_byte
    rep #$20
    .a16
    lda z:DP_SLOTS
    cmp #13
    bcs @err_sys_16
    inc z:DP_POS
    bra @sys_lp

@sys_end:
    .a16
    jsr read_pkt_byte       ; .a8
    .a8
    cmp #TOK_END
    bne @err_sys
    ldx a:DP_OUT
    lda z:DP_SLOTS
    sta a:W_OUT+4, x
    rep #$20
    .a16
    rts

@err_sys_16:
    .a16
    sep #$20
@err_sys:
    .a8
    lda #4
    jmp fail_case

; ---- Ast: byte 1 must be Reply (6) or Call (3) ----
@do_ast:
    .a8
    ldx a:DP_OUT
    lda #TOK_AST
    sta a:W_OUT+2, x        ; speaker = 2 (Ast)
    rep #$20
    .a16
    lda #1
    sta z:DP_POS
    jsr read_pkt_byte       ; .a8: byte 1
    .a8
    cmp #TOK_REPLY
    beq @do_ast_reply
    cmp #TOK_CALL
    bne @err_ast_tag
    jmp @do_ast_tool

@err_ast_tag:
    .a8
    lda #5
    jmp fail_case

; ---- AstReply: [Ast, Reply, (any valid slot 32..=45)*, End|EndUnsure] ----
@do_ast_reply:
    .a8
    ldx a:DP_OUT
    lda #2
    sta a:W_OUT+1, x        ; kind = 2 (AstReply)
    rep #$20
    .a16
    lda z:DP_LEN
    cmp #3
    bcc @err_ast_reply_16
    lda #2
    sta z:DP_POS
@ar_lp:
    lda z:DP_POS
    inc a
    cmp z:DP_LEN
    beq @ar_end
    jsr read_pkt_byte       ; .a8
    .a8
    cmp #TOK_N1
    bcc @err_ast_reply
    cmp #(TOK_F3 + 1)
    bcs @err_ast_reply
    jsr push_slot_byte
    rep #$20
    .a16
    inc z:DP_POS
    bra @ar_lp

@ar_end:
    .a16
    jsr read_pkt_byte       ; .a8
    .a8
    cmp #TOK_END
    beq @ar_done_sure
    cmp #TOK_END_UNSURE
    bne @err_ast_reply
    ldx a:DP_OUT
    lda #1
    sta a:W_OUT+7, x        ; unsure = 1
@ar_done_sure:
    ldx a:DP_OUT
    lda z:DP_SLOTS
    sta a:W_OUT+4, x
    rep #$20
    .a16
    rts

@err_ast_reply_16:
    .a16
    sep #$20
@err_ast_reply:
    .a8
    lda #6
    jmp fail_case

; ---- AstTool: [Ast, Call, tool(10..=28), args..., ResOk|ResErr, [res], Reply, [res], End|EndUnsure] ----
@do_ast_tool:
    .a8
    ldx a:DP_OUT
    lda #3
    sta a:W_OUT+1, x        ; kind = 3 (AstTool)
    rep #$20
    .a16
    lda z:DP_LEN
    cmp #6
    bcc @err_tool_16
    lda #2
    sta z:DP_POS
    jsr read_pkt_byte       ; .a8: tool ID
    .a8
    cmp #TOK_TOOL_MIN
    bcc @err_tool
    cmp #(TOK_TOOL_MAX + 1)
    bcs @err_tool
    ldx a:DP_OUT
    sta a:W_OUT+3, x        ; record tool ID

    ; Look up arity and arg kind from tables indexed by (tool - 10)
    sec
    sbc #TOK_TOOL_MIN
    rep #$20
    .a16
    and #$00ff
    tax
    sep #$20
    .a8
    lda a:tool_arity, x
    sta z:DP_ARITY
    lda a:tool_kind, x
    sta z:DP_KIND
    rep #$20
    .a16
    lda z:DP_ARITY
    and #$00ff
    sta z:DP_ARITY
    lda z:DP_KIND
    and #$00ff
    sta z:DP_KIND

    lda #3
    sta z:DP_POS

    ; Read exactly DP_ARITY argument slots of DP_KIND
@arg_lp:
    .a16
    lda z:DP_SLOTS
    cmp z:DP_ARITY
    beq @args_done
    lda z:DP_POS
    cmp z:DP_LEN
    bcs @err_arg_16
    jsr read_pkt_byte       ; .a8
    .a8
    ldx a:DP_KIND
    cpx #1
    beq @chk_num_arg
    cpx #2
    beq @chk_word_arg
    bra @err_arg

@chk_num_arg:
    cmp #TOK_N1
    bcc @err_arg
    cmp #(TOK_N4 + 1)
    bcs @err_arg
    bra @arg_ok

@chk_word_arg:
    cmp #TOK_W1
    bcc @err_arg
    cmp #(TOK_W4 + 1)
    bcs @err_arg

@arg_ok:
    jsr push_slot_byte
    rep #$20
    .a16
    inc z:DP_POS
    bra @arg_lp

@err_tool_16:
    .a16
    sep #$20
@err_tool:
    .a8
    lda #7
    jmp fail_case

@err_arg_16:
    .a16
    sep #$20
@err_arg:
    .a8
    lda #8
    jmp fail_case

@args_done:
    .a16
    ldx a:DP_OUT
    sep #$20
    .a8
    lda z:DP_SLOTS
    sta a:W_OUT+4, x
    rep #$20
    .a16
    lda z:DP_POS
    cmp z:DP_LEN
    bcs @err_status_16
    jsr read_pkt_byte       ; .a8: ResOk (4) or ResErr (5)
    .a8
    cmp #TOK_RES_OK
    beq @is_ok
    cmp #TOK_RES_ERR
    beq @is_err
    bra @err_status

@err_status_16:
    .a16
    sep #$20
@err_status:
    .a8
    lda #9
    jmp fail_case

@is_ok:
    .a8
    ldx a:DP_OUT
    lda #1
    sta a:W_OUT+5, x        ; ok_flag = 1
    rep #$20
    .a16
    inc z:DP_POS
    lda z:DP_POS
    cmp z:DP_LEN
    bcs @err_res_16
    jsr read_pkt_byte       ; .a8: R1 (40) or R2 (41)
    .a8
    cmp #TOK_R1
    bcc @err_res
    cmp #(TOK_R2 + 1)
    bcs @err_res
    sta z:DP_RES
    ldx a:DP_OUT
    sta a:W_OUT+6, x        ; res_slot
    rep #$20
    .a16
    inc z:DP_POS
    bra @chk_reply

@err_res_16:
    .a16
    sep #$20
@err_res:
    .a8
    lda #10
    jmp fail_case

@is_err:
    .a8
    stz z:DP_RES
    rep #$20
    .a16
    inc z:DP_POS

@chk_reply:
    .a16
    lda z:DP_POS
    cmp z:DP_LEN
    bcs @err_reply_16
    jsr read_pkt_byte       ; .a8: must be Reply (6)
    .a8
    cmp #TOK_REPLY
    bne @err_reply
    rep #$20
    .a16
    inc z:DP_POS

    ; If ResOk (DP_RES != 0), next byte must match DP_RES
    sep #$20
    .a8
    lda z:DP_RES
    beq @chk_end
    rep #$20
    .a16
    lda z:DP_POS
    cmp z:DP_LEN
    bcs @err_rep_slot_16
    jsr read_pkt_byte       ; .a8
    .a8
    cmp z:DP_RES
    bne @err_rep_slot
    rep #$20
    .a16
    inc z:DP_POS
    bra @chk_end

@err_reply_16:
    .a16
    sep #$20
@err_reply:
    .a8
    lda #11
    jmp fail_case

@err_rep_slot_16:
    .a16
    sep #$20
@err_rep_slot:
    .a8
    lda #12
    jmp fail_case

@chk_end:
    rep #$20
    .a16
    lda z:DP_POS
    cmp z:DP_LEN
    bcs @err_end_16
    jsr read_pkt_byte       ; .a8: must be End (7) or EndUnsure (8)
    .a8
    cmp #TOK_END
    beq @end_ok
    cmp #TOK_END_UNSURE
    bne @err_end
    ldx a:DP_OUT
    lda #1
    sta a:W_OUT+7, x        ; unsure = 1
@end_ok:
    rep #$20
    .a16
    inc z:DP_POS
    lda z:DP_POS
    cmp z:DP_LEN
    bne @err_trail_16
    rts

@err_end_16:
    .a16
    sep #$20
@err_end:
    .a8
    lda #13
    jmp fail_case

@err_trail_16:
    .a16
    sep #$20
    .a8
    lda #14
    jmp fail_case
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
    phk
    plb

    lda #CANARY_VAL
    sta a:W_CANARY
    ldx #0
@clr_hdr:
    stz a:$0200, x
    inx
    inx
    cpx #$0200
    bne @clr_hdr

    ldx #0
@clr_out:
    stz a:W_OUT, x
    inx
    inx
    cpx #(MAX_CASES * 16)
    bne @clr_out

    sep #$20
    .a8
    lda #$80
    sta INIDISP
    ppu_quiet
    stz NMITIMEN
    stz HDMAEN
    rep #$20
    .a16

    lda a:case_count
    cmp #(MAX_CASES + 1)
    bcc @cnt_ok
    lda #MAX_CASES
@cnt_ok:
    sta a:W_COUNT
    stz z:DP_IDX
    stz z:DP_IN
    stz z:DP_OUT

@lp:
    lda z:DP_IDX
    cmp a:W_COUNT
    bcs @done
    jsr validate_one
    lda z:DP_IN
    clc
    adc #32
    sta z:DP_IN
    lda z:DP_OUT
    clc
    adc #16
    sta z:DP_OUT
    inc z:DP_IDX
    bra @lp

@done:
    sep #$20
    .a8
    lda #1
    sta a:W_DONE
    sta a:W_DONE_CPU
@halt:
    bra @halt
.endproc

; Tool signature tables for WireTok IDs 10..=28 (19 tools)
; 10:Add 11:Sub 12:Mul 13:Div 14:Conv 15:Dice 16:DateAdd 17:Timer
; 18:NoteSave 19:NoteGet 20:ListAdd 21:Define 22:Lookup 23:Spell
; 24:See 25:Say 26:Hold 27:Play 28:Want
tool_arity:
    .byte 2, 2, 2, 2, 1, 2, 4, 1, 2, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0
; Kind: 0 = none, 1 = numeric (N1..N4), 2 = word (W1..W4)
tool_kind:
    .byte 1, 1, 1, 1, 1, 1, 1, 1, 2, 2, 2, 2, 2, 2, 0, 0, 0, 0, 0

.byte "T4S-WIRE-V2", 0
case_count: .word 0
case_data:  .res (MAX_CASES * 32)

.segment "HEADER"
    .byte "T4S WIRE V2 BENCH    "
    .byte $20, $00, $05, $00, $01, $00, $00
    .word 0, 0

.segment "VECTORS"
    .word 0, 0, rti_stub, rti_stub, rti_stub, rti_stub, 0, rti_stub
    .word 0, 0, rti_stub, 0, rti_stub, rti_stub, reset, rti_stub
