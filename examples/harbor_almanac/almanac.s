; Harbor Almanac & Three-Thread T4S Chat (#157, #205).
; Original 65816 assembly. Builds cleanly on BOTH:
;   - 4 MiB FastROM HiROM ($31, cfg/hirom4m.cfg): cold archive sig at $C3:0000
;   - 6 MiB FastROM ExHiROM ($35, D24, cfg/exhirom6m.cfg, -D ALMANAC_EXHIROM):
;     hot code/font/cards in lower FastROM ($80/$C1/$C2), cold library at $41:0000.
;
; Aesthetic: period Harbor Almanac desk (Mode 1 BG3):
;   Field = deep baize green ($09A3), Ink = cream paper ($77BD),
;   Highlight = lamp brass ($1EFE). Mode-7 safe (zero $211B-$2120 / $4202/$4203 writes).
;
; Three independent conversation threads ($0400, $0440, $0480; 64 B each):
;   Thread 0: RUNE #1 (general assistant, opens active)
;   Thread 1: MARA    (character chat, same tool/card truth)
;   Thread 2: RUNE #2 (independent second history with same speaker Rune)
; Controls (pad only):
;   UP / DOWN : Cycle slip preset (0..10) into active thread's draft & caret
;   START     : Send active thread's draft (CALC / CARD / NOTE / TRAY / stage confirm)
;   A         : Confirm staged note save, correction, explicit share, or thread clear
;   B         : Cancel staged confirm or backspace caret by 1 (preserves calc & note)
;   L         : Switch active conversation thread (0 -> 1 -> 2 -> 0)
;   X         : Stage CLEAR_THREAD confirmation for active thread only
;   SELECT    : Toggle MODEL OFF (default 0) / MODEL ON (1)
;   R         : Commit CRC-16 battery SRAM checkpoint ($B0:6000)

.p816
.smart
.include "hw.inc"
.include "ppu_init.inc"

RDNMI         = $4210
HVBJOY        = $4212
JOY1L         = $4218
MDMAEN        = $420b

FONT_BANK     = $c1          ; $C1:0000 = 50 2bpp glyphs (800 B)
CARD_TBL_BASE = $c20010      ; 128 x 32 B #146 ROM fact cards: [subj_h(u16), val_h(u16), 28B cite]
SRAM_SAVE     = $b06000      ; 256-byte CRC-16 protected 3-thread + tray checkpoint

; Direct page ($20..$4F, D=$0000)
DP_LAST_PAD   = $20 ; u16
DP_EDGE       = $22 ; u16
DP_TMP0       = $24 ; u16
DP_TMP1       = $26 ; u16
DP_PAL_ATTR   = $28 ; u16
DP_CRC        = $2a ; u16
DP_TH_OFF     = $2c ; u16 active thread offset (W_ACTIVE_TH * 64)
DP_SRC_OFF    = $2e ; u16
DP_DST_OFF    = $30 ; u16

; WRAM state ($0200..$05FF; verified by almanac-check)
W_CANARY      = $01b0 ; u16 = $AC35
W_READY       = $0200 ; u8  = 1 when booted
W_BOARD_KIND  = $0201 ; u8  = 4 (HiROM 4M) or 6 (ExHiROM 6M)
W_COLD_SIG    = $0202 ; u16 = $4841 ("HA") read from cold bank
W_ACTIVE_TH   = $0204 ; u8  = active thread 0..2
W_MODEL_ON    = $0205 ; u8  = 0 (MODEL OFF default) or 1
W_SRAM_OK     = $0206 ; u8  = 1 if cold boot restored valid CRC SRAM
W_SAVES_CNT   = $0207 ; u8
W_SHARES_CNT  = $0208 ; u8  = explicit note shares confirmed
W_CLEARS_CNT  = $0209 ; u8  = confirmed thread clears
W_CANCELS_CNT = $020a ; u8  = B cancels/edits
W_HUD_DIRTY   = $020b ; u8
W_NMI_CNT     = $020c ; u16
W_SRAM_CRC    = $020e ; u16

; 3 independent threads x 64 B ($0400..$04BF):
;   +00 speaker_id (0=RUNE, 1=MARA)
;   +01 draft_id   (0..10)
;   +02 draft_dirty (0/1)
;   +03 caret      (0..16)
;   +04 calc_valid (0/1)
;   +05 last_src   (0=NONE, 1=CALC, 2=CARD, 3=NOTE, 4=MEMO, 5=ASK_CLARIFY, 6=REFUSE_OOS, 7=CANCEL)
;   +06..+07 calc_val (u16)
;   +08..+09 calc_rem (u16)
;   +0A note_valid (0/1)
;   +0B note_val_id (0=none, 1=MISO, 2=MILO, 3=KAI)
;   +0C last_card_id (0..127 or $FF)
;   +0D last_checked (0/1)
;   +0E turns (u8)
;   +0F pending_confirm (0=none, 1=MISO, 2=MILO, 3=KAI, 4=SHARE_R2, 5=CLEAR)
;   +10..+1F draft_text[16]
;   +20..+2F reply_text[16]
;   +30..+31 tray_job_id (u16)
;   +32 tray_pending (u8)
W_THREADS     = $0400
W_SRAM_BUF    = $0500 ; 256 B SRAM staging buffer
W_BG3_MAP     = $1000 ; 2 KiB BG3 tilemap mirror

CANARY_VAL    = $ac35
GOLD_CARD_ID  = 78    ; #146 card 78 = GOLD ATOMIC_NUM 79
TRAY_JOB_ID   = $1701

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
.ifdef ALMANAC_EXHIROM
    jml f:fast_entry
.else
    jml f:fast_entry + $800000
.endif
.endproc

marker_str:
    .byte "TOKENS4SNES-HARBOR-ALMANAC",0

.ifdef ALMANAC_EXHIROM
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

; Compute active thread offset = W_ACTIVE_TH * 64 into DP_TH_OFF and X.
.proc active_th_x
    .a8
    .i16
    lda a:W_ACTIVE_TH
    rep #$20
    .a16
    and #$00ff
    asl
    asl
    asl
    asl
    asl
    asl
    sta z:DP_TH_OFF
    tax
    sep #$20
    .a8
    rts
.endproc

; Initialize one thread at WRAM offset X (0, 64, or 128) with speaker_id in A.
.proc init_thread_at
    .a8
    .i16
    pha
    ldy #64
    phx
@z:
    stz a:W_THREADS,x
    inx
    dey
    bne @z
    plx
    pla
    sta a:W_THREADS+$00,x   ; speaker_id
    lda #$ff
    sta a:W_THREADS+$0c,x   ; last_card_id = none
    ; Load initial slip 0 ("SIX TIMES NINE  ") into draft_text
    phx
    txy
    ldx #0
@cp0:
    lda f:slip_table,x
    sta a:W_THREADS+$10,y
    inx
    iny
    cpx #16
    bne @cp0
    plx
    lda #14
    sta a:W_THREADS+$03,x   ; caret = 14
    rts
.endproc

; Load slip_id (0..10) into active thread's draft_text[16] & caret!
.proc load_slip_into_draft
    .a8
    .i16
    jsr active_th_x         ; X = thread offset
    lda a:W_THREADS+$01,x   ; draft_id
    rep #$20
    .a16
    and #$00ff
    asl
    asl
    asl
    asl
    sta z:DP_SRC_OFF        ; slip_id * 16
    txa
    clc
    adc #$10
    sta z:DP_DST_OFF
    sep #$20
    .a8

    ldy #16
@cp:
    ldx z:DP_SRC_OFF
    lda f:slip_table,x
    ldx z:DP_DST_OFF
    sta a:W_THREADS,x
    inc z:DP_SRC_OFF
    inc z:DP_DST_OFF
    dey
    bne @cp

    jsr active_th_x
    lda #1
    sta a:W_THREADS+$02,x   ; draft_dirty = 1
    lda #14
    sta a:W_THREADS+$03,x   ; caret = 14
    rts
.endproc

; Save all 3 threads + metadata to battery SRAM ($B0:6000, 256 B with CRC-16).
.proc save_sram
    .a8
    .i16
    ldx #0
@z:
    stz a:W_SRAM_BUF,x
    inx
    cpx #256
    bne @z
    lda #$48                ; 'H'
    sta a:W_SRAM_BUF+0
    lda #$41                ; 'A'
    sta a:W_SRAM_BUF+1
    lda #$30                ; '0'
    sta a:W_SRAM_BUF+2
    lda #$31                ; '1'
    sta a:W_SRAM_BUF+3
    lda a:W_ACTIVE_TH
    sta a:W_SRAM_BUF+4
    lda a:W_MODEL_ON
    sta a:W_SRAM_BUF+5
    lda a:W_SHARES_CNT
    sta a:W_SRAM_BUF+6
    lda a:W_CLEARS_CNT
    sta a:W_SRAM_BUF+7
    ldx #0
@cp_t:
    lda a:W_THREADS,x
    sta a:W_SRAM_BUF+16,x
    inx
    cpx #192
    bne @cp_t

    ldx #W_SRAM_BUF
    ldy #254
    jsr crc16_wram
    rep #$20
    .a16
    lda z:DP_CRC
    sta a:W_SRAM_BUF+254
    sta a:W_SRAM_CRC
    sep #$20
    .a8
    ldx #0
@wr:
    lda a:W_SRAM_BUF,x
    sta f:SRAM_SAVE,x
    inx
    cpx #256
    bne @wr
    inc a:W_SAVES_CNT
    rts
.endproc

.proc load_sram
    .a8
    .i16
    ldx #0
@rd:
    lda f:SRAM_SAVE,x
    sta a:W_SRAM_BUF,x
    inx
    cpx #256
    bne @rd
    lda a:W_SRAM_BUF+0
    cmp #$48
    bne @bad
    lda a:W_SRAM_BUF+1
    cmp #$41
    bne @bad
    lda a:W_SRAM_BUF+2
    cmp #$30
    bne @bad
    lda a:W_SRAM_BUF+3
    cmp #$31
    bne @bad
    ldx #W_SRAM_BUF
    ldy #254
    jsr crc16_wram
    rep #$20
    .a16
    lda z:DP_CRC
    cmp a:W_SRAM_BUF+254
    bne @bad_a16
    sta a:W_SRAM_CRC
    sep #$20
    .a8
    lda a:W_SRAM_BUF+4
    cmp #3
    bcs @bad
    sta a:W_ACTIVE_TH
    lda a:W_SRAM_BUF+5
    and #1
    sta a:W_MODEL_ON
    lda a:W_SRAM_BUF+6
    sta a:W_SHARES_CNT
    lda a:W_SRAM_BUF+7
    sta a:W_CLEARS_CNT
    ldx #0
@cp_t:
    lda a:W_SRAM_BUF+16,x
    sta a:W_THREADS,x
    inx
    cpx #192
    bne @cp_t
    lda #1
    sta a:W_SRAM_OK
    rts
@bad_a16:
    sep #$20
    .a8
@bad:
    stz a:W_SRAM_OK
    rts
.endproc

; START button: execute active thread's slip (draft_id 0..10) natively on 65816!
.proc handle_send
    .a8
    .i16
    jsr active_th_x         ; X = thread offset
    lda a:W_THREADS+$01,x   ; draft_id
    bne @n0
    jmp @s0_six_nine
@n0:
    cmp #1
    bne @n1
    jmp @s1_double
@n1:
    cmp #2
    bne @n2
    jmp @s2_half7
@n2:
    cmp #3
    bne @n3
    jmp @s3_miso
@n3:
    cmp #4
    bne @n4
    jmp @s4_milo
@n4:
    cmp #5
    bne @n5
    jmp @s5_ask_cat
@n5:
    cmp #6
    bne @n6
    jmp @s6_share
@n6:
    cmp #7
    bne @n7
    jmp @s7_kai
@n7:
    cmp #8
    bne @n8
    jmp @s8_gold
@n8:
    cmp #9
    bne @n9
    jmp @s9_atlantis
@n9:
    jmp @s10_tray

@s0_six_nine:
    ; Pure 65816 shift-add multiply: 6 * 9 = 54 (Mode-7 safe!)
    rep #$20
    .a16
    lda #6
    asl                     ; 12
    asl                     ; 24
    asl                     ; 48
    clc
    adc #6                  ; 54!
    sta a:W_THREADS+$06,x
    stz a:W_THREADS+$08,x
    sep #$20
    .a8
    lda #1
    sta a:W_THREADS+$04,x   ; calc_valid = 1
    sta a:W_THREADS+$05,x   ; last_src = 1 (CALC)
    inc a:W_THREADS+$0e,x
    rts

@s1_double:
    ; DOUBLE THAT: fail-closed ASK_CLARIFY if this thread has no calc_valid yet!
    lda a:W_THREADS+$04,x
    bne @has_num
    lda #5                  ; ASK_CLARIFY ("WHICH NUMBER?")
    sta a:W_THREADS+$05,x
    inc a:W_THREADS+$0e,x
    rts
@has_num:
    rep #$20
    .a16
    lda a:W_THREADS+$06,x
    asl a                   ; * 2!
    sta a:W_THREADS+$06,x
    stz a:W_THREADS+$08,x
    sep #$20
    .a8
    lda #1
    sta a:W_THREADS+$05,x   ; CALC
    inc a:W_THREADS+$0e,x
    rts

@s2_half7:
    ; HALF OF SEVEN: integer 7 / 2 -> quotient 3, remainder 1 (Mode-7 safe!)
    rep #$20
    .a16
    lda #7
    lsr a                   ; 3, carry = 1!
    sta a:W_THREADS+$06,x
    lda #0
    adc #0                  ; 1!
    sta a:W_THREADS+$08,x
    sep #$20
    .a8
    lda #1
    sta a:W_THREADS+$04,x
    sta a:W_THREADS+$05,x   ; CALC
    inc a:W_THREADS+$0e,x
    rts

@s3_miso:
    ; Stage ConfirmPersist SAVE MISO (requires explicit A button!)
    lda #1
    sta a:W_THREADS+$0f,x
    rts

@s4_milo:
    ; Stage ConfirmPersist SAVE MILO
    lda #2
    sta a:W_THREADS+$0f,x
    rts

@s5_ask_cat:
    ; Read ONLY this thread's confirmed note (zero cross-thread leakage!)
    lda a:W_THREADS+$0a,x
    bne @has_note
    lda #5                  ; ASK_CLARIFY (no note in this thread!)
    sta a:W_THREADS+$05,x
    inc a:W_THREADS+$0e,x
    rts
@has_note:
    lda #3                  ; SRC = NOTE
    sta a:W_THREADS+$05,x
    inc a:W_THREADS+$0e,x
    rts

@s6_share:
    ; Stage explicit share snapshot to Thread 2 (RUNE #2), requires A confirm!
    lda #4
    sta a:W_THREADS+$0f,x
    rts

@s7_kai:
    ; Stage private note update to KAI
    lda #3
    sta a:W_THREADS+$0f,x
    rts

@s8_gold:
    ; Native 65816 #146 ROM Fact Card Guard lookup for GOLD (card 78 = 79)!
    ; CARD_TBL_BASE + 78 * 32 = $C2:0010 + $09C0 = $C2:09D0
    phx
    ldx #(GOLD_CARD_ID * 32)
    rep #$20
    .a16
    lda f:CARD_TBL_BASE+0,x ; subj_hash
    sta z:DP_TMP0
    lda f:CARD_TBL_BASE+2,x ; val_hash
    sta z:DP_TMP1
    sep #$20
    .a8
    plx
    ; Verify against expected hashes packed at $C2:0008..$C2:000B!
    rep #$20
    .a16
    lda f:$c20008
    cmp z:DP_TMP0
    bne @card_fail
    lda f:$c2000a
    cmp z:DP_TMP1
    bne @card_fail
    sep #$20
    .a8
    lda #GOLD_CARD_ID
    sta a:W_THREADS+$0c,x
    lda #1
    sta a:W_THREADS+$0d,x   ; CHECKED = 1!
    lda #2                  ; SRC = CARD_CHECKED
    sta a:W_THREADS+$05,x
    inc a:W_THREADS+$0e,x
    rts
@card_fail:
    sep #$20
    .a8
    stz a:W_THREADS+$0d,x
    lda #6
    sta a:W_THREADS+$05,x
    inc a:W_THREADS+$0e,x
    rts

@s9_atlantis:
    ; Out-of-store refusal ("NOT IN MY CARDS", CHECKED = 0!)
    lda #$ff
    sta a:W_THREADS+$0c,x
    stz a:W_THREADS+$0d,x
    lda #6                  ; SRC = REFUSE_OOS
    sta a:W_THREADS+$05,x
    inc a:W_THREADS+$0e,x
    rts

@s10_tray:
    ; Queue Harbor Almanac tray slip & commit battery SRAM checkpoint!
    rep #$20
    .a16
    lda #TRAY_JOB_ID
    sta a:W_THREADS+$30,x
    sep #$20
    .a8
    lda #1
    sta a:W_THREADS+$32,x   ; tray_pending = 1
    lda #4                  ; SRC = MEMO / TRAY QUEUED
    sta a:W_THREADS+$05,x
    inc a:W_THREADS+$0e,x
    jsr save_sram
    rts
.endproc

; A button: confirm staged pending_confirm (1=MISO, 2=MILO, 3=KAI, 4=SHARE->R2, 5=CLEAR)!
.proc handle_confirm
    .a8
    .i16
    jsr active_th_x
    lda a:W_THREADS+$0f,x
    bne @has_pend
    rts
@has_pend:
    stz a:W_THREADS+$0f,x
    cmp #4
    beq @do_share
    cmp #5
    beq @do_clear
    ; 1=MISO, 2=MILO, 3=KAI: write ONLY to active thread's note!
    sta a:W_THREADS+$0b,x
    lda #1
    sta a:W_THREADS+$0a,x   ; note_valid = 1
    lda #3                  ; SRC = NOTE
    sta a:W_THREADS+$05,x
    inc a:W_THREADS+$0e,x
    rts

@do_share:
    ; Explicitly share a point-in-time snapshot of active thread's note into Thread 2 (offset 128)!
    ; Leaves BOTH threads' calculator state completely untouched!
    lda a:W_THREADS+$0a,x
    beq @sh_done
    lda a:W_THREADS+$0b,x
    sta a:W_THREADS+128+$0b ; Thread 2 note_val_id snapshot
    lda #1
    sta a:W_THREADS+128+$0a ; Thread 2 note_valid = 1
    inc a:W_SHARES_CNT
    lda #3
    sta a:W_THREADS+$05,x
@sh_done:
    rts

@do_clear:
    ; Clear ONLY the active thread (keeping its speaker_id), leaving other threads intact!
    lda a:W_THREADS+$00,x
    jsr init_thread_at
    inc a:W_CLEARS_CNT
    rts
.endproc

; B button: cancel staged confirm OR trim 1 char off caret in active thread!
.proc handle_cancel_or_bs
    .a8
    .i16
    jsr active_th_x
    inc a:W_CANCELS_CNT
    lda a:W_THREADS+$0f,x
    beq @bs_caret
    stz a:W_THREADS+$0f,x
    lda #7                  ; CANCELLED
    sta a:W_THREADS+$05,x
    rts
@bs_caret:
    lda a:W_THREADS+$03,x
    beq @bs_done
    dec a
    sta a:W_THREADS+$03,x
@bs_done:
    rts
.endproc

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
    lda #$2400              ; lamp brass highlight
    sta z:DP_PAL_ATTR
    sep #$20
    .a8
    ldx #0
    ldy #2
    jsr draw_row_32

    rep #$20
    .a16
    lda #$2000              ; cream paper ink
    sta z:DP_PAL_ATTR
    sep #$20
    .a8
    lda a:W_ACTIVE_TH
    beq @th0
    cmp #1
    beq @th1
    ldx #96                 ; RUNE #2
    bra @draw_th
@th0:
    ldx #32                 ; RUNE #1
    bra @draw_th
@th1:
    ldx #64                 ; MARA
@draw_th:
    ldy #8
    jsr draw_row_32

    ldx #128
    ldy #24
    jsr draw_row_32
    lda #1
    sta a:W_HUD_DIRTY
    rts
.endproc

str_table:
    .byte "  HARBOR ALMANAC - SAGA CHAT    "
    .byte "  THREAD 1: RUNE GENERAL DESK   "
    .byte "  THREAD 2: MARA CHARACTER CHAT "
    .byte "  THREAD 3: RUNE SECOND THREAD  "
    .byte "ST:SEND A:OK B:EDIT L:CHAT R:SAV"

slip_table:
    .byte "SIX TIMES NINE  " ; 0
    .byte "DOUBLE THAT     " ; 1
    .byte "HALF OF SEVEN   " ; 2
    .byte "SAVE CAT MISO   " ; 3
    .byte "SAVE CAT MILO   " ; 4
    .byte "WHAT IS MY CAT  " ; 5
    .byte "SHARE NOTE RUNE2" ; 6
    .byte "SAVE CAT KAI    " ; 7
    .byte "GOLD ATOMIC NUM " ; 8
    .byte "ATLANTIS CAPITAL" ; 9
    .byte "QUEUE TRAY SLIP " ; 10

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

.ifdef ALMANAC_EXHIROM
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

    ; Default initialize all 3 threads (Thread 0 = RUNE, Thread 1 = MARA, Thread 2 = RUNE)
    ldx #0
    lda #0
    jsr init_thread_at
    ldx #64
    lda #1
    jsr init_thread_at
    ldx #128
    lda #0
    jsr init_thread_at

    jsr load_sram

    ; Period Harbor Almanac palette: Baize ($09A3), Cream ($77BD), Lamp Brass ($1EFE)
    stz CGADD
    lda #$a3
    sta CGDATA
    lda #$09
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
    ; Pal 1 (lamp brass highlight)
    lda #$a3
    sta CGDATA
    lda #$09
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

    rep #$20
    .a16
    lda z:DP_EDGE
    bne @has_btn
    sep #$20
    .a8
    jmp @main_loop

@has_btn:
    .a16
    ; DOWN ($0400): next slip (0..10)
    bit #$0400
    bne @btn_dn
    ; UP ($0800): prev slip (0..10)
    bit #$0800
    bne @btn_up
    ; START ($1000): send slip
    bit #$1000
    bne @btn_st
    ; A ($0080): confirm staged note/share/clear
    bit #$0080
    bne @btn_a
    ; B ($8000): cancel or backspace caret
    bit #$8000
    bne @btn_b
    ; L ($0020): switch thread 0 -> 1 -> 2 -> 0
    bit #$0020
    bne @btn_l
    ; X ($0040): stage CLEAR_THREAD
    bit #$0040
    bne @btn_x
    ; SELECT ($2000): toggle MODEL OFF/ON
    bit #$2000
    beq @chk_r_btn
    jmp @btn_sel
@chk_r_btn:
    ; R ($0010): save SRAM checkpoint
    bit #$0010
    beq @no_btn
    jmp @btn_r
@no_btn:
    sep #$20
    .a8
    jmp @main_loop

@btn_dn:
    sep #$20
    .a8
    jsr active_th_x
    lda a:W_THREADS+$01,x
    inc a
    cmp #11
    bcc @dn_ok
    lda #0
@dn_ok:
    sta a:W_THREADS+$01,x
    jsr load_slip_into_draft
    jsr refresh_hud
    jmp @main_loop

@btn_up:
    sep #$20
    .a8
    jsr active_th_x
    lda a:W_THREADS+$01,x
    bne @up_dec
    lda #11
@up_dec:
    dec a
    sta a:W_THREADS+$01,x
    jsr load_slip_into_draft
    jsr refresh_hud
    jmp @main_loop

@btn_st:
    sep #$20
    .a8
    jsr handle_send
    jsr refresh_hud
    jmp @main_loop

@btn_a:
    sep #$20
    .a8
    jsr handle_confirm
    jsr refresh_hud
    jmp @main_loop

@btn_b:
    sep #$20
    .a8
    jsr handle_cancel_or_bs
    jsr refresh_hud
    jmp @main_loop

@btn_l:
    sep #$20
    .a8
    lda a:W_ACTIVE_TH
    inc a
    cmp #3
    bcc @l_ok
    lda #0
@l_ok:
    sta a:W_ACTIVE_TH
    jsr refresh_hud
    jmp @main_loop

@btn_x:
    sep #$20
    .a8
    jsr active_th_x
    lda #5                  ; stage CLEAR_THREAD
    sta a:W_THREADS+$0f,x
    jmp @main_loop

@btn_sel:
    sep #$20
    .a8
    lda a:W_MODEL_ON
    eor #1
    sta a:W_MODEL_ON
    jmp @main_loop

@btn_r:
    sep #$20
    .a8
    jsr save_sram
    jmp @main_loop
.endproc

.segment "HEADER"
.ifdef ALMANAC_EXHIROM
    .byte "HARBOR ALMANAC 6M EX "
    .byte $35, $02, $0d, $05, $01, $00, $00
.else
    .byte "HARBOR ALMANAC 4M HI "
    .byte $31, $02, $0c, $05, $01, $00, $00
.endif
    .word 0, 0

.segment "VECTORS"
    .word 0, 0, rti_stub, rti_stub, rti_stub, nmi_handler, 0, rti_stub
    .word 0, 0, rti_stub, 0, rti_stub, nmi_handler, reset, rti_stub

.ifdef ALMANAC_EXHIROM
.segment "FASTHEADER"
    .byte "HARBOR ALMANAC 6M EX "
    .byte $35, $02, $0d, $05, $01, $00, $00
    .word 0, 0

.segment "FASTVECTORS"
    .word 0, 0, rti_stub, rti_stub, rti_stub, nmi_handler, 0, rti_stub
    .word 0, 0, rti_stub, 0, rti_stub, nmi_handler, reset, rti_stub
.endif
