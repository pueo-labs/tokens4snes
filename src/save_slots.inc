; Unified versioned save slots (T4S Slot v1, #82) for persistent SNES cartridges.
; Two-copy journaled SRAM layout (4,096 B per page on an 8 KiB LoROM board at $70:0000):
;   Page 0: $70:0000..$70:0FFF
;   Page 1: $70:1000..$70:1FFF
;
; Stack invariant: SS_ACTIVE occupies WRAM $1000..$1FFF (4 KiB), so callers MUST
; initialize the 65816 stack pointer SP <= $0FFF (for example ldx #$0fff / txs).
;
; Page format:
;   +0..+3  : "T4SS" commit magic (zeroed FIRST before write, written LAST on commit)
;   +4      : format_version (u8 = 1)
;   +5      : slot_count (u8, 1..=16)
;   +6..+7  : generation (u16 LE, wraps $FFFF -> $0000)
;   +8..+9  : used_bytes (u16 LE, 21..=4094)
;   +10..   : slot_count packed slot records:
;               +0..+1 : "SL" slot magic
;               +2     : item_type (1=PictureRecipe, 2=SongRecipe, 3=TextTokens, 4=IdeaPitch)
;               +3     : slot_version (u8 = 1)
;               +4..+5 : model_version (u16 LE)
;               +6..+7 : payload_len (u16 LE, 1..=512)
;               +8..   : payload[payload_len]
;               +end   : slot_crc16 (u16 LE, CRC-16 CCITT init $FFFF over slot[0..8+payload_len])
;   +used   : page_crc16 (u16 LE, CRC-16 CCITT init $FFFF over page[4..used_bytes])
;
; Mode-7 safe: zero writes to $211B-$2120 or $4202/$4203.
; Caller expects direct page $0000, bank 0 DBR, A8, I16 on entry and exit.

T4SS_SRAM_BASE   = $700000
T4SS_SRAM_P1     = $701000
T4SS_PAGE_BYTES  = 4096
T4SS_HDR_BYTES   = 10
T4SS_MAX_USED    = T4SS_PAGE_BYTES - 2
T4SS_MAX_SLOTS   = 16
T4SS_MAX_PAYLOAD = 512

; Direct-page scratch ($40..$5F)
SS_PAGE          = $40      ; u16: current SRAM page offset ($0000 or $1000)
SS_ACTIVE_PAGE   = $42      ; u16: $0000, $1000, or $FFFF if empty
SS_GEN           = $44      ; u16: active generation
SS_COUNT         = $46      ; u8 : active slot count
SS_USED          = $48      ; u16: active used_bytes
SS_CRC           = $4a      ; u16: CRC-16 CCITT accumulator
SS_PTR           = $4c      ; u16: start/walk cursor inside SS_WORK
SS_END           = $4e      ; u16: exclusive end cursor inside SS_WORK
SS_REM           = $50      ; u8 : remaining slot count in validator
SS_LEN           = $52      ; u16: slot payload length
SS_TYPE          = $54      ; u8 : slot item_type (1..=4)
SS_MVER          = $56      ; u16: slot model_version
SS_SRC           = $58      ; u16: bank-0 source address for payload
SS_NEW_USED      = $5a      ; u16: new used_bytes during append
SS_VALID_MASK    = $5c      ; u8 : bit 0 = page 0 valid, bit 1 = page 1 valid
SS_PG_USED       = $5e      ; u16: candidate page used_bytes

; WRAM page mirrors ($7E:1000..$7E:2FFF; SS_ACTIVE also visible at $00:1000..$1FFF)
SS_ACTIVE        = $1000    ; 4 KiB canonical active page mirror
SS_WORK          = $7e2000  ; 4 KiB staging/validation buffer in WRAM bank $7E

; Compute CRC-16 CCITT (poly $1021, init $FFFF) over SS_WORK[SS_PTR .. SS_END).
; Entry/Exit: A8, I16. Preserves SS_PTR, SS_END. Result in SS_CRC.
.proc slots_crc16_work
    .a8
    .i16
    rep #$20
    .a16
    lda #$ffff
    sta z:SS_CRC
    ldx z:SS_PTR
@byte:
    cpx z:SS_END
    bcs @done
    lda f:SS_WORK,x
    and #$00ff
    xba
    eor z:SS_CRC
    ldy #8
@bit:
    asl a
    bcc @nobit
    eor #$1021
@nobit:
    dey
    bne @bit
    sta z:SS_CRC
    inx
    bra @byte
@done:
    sep #$20
    .a8
    rts
.endproc

; Validate one SRAM page at T4SS_SRAM_BASE + SS_PAGE into SS_WORK.
; Entry/Exit: A8, I16. Carry set = valid (header + page CRC + every slot CRC ok).
.proc slots_validate_page
    .a8
    .i16
    ldx z:SS_PAGE
    lda f:T4SS_SRAM_BASE,x
    cmp #'T'
    bne @bad_head
    lda f:T4SS_SRAM_BASE+1,x
    cmp #'4'
    bne @bad_head
    lda f:T4SS_SRAM_BASE+2,x
    cmp #'S'
    bne @bad_head
    lda f:T4SS_SRAM_BASE+3,x
    cmp #'S'
    bne @bad_head
    lda f:T4SS_SRAM_BASE+4,x
    cmp #1
    bne @bad_head
    lda f:T4SS_SRAM_BASE+5,x
    beq @bad_head
    cmp #(T4SS_MAX_SLOTS + 1)
    bcs @bad_head
    sta z:SS_REM

    ; Check 21 <= used_bytes <= T4SS_MAX_USED (4094).
    rep #$20
    .a16
    lda f:T4SS_SRAM_BASE+8,x
    cmp #21
    bcc @bad16_head
    cmp #(T4SS_MAX_USED + 1)
    bcs @bad16_head
    sta z:SS_PG_USED
    clc
    adc #2
    sta z:SS_END
    sep #$20
    .a8
    bra @copy_start

@bad16_head:
    sep #$20
    .a8
@bad_head:
    clc
    rts

@copy_start:
    ; Copy used_bytes + 2 bytes from SRAM page (0 or 1) into SS_WORK[0..SS_END).
    ldx #0
    lda z:SS_PAGE+1
    bne @copy_p1
@copy_p0:
    lda f:T4SS_SRAM_BASE,x
    sta f:SS_WORK,x
    inx
    cpx z:SS_END
    bne @copy_p0
    bra @check_pcrc
@copy_p1:
    lda f:T4SS_SRAM_P1,x
    sta f:SS_WORK,x
    inx
    cpx z:SS_END
    bne @copy_p1

@check_pcrc:
    ; Verify page CRC-16 over SS_WORK[4 .. SS_PG_USED).
    rep #$20
    .a16
    lda #4
    sta z:SS_PTR
    lda z:SS_PG_USED
    sta z:SS_END
    sep #$20
    .a8
    jsr slots_crc16_work

    ldx z:SS_PG_USED
    rep #$20
    .a16
    lda f:SS_WORK,x
    cmp z:SS_CRC
    bne @bad16
    sep #$20
    .a8
    bra @walk_init

@bad16:
    sep #$20
    .a8
@bad_jmp:
    clc
    rts

@walk_init:
    rep #$20
    .a16
    lda #T4SS_HDR_BYTES
    sta z:SS_PTR
    sep #$20
    .a8

@slot_loop:
    ; Need at least 10 bytes (8 hdr + 2 crc) remaining before SS_PG_USED.
    rep #$20
    .a16
    lda z:SS_PTR
    clc
    adc #10
    bcs @bad16
    cmp z:SS_PG_USED
    bcc @hdr_ok
    bne @bad16
@hdr_ok:
    ldx z:SS_PTR
    sep #$20
    .a8
    lda f:SS_WORK,x
    cmp #'S'
    bne @bad_jmp
    lda f:SS_WORK+1,x
    cmp #'L'
    bne @bad_jmp
    lda f:SS_WORK+2,x
    beq @bad_jmp
    cmp #5
    bcs @bad_jmp
    lda f:SS_WORK+3,x
    cmp #1
    bne @bad_jmp

    rep #$20
    .a16
    lda f:SS_WORK+6,x
    beq @bad16_tail
    cmp #(T4SS_MAX_PAYLOAD + 1)
    bcs @bad16_tail
    sta z:SS_LEN
    ; SS_END = SS_PTR + 8 + SS_LEN; require SS_END + 2 <= SS_PG_USED.
    lda z:SS_PTR
    clc
    adc #8
    bcs @bad16_tail
    clc
    adc z:SS_LEN
    bcs @bad16_tail
    sta z:SS_END
    clc
    adc #2
    bcs @bad16_tail
    cmp z:SS_PG_USED
    bcc @fit_ok
    bne @bad16_tail
@fit_ok:
    sep #$20
    .a8
    jsr slots_crc16_work
    ldx z:SS_END
    rep #$20
    .a16
    lda f:SS_WORK,x
    cmp z:SS_CRC
    bne @bad16_tail
    ; Advance SS_PTR = SS_END + 2.
    lda z:SS_END
    clc
    adc #2
    sta z:SS_PTR
    sep #$20
    .a8
    dec z:SS_REM
    beq @check_exact
    jmp @slot_loop

@check_exact:
    rep #$20
    .a16
    lda z:SS_PTR
    cmp z:SS_PG_USED
    bne @bad16_tail
    sep #$20
    .a8
    sec
    rts
@bad16_tail:
    sep #$20
    .a8
    clc
    rts
.endproc

; Copy validated SS_WORK into SS_ACTIVE and update active metadata.
; Entry/Exit: A8, I16.
.proc slots_accept_work
    .a8
    .i16
    rep #$20
    .a16
    lda z:SS_PAGE
    sta z:SS_ACTIVE_PAGE
    lda f:SS_WORK+6
    sta z:SS_GEN
    lda f:SS_WORK+8
    sta z:SS_USED
    clc
    adc #2
    sta z:SS_END
    sep #$20
    .a8
    lda f:SS_WORK+5
    sta z:SS_COUNT
    ldx #0
@copy:
    lda f:SS_WORK,x
    sta a:SS_ACTIVE,x
    inx
    cpx z:SS_END
    bne @copy
    rts
.endproc

; Initialize journal state from SRAM at cold boot.
; Reads both pages with asymmetric rollover tie-break (pg0.gen + 1 == pg1.gen).
; Entry/Exit: A8, I16.
.proc slots_init
    .a8
    .i16
    rep #$20
    .a16
    lda #$ffff
    sta z:SS_ACTIVE_PAGE
    stz z:SS_GEN
    lda #T4SS_HDR_BYTES
    sta z:SS_USED
    sep #$20
    .a8
    stz z:SS_COUNT
    stz z:SS_VALID_MASK

    ldx #0
@clr:
    stz a:SS_ACTIVE,x
    inx
    cpx #T4SS_PAGE_BYTES
    bne @clr

    ; Probe Page 0 ($0000).
    ldx #0
    stx z:SS_PAGE
    jsr slots_validate_page
    bcc @try_p1
    lda z:SS_VALID_MASK
    ora #1
    sta z:SS_VALID_MASK
    jsr slots_accept_work

@try_p1:
    ; Probe Page 1 ($1000).
    ldx #T4SS_PAGE_BYTES
    stx z:SS_PAGE
    jsr slots_validate_page
    bcc @done
    lda z:SS_VALID_MASK
    ora #2
    sta z:SS_VALID_MASK

    ; Accept Page 1 if Page 0 was invalid OR pg0.gen + 1 == pg1.gen (16-bit wrap).
    rep #$20
    .a16
    lda z:SS_ACTIVE_PAGE
    cmp #$ffff
    beq @take_p1
    lda z:SS_GEN
    inc a
    cmp f:SS_WORK+6
    bne @keep_p0
@take_p1:
    sep #$20
    .a8
    jsr slots_accept_work
    rts
@keep_p0:
    sep #$20
    .a8
@done:
    rts
.endproc

; Append one slot (SS_TYPE, SS_MVER, SS_LEN, SS_SRC) and commit atomically
; to the inactive SRAM page. Entry/Exit: A8, I16. Carry set = committed.
.proc slots_append_and_commit
    .a8
    .i16
    ; Bounds check count, type, length, and remaining page space.
    lda z:SS_COUNT
    cmp #T4SS_MAX_SLOTS
    bcs @fail_jmp
    lda z:SS_TYPE
    beq @fail_jmp
    cmp #5
    bcs @fail_jmp

    rep #$20
    .a16
    lda z:SS_LEN
    beq @fail16
    cmp #(T4SS_MAX_PAYLOAD + 1)
    bcs @fail16
    lda z:SS_USED
    clc
    adc #10
    bcs @fail16
    clc
    adc z:SS_LEN
    bcs @fail16
    cmp #(T4SS_MAX_USED + 1)
    bcs @fail16
    sta z:SS_NEW_USED
    sep #$20
    .a8
    bra @stage

@fail16:
    sep #$20
    .a8
@fail_jmp:
    clc
    rts

@stage:
    ; Copy current SS_ACTIVE[0..SS_USED) into SS_WORK.
    ldx #0
@cp_act:
    cpx z:SS_USED
    bcs @wr_slot_hdr
    lda a:SS_ACTIVE,x
    sta f:SS_WORK,x
    inx
    bra @cp_act

@wr_slot_hdr:
    ldx z:SS_USED
    lda #'S'
    sta f:SS_WORK,x
    lda #'L'
    sta f:SS_WORK+1,x
    lda z:SS_TYPE
    sta f:SS_WORK+2,x
    lda #1
    sta f:SS_WORK+3,x
    rep #$20
    .a16
    lda z:SS_MVER
    sta f:SS_WORK+4,x
    lda z:SS_LEN
    sta f:SS_WORK+6,x
    sep #$20
    .a8

    ; Copy payload from bank 0 (SS_SRC) into SS_WORK[SS_USED + 8 ..].
    rep #$20
    .a16
    lda z:SS_USED
    clc
    adc #8
    tax                     ; X = dest offset in SS_WORK
    sep #$20
    .a8
    ldy #0
@cp_pay:
    cpy z:SS_LEN
    bcs @slot_crc
    lda (SS_SRC),y
    sta f:SS_WORK,x
    inx
    iny
    bra @cp_pay

@slot_crc:
    ; Compute slot CRC over SS_WORK[SS_USED .. SS_USED + 8 + SS_LEN).
    stx z:SS_END
    rep #$20
    .a16
    lda z:SS_USED
    sta z:SS_PTR
    sep #$20
    .a8
    jsr slots_crc16_work
    ldx z:SS_END
    rep #$20
    .a16
    lda z:SS_CRC
    sta f:SS_WORK,x

    ; Fill page header in SS_WORK.
    lda z:SS_GEN
    inc a
    sta f:SS_WORK+6
    lda z:SS_NEW_USED
    sta f:SS_WORK+8
    sep #$20
    .a8
    lda #'T'
    sta f:SS_WORK
    lda #'4'
    sta f:SS_WORK+1
    lda #'S'
    sta f:SS_WORK+2
    lda #'S'
    sta f:SS_WORK+3
    lda #1
    sta f:SS_WORK+4
    lda z:SS_COUNT
    inc a
    sta f:SS_WORK+5

    ; Compute page CRC over SS_WORK[4 .. SS_NEW_USED) and store at SS_NEW_USED.
    rep #$20
    .a16
    lda #4
    sta z:SS_PTR
    lda z:SS_NEW_USED
    sta z:SS_END
    sep #$20
    .a8
    jsr slots_crc16_work
    ldx z:SS_NEW_USED
    rep #$20
    .a16
    lda z:SS_CRC
    sta f:SS_WORK,x

    ; Select inactive target SRAM page: Page 1 if Page 0 active, else Page 0.
    lda z:SS_ACTIVE_PAGE
    bne @tgt_p0
    lda #T4SS_PAGE_BYTES
    bra @set_tgt
@tgt_p0:
    lda #0
@set_tgt:
    sta z:SS_PAGE
    lda z:SS_NEW_USED
    clc
    adc #2
    sta z:SS_END
    sep #$20
    .a8

    ; --- Atomic torn-write-safe SRAM commit ---
    ; Step 1: Invalidate target page magic FIRST ($00,$00,$00,$00).
    ldx z:SS_PAGE
    lda #0
    sta f:T4SS_SRAM_BASE,x
    sta f:T4SS_SRAM_BASE+1,x
    sta f:T4SS_SRAM_BASE+2,x
    sta f:T4SS_SRAM_BASE+3,x

    ; Step 2: Write page body + trailing page CRC (offsets 4 .. SS_NEW_USED + 2).
    ldx #4
    lda z:SS_PAGE+1
    bne @wr_body_p1
@wr_body_p0:
    cpx z:SS_END
    bcs @wr_magic
    lda f:SS_WORK,x
    sta f:T4SS_SRAM_BASE,x
    inx
    bra @wr_body_p0
@wr_body_p1:
    cpx z:SS_END
    bcs @wr_magic
    lda f:SS_WORK,x
    sta f:T4SS_SRAM_P1,x
    inx
    bra @wr_body_p1

@wr_magic:
    ; Step 3: Commit 4-byte magic "T4SS" LAST (byte +3 'S' is the atomic commit point).
    ldx z:SS_PAGE
    lda #'T'
    sta f:T4SS_SRAM_BASE,x
    lda #'4'
    sta f:T4SS_SRAM_BASE+1,x
    lda #'S'
    sta f:T4SS_SRAM_BASE+2,x
    lda #'S'
    sta f:T4SS_SRAM_BASE+3,x

    ; Mirror committed page into SS_ACTIVE and update state.
    jsr slots_accept_work
    sec
    rts
.endproc
