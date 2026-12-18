; Morning Ferry (#158) & Recurrent-State SRAM Runtime (#145).
; Original 65816 assembly. Builds cleanly on BOTH:
;   - 4 MiB FastROM HiROM ($31, cfg/hirom4m.cfg): cold archive sig at $C3:0000
;   - 6 MiB FastROM ExHiROM ($35, D24, cfg/exhirom6m.cfg, -D FERRY_EXHIROM):
;     hot code/font/anchors in lower FastROM ($80/$C1/$C2), cold archive at $41:0000.
;
; Aesthetic: period night-blue-to-dawn-rose harbor correspondence desk (Mode 1 BG3):
;   Field = night blue ($28C5), Ink = letter cream ($77BD), Highlight = candle amber ($1EFE).
; Mode-7 safe: zero writes to $211B-$2120 or $4202/$4203.
;
; Controls (pad only):
;   SELECT    : Toggle authored mail / deterministic 120-step relay
;   LEFT/RIGHT: Pick a question. B pauses an automatic relay at a checkpoint.
;   UP / DOWN : Choose correspondent (0=Lighthouse Niece, 1=Ship's Cook, 2=Field Botanist)
;   START     : Advance one 16-token checkpoint window & commit atomic two-copy SRAM
;   A         : Complete authored letter (MODEL OFF) or run remaining tokens to 120 (MODEL ON)
;   L         : Restore previous word-boundary WRAM snapshot (4-slot undo ring)

.p816
.smart
.include "hw.inc"
.include "ppu_init.inc"

RDNMI         = $4210
HVBJOY        = $4212
JOY1L         = $4218
MDMAEN        = $420b

FONT_BANK     = $c1          ; $C1:0000 = 50 glyphs + 192 panorama tiles
ANCHOR_BASE   = $c20000      ; 3 x 16 B ROM persona anchors (folded at cold boot!)
SRAM_PAGE_A   = $b06000      ; Two-copy atomic journal Page A (164 B)
SRAM_PAGE_B   = $b07000      ; Two-copy atomic journal Page B (164 B)

CANARY_VAL    = $ac35
COMMIT_MAGIC  = $cafe
TARGET_TOKS   = 120
REC_LEN       = 164          ; 160 B body + 2 B CRC + 2 B commit word

; Direct page ($20..$4F, D=$0000)
DP_LAST_PAD   = $20 ; u16
DP_EDGE       = $22 ; u16
DP_TMP0       = $24 ; u16
DP_TMP1       = $26 ; u16
DP_PAL_ATTR   = $28 ; u16
DP_CRC        = $2a ; u16
DP_STEP_REM   = $2c ; u8  remaining tokens in current batch
DP_I          = $2d ; u8
DP_CARRY      = $2e ; u8
DP_A_OK       = $2f ; u8
DP_B_OK       = $30 ; u8
DP_A_EPOCH    = $32 ; u16
DP_B_EPOCH    = $34 ; u16

; WRAM state ($0200..$04FF; verified by morning-ferry-check)
W_CANARY      = $01b0 ; u16 = $AC35
W_READY       = $0200 ; u8  = 1 when booted
W_BOARD_KIND  = $0201 ; u8  = 4 (HiROM 4M) or 6 (ExHiROM 6M)
W_COLD_SIG    = $0202 ; u16 = $4d46 ("MF") read from cold bank
W_MODEL_ON    = $0204 ; u8  = 0 (MODEL OFF authored default) or 1 (120-tok recurrent writer)
W_CORR_ID     = $0205 ; u8  = 0..2 correspondent
W_TOK_DONE    = $0206 ; u8  = 0..120 committed tokens
W_LETTER_DONE = $0207 ; u8  = 1 when 120 tokens (or authored letter) finished
W_AUTH_READY  = $0208 ; u8  = 1 when MODEL OFF authored letter displayed
W_SRAM_OK     = $0209 ; u8  = 1 if cold boot resumed from valid two-copy SRAM
W_ACTIVE_PAGE = $020a ; u8  = 0 (Page A) or 1 (Page B) last restored/written
W_UNDO_OK     = $020b ; u8  = 1 when L snapshot-ring undo restored prior state
W_SNAP_HEAD   = $020c ; u8  = 0..3 WRAM snapshot ring index
W_GEN_EPOCH   = $020e ; u16 = monotonic two-copy journal epoch
W_STATE_CRC   = $0210 ; u16 = CRC-16 of W_REC_STATE[16]
W_JOURN_CRC   = $0212 ; u16 = CRC-16 of W_TOK_JOURNAL[120]
W_HUD_DIRTY   = $0214 ; u8
W_NMI_CNT     = $0216 ; u16
W_SNAP_COUNT  = $0218 ; u8  = valid snapshots in ring (0..4)
W_SNAP_TOKS   = $0219 ; 4 B = saved W_TOK_DONE per snapshot slot
W_RUNNING     = $021d ; one bounded batch per poll until B or completion

W_REC_STATE   = $0240 ; 16 B recurrent hidden state
W_NEXT_STATE  = $0250 ; 16 B scratch next state
W_SNAP_RING   = $0260 ; 64 B = 4 x 16 B word-boundary WRAM undo snapshots (#145)
W_SLIP_LEDGER = $02a0 ; 16 B exact player fact-slip ledger (X6: never decays!)
W_TOK_JOURNAL = $0300 ; 120 B committed output token IDs (0..119)
W_SRAM_BUF    = $0400 ; 164 B atomic SRAM staging buffer
.ifdef FERRY_TRACE
W_TRACE_LEN   = $04b0
W_TRACE       = $0500 ; 166 offset/value pairs read back from the selected SRAM page
.endif
W_BG3_MAP     = $1000 ; 2 KiB BG3 tilemap mirror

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
.ifdef FERRY_EXHIROM
    jml f:fast_entry
.else
    jml f:fast_entry + $800000
.endif
.endproc

marker_str:
    .byte "TOKENS4SNES-MORNING-FERRY",0

.ifdef FERRY_EXHIROM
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

; CRC-16/CCITT for one byte starting from zero, high bit first.
crc_table:
.repeat 256, i
    residue .set i << 8
    .repeat 8
        .if residue & $8000
            residue .set ((residue << 1) & $ffff) ^ $1021
        .else
            residue .set (residue << 1) & $ffff
        .endif
    .endrepeat
    .word residue
.endrepeat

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
    phx
    rep #$20
    .a16
    and #$00ff
    asl a
    tax
    lda z:DP_CRC
    xba
    and #$ff00
    eor f:crc_table,x
    sta z:DP_CRC
    sep #$20
    .a8
    plx
    inx
    dey
    bra @byte
@done:
    rts
.endproc

; Load 16-byte ROM persona anchor for W_CORR_ID from $C2:0000 + corr_id * 16 (#145).
.proc load_rom_anchor
    .a8
    .i16
    lda a:W_CORR_ID
    rep #$20
    .a16
    and #$00ff
    asl
    asl
    asl
    asl
    tax
    sep #$20
    .a8
    ldy #0
@cp:
    lda f:ANCHOR_BASE,x
    sta a:W_REC_STATE,y
    inx
    iny
    cpy #16
    bne @cp
    ; Initialize exact player fact slips (X6: CAT:MILO = $01/$42, PIER:EAST = $02/$55)
    lda #$01
    sta a:W_SLIP_LEDGER+0
    lda #$42
    sta a:W_SLIP_LEDGER+1
    lda #$01
    sta a:W_SLIP_LEDGER+2
    lda #$02
    sta a:W_SLIP_LEDGER+4
    lda #$55
    sta a:W_SLIP_LEDGER+5
    lda #$01
    sta a:W_SLIP_LEDGER+6
    rts
.endproc

; Push current W_REC_STATE[16] + W_TOK_DONE into 4-slot WRAM undo ring W_SNAP_RING (#145).
.proc push_wram_snapshot
    .a8
    .i16
    lda a:W_SNAP_HEAD
    and #$03
    rep #$20
    .a16
    and #$00ff
    tax
    sep #$20
    .a8
    lda a:W_TOK_DONE
    sta a:W_SNAP_TOKS,x
    rep #$20
    .a16
    txa
    asl
    asl
    asl
    asl
    tax
    sep #$20
    .a8
    ldy #0
@cp:
    lda a:W_REC_STATE,y
    sta a:W_SNAP_RING,x
    inx
    iny
    cpy #16
    bne @cp
    lda a:W_SNAP_HEAD
    inc a
    and #$03
    sta a:W_SNAP_HEAD
    lda a:W_SNAP_COUNT
    cmp #4
    bcs @cnt_ok
    inc a
    sta a:W_SNAP_COUNT
@cnt_ok:
    rts
.endproc

; L button: restore prior snapshot from WRAM ring when populated!
.proc undo_wram_snapshot
    .a8
    .i16
    lda a:W_SNAP_COUNT
    bne @has_snap
    stz a:W_UNDO_OK
    rts
@has_snap:
    dec a
    sta a:W_SNAP_COUNT
    lda a:W_SNAP_HEAD
    dec a
    and #$03
    sta a:W_SNAP_HEAD
    rep #$20
    .a16
    and #$00ff
    tax
    sep #$20
    .a8
    ; Keep MODEL OFF authored completion intact; on MODEL ON restore token count too.
    lda a:W_AUTH_READY
    bne @skip_tok
    lda a:W_SNAP_TOKS,x
    sta a:W_TOK_DONE
    phx
    jsr clear_unused_ids
    plx
    lda a:W_TOK_DONE
    cmp #TARGET_TOKS
    bcs @skip_tok
    stz a:W_LETTER_DONE
@skip_tok:
    rep #$20
    .a16
    txa
    asl
    asl
    asl
    asl
    tax
    sep #$20
    .a8
    ldy #0
@cp:
    lda a:W_SNAP_RING,x
    sta a:W_REC_STATE,y
    inx
    iny
    cpy #16
    bne @cp
    lda #1
    sta a:W_UNDO_OK
    rts
.endproc

; Refresh W_STATE_CRC and W_JOURN_CRC in WRAM.
.proc update_crcs
    .a8
    .i16
    ldx #W_REC_STATE
    ldy #16
    jsr crc16_wram
    rep #$20
    .a16
    lda z:DP_CRC
    sta a:W_STATE_CRC
    sep #$20
    .a8
    ldx #W_TOK_JOURNAL
    ldy #TARGET_TOKS
    jsr crc16_wram
    rep #$20
    .a16
    lda z:DP_CRC
    sta a:W_JOURN_CRC
    sep #$20
    .a8
    rts
.endproc

; An earlier letter or a discarded continuation must never leak into a new save.
.proc clear_unused_ids
    .a8
    .i16
    rep #$20
    .a16
    lda a:W_TOK_DONE
    and #$00ff
    tax
    sep #$20
    .a8
@tail:
    cpx #TARGET_TOKS
    bcs @done
    stz a:W_TOK_JOURNAL,x
    inx
    bra @tail
@done:
    rts
.endproc

; The diagnostic build records each actual SRAM store, including invalidation.
.macro store_byte base
    sta f:base,x
.ifdef FERRY_TRACE
    pha
    ldy a:W_TRACE_LEN
    txa
    sta a:W_TRACE,y
    lda f:base,x
    sta a:W_TRACE+1,y
    iny
    iny
    sty a:W_TRACE_LEN
    pla
.endif
.endmacro

.macro write_page base
    .local copy
    lda #0
    ldx #162
    store_byte base
    inx
    store_byte base
    ldx #0
copy:
    lda a:W_SRAM_BUF,x
    store_byte base
    inx
    cpx #REC_LEN
    bne copy
.endmacro

; Atomic two-copy battery SRAM commit (#145, #158):
; Alternates Page A ($B0:6000) and Page B ($B0:7000) by epoch parity, writing $CAFE last!
.proc commit_sram_checkpoint
    .a8
    .i16
    rep #$20
    .a16
    inc a:W_GEN_EPOCH
    sep #$20
    .a8

    ; Pack 160-byte journal body into W_SRAM_BUF
    lda #$4d                ; 'M'
    sta a:W_SRAM_BUF+0
    lda #$46                ; 'F'
    sta a:W_SRAM_BUF+1
    lda #$30                ; '0'
    sta a:W_SRAM_BUF+2
    lda #$31                ; '1'
    sta a:W_SRAM_BUF+3
    rep #$20
    .a16
    lda a:W_GEN_EPOCH
    sta a:W_SRAM_BUF+4
    sep #$20
    .a8
    lda a:W_CORR_ID
    sta a:W_SRAM_BUF+6
    lda a:W_TOK_DONE
    sta a:W_SRAM_BUF+7

    ldx #0
@cp_st:
    lda a:W_REC_STATE,x
    sta a:W_SRAM_BUF+8,x
    lda a:W_SLIP_LEDGER,x
    sta a:W_SRAM_BUF+24,x
    inx
    cpx #16
    bne @cp_st

    ldx #0
@cp_j:
    lda a:W_TOK_JOURNAL,x
    sta a:W_SRAM_BUF+40,x
    inx
    cpx #TARGET_TOKS
    bne @cp_j

    ldx #W_SRAM_BUF
    ldy #160
    jsr crc16_wram
    rep #$20
    .a16
    lda z:DP_CRC
    sta a:W_SRAM_BUF+160
    lda #COMMIT_MAGIC
    sta a:W_SRAM_BUF+162
    sep #$20
    .a8

    ; Odd epoch -> Page A ($B0:6000); Even epoch -> Page B ($B0:7000)
.ifdef FERRY_TRACE
    rep #$20
    .a16
    stz a:W_TRACE_LEN
    sep #$20
    .a8
.endif
    lda a:W_GEN_EPOCH
    and #$01
    beq write_b

    write_page SRAM_PAGE_A
    stz a:W_ACTIVE_PAGE
    rts

write_b:
    write_page SRAM_PAGE_B
    lda #1
    sta a:W_ACTIVE_PAGE
    rts
.endproc

; Validate W_SRAM_BUF (magic "MF01", commit $CAFE, CRC-16 over 160 B). Returns Carry SET if valid.
.proc validate_sram_buf
    .a8
    .i16
    lda a:W_SRAM_BUF+0
    cmp #$4d
    bne @fail
    lda a:W_SRAM_BUF+1
    cmp #$46
    bne @fail
    lda a:W_SRAM_BUF+2
    cmp #$30
    bne @fail
    lda a:W_SRAM_BUF+3
    cmp #$31
    bne @fail
    lda a:W_SRAM_BUF+6
    cmp #3
    bcs @fail
    lda a:W_SRAM_BUF+32
    cmp #2
    bcs @fail
    lda a:W_SRAM_BUF+7
    beq @fail
    cmp #TARGET_TOKS
    beq @count_ok
    bcs @fail
    and #$0f
    bne @fail
@count_ok:
    rep #$20
    .a16
    lda a:W_SRAM_BUF+7
    and #$00ff
    tax
    sep #$20
    .a8
@id:
    lda a:W_SRAM_BUF+39,x
    beq @fail
    cmp #129
    bcs @fail
    dex
    bne @id
    rep #$20
    .a16
    lda a:W_SRAM_BUF+162
    cmp #COMMIT_MAGIC
    bne @fail_a16
    sep #$20
    .a8
    ldx #W_SRAM_BUF
    ldy #160
    jsr crc16_wram
    rep #$20
    .a16
    lda z:DP_CRC
    cmp a:W_SRAM_BUF+160
    bne @fail_a16
    sep #$20
    .a8
    sec
    rts
@fail_a16:
    sep #$20
    .a8
@fail:
    clc
    rts
.endproc

; Load highest valid epoch from Page A ($B0:6000) or Page B ($B0:7000)!
.proc load_sram_two_copy
    .a8
    .i16
    stz z:DP_A_OK
    stz z:DP_B_OK
    rep #$20
    .a16
    stz z:DP_A_EPOCH
    stz z:DP_B_EPOCH
    sep #$20
    .a8

    ; Check Page A
    ldx #0
@ra:
    lda f:SRAM_PAGE_A,x
    sta a:W_SRAM_BUF,x
    inx
    cpx #REC_LEN
    bne @ra
    jsr validate_sram_buf
    bcc @chk_b
    lda a:W_SRAM_BUF+4
    and #1
    beq @chk_b
    lda #1
    sta z:DP_A_OK
    rep #$20
    .a16
    lda a:W_SRAM_BUF+4
    sta z:DP_A_EPOCH
    sep #$20
    .a8

@chk_b:
    ldx #0
@rb:
    lda f:SRAM_PAGE_B,x
    sta a:W_SRAM_BUF,x
    inx
    cpx #REC_LEN
    bne @rb
    jsr validate_sram_buf
    bcc @pick
    lda a:W_SRAM_BUF+4
    and #1
    bne @pick
    lda #1
    sta z:DP_B_OK
    rep #$20
    .a16
    lda a:W_SRAM_BUF+4
    sta z:DP_B_EPOCH
    sep #$20
    .a8

@pick:
    lda z:DP_A_OK
    ora z:DP_B_OK
    bne @has_valid
    stz a:W_SRAM_OK
    rts

@has_valid:
    ; Serial arithmetic modulo 65536. Opposite parity excludes ties and half range.
    lda z:DP_B_OK
    beq @use_a
    lda z:DP_A_OK
    beq @use_b
    rep #$20
    .a16
    lda z:DP_B_EPOCH
    sec
    sbc z:DP_A_EPOCH
    sep #$20
    .a8
    bpl @use_b

@use_a:
    ldx #0
@ra2:
    lda f:SRAM_PAGE_A,x
    sta a:W_SRAM_BUF,x
    inx
    cpx #REC_LEN
    bne @ra2
    stz a:W_ACTIVE_PAGE
    bra @apply

@use_b:
    ; W_SRAM_BUF already holds Page B!
    lda #1
    sta a:W_ACTIVE_PAGE

@apply:
    rep #$20
    .a16
    lda a:W_SRAM_BUF+4
    sta a:W_GEN_EPOCH
    sep #$20
    .a8
    lda a:W_SRAM_BUF+6
    sta a:W_CORR_ID
    lda a:W_SRAM_BUF+7
    sta a:W_TOK_DONE
    ldx #0
@ap_st:
    lda a:W_SRAM_BUF+8,x
    sta a:W_REC_STATE,x
    lda a:W_SRAM_BUF+24,x
    sta a:W_SLIP_LEDGER,x
    inx
    cpx #16
    bne @ap_st
    ldx #0
@ap_j:
    lda a:W_SRAM_BUF+40,x
    sta a:W_TOK_JOURNAL,x
    inx
    cpx #TARGET_TOKS
    bne @ap_j
    jsr clear_unused_ids
    lda a:W_TOK_DONE
    cmp #TARGET_TOKS
    bcc @not_fin
    lda #1
    sta a:W_LETTER_DONE
@not_fin:
    lda #1
    sta a:W_SRAM_OK
    jsr update_crcs
    rts
.endproc

; Advance recurrent state by ONE token (100% Mode-7 safe integer shift/XOR/add recurrence
; matching Rust MorningFerryRef::step_one_token bit for bit!).
.proc step_one_token
    .a8
    .i16
    lda a:W_TOK_DONE
    cmp #TARGET_TOKS
    bcc @do_step
    rts

@do_step:
    jsr push_wram_snapshot
    stz z:DP_I
@st_lp:
    lda z:DP_I
    cmp #16
    bcs @copy_next
    ; j = (i + 5) & 15
    clc
    adc #5
    and #$0f
    rep #$20
    .a16
    and #$00ff
    tay                     ; Y = j
    lda z:DP_I
    and #$00ff
    tax                     ; X = i
    sep #$20
    .a8
    ; next[i] = (rotl8(s[i], 1) ^ s[j] ^ W_TOK_DONE) + i * 7 + 3 + W_CORR_ID
    lda a:W_REC_STATE,x
    asl a
    adc #0                  ; 8-bit rotate left 1!
    eor a:W_REC_STATE,y
    eor a:W_TOK_DONE
    clc
    adc f:STEP_BIAS,x
    clc
    adc a:W_CORR_ID
    sta a:W_NEXT_STATE,x
    inc z:DP_I
    bra @st_lp

@copy_next:
    ldx #0
@cpn:
    lda a:W_NEXT_STATE,x
    sta a:W_REC_STATE,x
    inx
    cpx #16
    bne @cpn

    ; Emit output token = ((s[0] ^ s[7] ^ s[15]) & $7F) + 1 (in 1..=128)
    lda a:W_REC_STATE+0
    eor a:W_REC_STATE+7
    eor a:W_REC_STATE+15
    and #$7f
    inc a
    pha
    lda a:W_TOK_DONE
    rep #$20
    .a16
    and #$00ff
    tax
    sep #$20
    .a8
    pla
    sta a:W_TOK_JOURNAL,x

    inc a:W_TOK_DONE

    ; Auto-checkpoint two-copy SRAM every 16 tokens OR at final token 120!
    lda a:W_TOK_DONE
    cmp #TARGET_TOKS
    beq @fin_chk
    and #$0f
    bne @done
    jsr commit_sram_checkpoint
@done:
    rts
@fin_chk:
    lda #1
    sta a:W_LETTER_DONE
    jsr commit_sram_checkpoint
    rts
.endproc

STEP_BIAS:
    .byte 3, 10, 17, 24, 31, 38, 45, 52, 59, 66, 73, 80, 87, 94, 101, 108

.proc ascii_to_tile
    .a8
    .i16
    cmp #$41
    bcc @not_let
    cmp #$5b
    bcs @not_let
    sec
    sbc #$40
    rts
@not_let:
    cmp #$30
    bcc @not_dig
    cmp #$3a
    bcs @not_dig
    sec
    sbc #$15
    rts
@not_dig:
    cmp #$3a
    beq @colon
    cmp #$2d
    beq @dash
    lda #0
    rts
@colon:
    lda #37
    rts
@dash:
    lda #38
    rts
.endproc

.proc draw_row_32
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

.proc dma_hud
    .a8
    .i16
    lda #$80
    sta VMAIN
    lda #$00
    sta VMADD
    lda #$10
    sta VMADD+1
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
    sta $4306
    lda #$01
    sta MDMAEN
    rts
.endproc

; Text lives in fixed-size rows. The route chooses one of six letters.
.macro line text
    .assert .strlen(text) <= 30, error, "letter outside safe area"
    .byte text
    .repeat 32-.strlen(text)
        .byte $20
    .endrepeat
.endmacro

.macro show_row label, row
    ldx #(label-str_table)
    ldy #row
    jsr draw_row_32
.endmacro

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
    ldx #0
@harbor:
    txa
    lsr
    clc
    adc #$2832
    sta a:W_BG3_MAP+4*64,x
    inx
    inx
    cpx #384
    bne @harbor
    lda #$2400
    sta z:DP_PAL_ATTR
    sep #$20
    .a8
    show_row heading, 2
    lda a:W_CORR_ID
    rep #$20
    .a16
    and #$00ff
    asl
    asl
    asl
    asl
    asl
    clc
    adc #(senders-str_table)
    tax
    sep #$20
    .a8
    ldy #11
    jsr draw_row_32
    lda a:W_LETTER_DONE
    beq @prompt
    lda a:W_AUTH_READY
    bne @paper
    show_row delivered, 20
    bra @letter
@paper:
    show_row paper, 20
@letter:
    rep #$20
    .a16
    lda #$2000
    sta z:DP_PAL_ATTR
    lda a:W_CORR_ID
    and #$00ff
    asl
    ora a:W_SLIP_LEDGER+8
    and #7
    asl
    asl
    asl
    asl
    asl
    asl
    asl
    clc
    adc #(letters-str_table)
    tax
    sep #$20
    .a8
    ldy #13
    jsr draw_row_32
    ldy #14
    jsr draw_row_32
    ldy #16
    jsr draw_row_32
    ldy #17
    jsr draw_row_32
    bra @controls
@prompt:
    lda a:W_SLIP_LEDGER+8
    beq @cat
    show_row pier_question, 13
    bra @mode
@cat:
    show_row cat_question, 13
@mode:
    lda a:W_MODEL_ON
    beq @read
    show_row relay_hint, 16
    bra @meter
@read:
    show_row read_hint, 16
@meter:
    show_row meter, 19
    lda a:W_TOK_DONE
    lsr
    lsr
    lsr
    beq @controls
    sta z:DP_TMP1
    ldx #0
@ink:
    lda #48
    sta a:W_BG3_MAP+19*64+18,x
    inx
    inx
    dec z:DP_TMP1
    bne @ink
@controls:
    rep #$20
    .a16
    lda #$2000
    sta z:DP_PAL_ATTR
    sep #$20
    .a8
    show_row choose_hint, 23
    show_row buttons, 25
    lda #1
    sta a:W_HUD_DIRTY
    rts
.endproc

str_table:
heading:       line "   MORNING FERRY    NIGHT POST"
senders:       line "   1   THE LIGHTHOUSE KEEPER"
               line "   2   THE GALLEY COOK"
               line "   3   THE FIELD BOTANIST"
cat_question:  line "   HOW IS MILO DOING"
pier_question: line "   CAN WE USE THE EAST PIER"
read_hint:     line "   A  OPEN AN AUTHORED LETTER"
relay_hint:    line "   A  RUN RELAY    B  PAUSE"
meter:         line "   LOG   ---------------"
delivered:     line "   RELAY FILED   120 OF 120"
paper:         line "   FROM THE LETTER BOX"
choose_hint:   line "   UP-DOWN MAIL  LEFT-RIGHT Q"
buttons:       line "   SEL MODE   ST STEP   L UNDO"
letters:
    line "   MILO TOOK THE TOP STAIR"
    line "   AND WOULD NOT COME DOWN"
    line "   I HAD TO CARRY THE LAMP"
    line "   AND THE CAT ALL THE WAY"
    line "   THE EAST PIER IS OPEN"
    line "   LOOK FOR MY SECOND LIGHT"
    line "   THE FIRST ONE IS THE MOON"
    line "   CAUGHT IN THE WINDOW"
    line "   MILO MISSED HIS BREAKFAST"
    line "   BUT NOT MINE"
    line "   HE LEFT THE TOAST AND"
    line "   TOOK BOTH MY SARDINES"
    line "   THE EAST PIER IS OPEN"
    line "   I LEFT A POT ON THE RAIL"
    line "   BRING TWO SPOONS AND"
    line "   I WILL BRING THE BREAD"
    line "   MILO HAS PLANTED A GARDEN"
    line "   IN MY TRAY OF WET CLAY"
    line "   FOUR LITTLE PAW PRINTS"
    line "   IN EVERY ROW"
    line "   THE EAST PIER IS OPEN"
    line "   THERE IS A FERN GROWING"
    line "   BETWEEN TWO OLD PLANKS"
    line "   MIND THE LITTLE LEAVES"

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
    cpx #$0300
    bne @clr
    sep #$20
    .a8

.ifdef FERRY_EXHIROM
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

    jsr load_rom_anchor
    jsr update_crcs
    jsr load_sram_two_copy

    ; Night blue, letter cream and candle amber
    stz CGADD
    lda #$c5
    sta CGDATA
    lda #$28
    sta CGDATA
    lda #$bd
    sta CGDATA
    lda #$77
    sta CGDATA
    lda #$fe
    sta CGDATA
    lda #$1e
    sta CGDATA
    lda #$bd
    sta CGDATA
    lda #$77
    sta CGDATA
    ; Pal 1 (candle amber highlight)
    lda #$83
    sta CGDATA
    lda #$10
    sta CGDATA
    lda #$fe
    sta CGDATA
    lda #$1e
    sta CGDATA
    lda #$bd
    sta CGDATA
    lda #$77
    sta CGDATA
    lda #$fe
    sta CGDATA
    lda #$1e
    sta CGDATA

    ; Palette 2 adds the two sea shades for the harbor strip.
    lda #9
    sta CGADD
    lda #$e7
    sta CGDATA
    lda #$41
    sta CGDATA
    lda #$70
    sta CGDATA
    lda #$62
    sta CGDATA
    lda #$5e
    sta CGDATA
    lda #$33
    sta CGDATA

    ; DMA 242 2bpp tiles ($0F20 bytes) into the first VRAM page.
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
    lda #$0f
    sta $4306
    lda #$01
    sta MDMAEN

    lda #$09
    sta BGMODE
    lda #$10
    sta BG3SC
    stz BG34NBA
    stz BG3HOFS
    stz BG3HOFS
    stz BG3VOFS
    stz BG3VOFS
    lda #$04
    sta TM
    rep #$20
    .a16
    stz z:DP_LAST_PAD
    sep #$20
    .a8
    ; Seed initial undo ring slot with booted anchor/resumed state
    jsr push_wram_snapshot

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
    lda a:W_RUNNING
    beq @idle
    lda z:DP_EDGE+1
    bmi @pause               ; B is bit 15
    jmp @b_st
@pause:
    stz a:W_RUNNING
    jsr update_crcs
    jmp @main_loop
@idle:
    rep #$20
    .a16
    lda z:DP_EDGE
    bne @has_btn
    sep #$20
    .a8
    jmp @main_loop

@has_btn:
    .a16
    bit #$0300
    beq @not_topic
    sep #$20
    .a8
    lda a:W_SLIP_LEDGER+8
    eor #1
    sta a:W_SLIP_LEDGER+8
    jmp @new_draft
@not_topic:
    .a16
    bit #$2000              ; SELECT: toggle MODEL OFF/ON
    bne @b_sel
    bit #$0800              ; UP: previous correspondent
    bne @b_up
    bit #$0400              ; DOWN: next correspondent
    bne @b_dn
    bit #$0020              ; L: undo WRAM snapshot
    bne @b_l
    bit #$1000              ; START: advance 16-token checkpoint batch
    beq @not_start
    jmp @b_st
@not_start:
    bit #$0080              ; A: finish authored letter or all remaining tokens to 120
    beq @unused
    jmp @b_a
@unused:
    sep #$20
    .a8
    jmp @main_loop

@b_sel:
    sep #$20
    .a8
    lda a:W_MODEL_ON
    eor #1
    sta a:W_MODEL_ON
    stz a:W_AUTH_READY
    stz a:W_LETTER_DONE
    lda a:W_TOK_DONE
    cmp #TARGET_TOKS
    bne @sel_draw
    inc a:W_LETTER_DONE
@sel_draw:
    jsr refresh_hud
    jmp @main_loop

@b_up:
    sep #$20
    .a8
    lda a:W_CORR_ID
    bne @u_dec
    lda #3
@u_dec:
    dec a
    bra @c_ok

@b_dn:
    sep #$20
    .a8
    lda a:W_CORR_ID
    inc a
    cmp #3
    bcc @c_ok
    lda #0
@c_ok:
    sta a:W_CORR_ID
@new_draft:
    stz a:W_TOK_DONE
    jsr clear_unused_ids
    stz a:W_LETTER_DONE
    stz a:W_AUTH_READY
    stz a:W_SNAP_HEAD
    stz a:W_SNAP_COUNT
    jsr load_rom_anchor
    jsr push_wram_snapshot
    jsr update_crcs
    jsr refresh_hud
    jmp @main_loop

@b_l:
    sep #$20
    .a8
    jsr undo_wram_snapshot
    jsr update_crcs
    jsr refresh_hud
    jmp @main_loop

@b_st:
    sep #$20
    .a8
    lda #1
    sta a:W_MODEL_ON
    stz a:W_AUTH_READY
    stz a:W_LETTER_DONE
    lda #16
    sta z:DP_STEP_REM
@b16_lp:
    lda a:W_TOK_DONE
    cmp #TARGET_TOKS
    bcs @b16_done
    jsr step_one_token
    dec z:DP_STEP_REM
    bne @b16_lp
@b16_done:
    lda a:W_TOK_DONE
    cmp #TARGET_TOKS
    bcc @more
    stz a:W_RUNNING
    lda #1
    sta a:W_LETTER_DONE
@more:
    ; Each checkpoint has its own CRC. Refresh the two inspection CRCs
    ; when control returns to the player, including a B pause.
    lda a:W_RUNNING
    bne @progress
    jsr update_crcs
@progress:
    jsr refresh_hud
    jmp @main_loop

@b_a:
    sep #$20
    .a8
    lda a:W_MODEL_ON
    bne @run_all
    ; MODEL OFF: authored letter ready immediately!
    lda #1
    sta a:W_AUTH_READY
    sta a:W_LETTER_DONE
    jsr refresh_hud
    jmp @main_loop

@run_all:
    lda #1
    sta a:W_RUNNING
    jmp @b_st
.endproc

.segment "HEADER"
.ifdef FERRY_EXHIROM
    .byte "MORNING FERRY 6M EX  "
    .byte $35, $02, $0d, $05, $01, $00, $00
.else
    .byte "MORNING FERRY 4M HI  "
    .byte $31, $02, $0c, $05, $01, $00, $00
.endif
    .word 0, 0

.segment "VECTORS"
    .word 0, 0, rti_stub, rti_stub, rti_stub, nmi_handler, 0, rti_stub
    .word 0, 0, rti_stub, 0, rti_stub, nmi_handler, reset, rti_stub

.ifdef FERRY_EXHIROM
.segment "FASTHEADER"
    .byte "MORNING FERRY 6M EX  "
    .byte $35, $02, $0d, $05, $01, $00, $00
    .word 0, 0

.segment "FASTVECTORS"
    .word 0, 0, rti_stub, rti_stub, rti_stub, nmi_handler, 0, rti_stub
    .word 0, 0, rti_stub, 0, rti_stub, nmi_handler, reset, rti_stub
.endif
