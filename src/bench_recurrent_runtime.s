; Native 65816 Recurrent-State Runtime Bench (#145).
; 32 KiB SlowROM LoROM ($20), 100% Mode-7 safe (zero $211B-$2120 / $4202-$4206 writes).
;
; Exercises five runtime invariants on real 65816 instructions:
;   1. Digest-bound ROM anchor validation (magic "RSTA", version 1, 8-byte model
;      and tokenizer digest prefixes, CRC-16 CCITT): accepts valid anchor, rejects
;      bad model digest, bad tokenizer digest, and 1-bit corrupt CRC.
;   2. 4-slot WRAM word-boundary snapshot ring: pushes 5 states (wraparound) and
;      performs 2 byte-copy undos, matching state #3 bit for bit.
;   3. Two-copy atomic SRAM journal with RFC-1982 u16 epoch wraparound ($FFFF -> $0000)
;      and exhaustive 65-boundary torn-write recovery (cuts 0..=64 bytes across a
;      Page B overwrite over valid Page A; commit word $CAFE written last).
;   4. Untrusted state-snapshot cache gate: accepts matching (digest, seq, CRC)
;      and rejects stale model digest, corrupt CRC, or lagging journal sequence
;      while setting W_NEED_REPLAY = 1.
;   5. Versioned player-owned note store: insert, overwrite (bumping version 1 -> 2),
;      tombstone delete, and survival across a simulated model digest upgrade.

.p816
.smart
.include "hw.inc"
.include "ppu_init.inc"

; Direct page ($20..$4F)
DP_PTR       = $20 ; u16 source/base offset
DP_DST       = $22 ; u16 dest offset
DP_LEN       = $24 ; u16 byte length
DP_CRC       = $26 ; u16 running CRC-16 CCITT
DP_IDX       = $28 ; u16 loop index / case index
DP_TMP0      = $2a ; u16 scratch
DP_TMP1      = $2c ; u16 scratch
DP_A_OK      = $2e ; u16 page A valid flag
DP_B_OK      = $30 ; u16 page B valid flag
DP_A_EPOCH   = $32 ; u16 page A epoch
DP_B_EPOCH   = $34 ; u16 page B epoch
DP_SEL_PAGE  = $36 ; u16 chosen page (0=A, 1=B, $FF=none)
DP_SEL_EPOCH = $38 ; u16 chosen epoch
DP_CUT       = $3a ; u16 torn-write cut length (0..=64)
DP_JSEQ      = $3c ; u16 active journal sequence number
DP_MOD_OFF   = $3e ; u16 offset of active expected 8-byte model digest

; WRAM layout ($0010, $01B0, $0200..$04FF)
W_DONE_CPU        = $0010 ; u8  = 1 when finished (cpu::Cpu exit flag)
W_CANARY          = $01b0 ; u16 = $AC35
W_DONE            = $0200 ; u8  = 1 when finished
W_ANCHOR_MASK     = $0202 ; u8  = bitmask of accepted anchors (expect $01)
W_ANCHOR_CRC      = $0204 ; u16 = CRC-16 of loaded valid anchor state
W_RING_COUNT      = $0206 ; u8  = valid slots remaining after 5 pushes + 2 undos
W_RING_HEAD       = $0207 ; u8  = ring head slot index (0..3)
W_UNDO_CRC        = $0208 ; u16 = CRC-16 of W_CUR_STATE after double undo
W_WRAP_EPOCH      = $020a ; u16 = selected epoch on $FFFF -> $0000 wrap (expect 0)
W_WRAP_PAGE       = $020c ; u8  = selected page on wrap (expect 1 = Page B)
W_CUT_OLD_OK      = $020e ; u16 = cuts 0..=63 recovering Page A epoch 1 (expect 64)
W_CUT_NEW_OK      = $0210 ; u16 = cut 64 recovering Page B epoch 2 (expect 1)
W_SNAP_VALID      = $0212 ; u8  = valid snapshot accepted (expect 1)
W_SNAP_STALE_REJ  = $0213 ; u8  = stale model snapshot rejected (expect 0)
W_SNAP_BADCRC_REJ = $0214 ; u8  = corrupt CRC snapshot rejected (expect 0)
W_SNAP_BEHIND_REJ = $0215 ; u8  = behind-seq snapshot rejected (expect 0)
W_NEED_REPLAY     = $0216 ; u8  = journal replay fallback requested (expect 1)
W_NOTE_ACTIVE     = $0218 ; u8  = active note count after ops (expect 1)
W_NOTE_K1_VER     = $021a ; u16 = key 1 version after update (expect 2)
W_NOTE_K1_VAL0    = $021c ; u8  = key 1 value[0] after update (expect 'N')
W_NOTE_UPGRADE_OK = $021d ; u8  = note survives model upgrade while snap voids (expect 1)
W_CUR_STATE       = $0300 ; 32 B current recurrent state slice
W_RING            = $0340 ; 4 x 32 B = 128 B WRAM word-boundary snapshot ring
W_PAGE_A          = $0400 ; 64 B two-copy SRAM journal Page A
W_PAGE_B          = $0440 ; 64 B two-copy SRAM journal Page B
W_NOTES           = $0480 ; 4 x 16 B = 64 B versioned player note store

CANARY_VAL   = $ac35
COMMIT_MAGIC = $cafe
STATE_LEN    = 32
ANCHOR_LEN   = 56
SNAP_LEN     = 56
JOURNAL_LEN  = 64
NOTE_SLOTS   = 4
NOTE_LEN     = 16

.segment "CODE"

.proc rti_stub
    rti
.endproc

; Compute CRC-16/CCITT (init $FFFF, poly $1021) over DP_LEN bytes at WRAM/ROM
; address DP_PTR (in current data bank $00). Returns result in DP_CRC.
; Expects .a16 / .i16, returns .a16 / .i16.
.proc crc16_buf
    .a16
    .i16
    lda #$ffff
    sta z:DP_CRC
    ldy #0
@loop:
    cpy z:DP_LEN
    bcs @done
    tya
    clc
    adc z:DP_PTR
    tax
    sep #$20
    .a8
    lda a:$0000, x
    eor z:DP_CRC+1
    rep #$20
    .a16
    and #$00ff
    asl a
    tax
    lda z:DP_CRC
    xba
    and #$ff00
    eor a:crc_table, x
    sta z:DP_CRC
    iny
    bra @loop
@done:
    rts
.endproc

; Compare 8 bytes at (DP_PTR) with 8 bytes at (DP_DST) in bank $00.
; Returns A = 1 if equal, 0 otherwise (.a16 / .i16).
.proc cmp8
    .a16
    .i16
    ldy #0
@loop:
    cpy #8
    bcs @eq
    tya
    clc
    adc z:DP_PTR
    tax
    sep #$20
    .a8
    lda a:$0000, x
    sta z:DP_TMP0
    rep #$20
    .a16
    tya
    clc
    adc z:DP_DST
    tax
    sep #$20
    .a8
    lda a:$0000, x
    cmp z:DP_TMP0
    rep #$20
    .a16
    bne @ne
    iny
    bra @loop
@eq:
    lda #1
    rts
@ne:
    lda #0
    rts
.endproc

; Copy DP_LEN bytes from (DP_PTR) to (DP_DST) in bank $00.
; Expects .a16 / .i16, returns .a16 / .i16.
.proc copy_bytes
    .a16
    .i16
    ldy #0
@loop:
    cpy z:DP_LEN
    bcs @done
    tya
    clc
    adc z:DP_PTR
    tax
    sep #$20
    .a8
    lda a:$0000, x
    sta z:DP_TMP0
    rep #$20
    .a16
    tya
    clc
    adc z:DP_DST
    tax
    sep #$20
    .a8
    lda z:DP_TMP0
    sta a:$0000, x
    rep #$20
    .a16
    iny
    bra @loop
@done:
    rts
.endproc

; Validate ROM anchor at DP_PTR (56 B):
;   [0..4]   "RSTA"
;   [4]      version == 1
;   [5]      persona_id
;   [6..14]  model_sha8 == expected_model_sha8
;   [14..22] tok_sha8 == expected_tok_sha8
;   [22..54] state[32]
;   [54..56] crc16 over bytes 0..54
; Returns A = 1 if valid, 0 otherwise (.a16 / .i16).
.proc validate_anchor
    .a16
    .i16
    ldx a:DP_PTR
    lda a:$0000, x
    cmp #$5352 ; "RS"
    bne @bad
    lda a:$0002, x
    cmp #$4154 ; "TA"
    bne @bad
    sep #$20
    .a8
    lda a:$0004, x
    cmp #1
    rep #$20
    .a16
    bne @bad

    ; Check 8-byte model digest prefix at +6
    lda z:DP_PTR
    pha
    clc
    adc #6
    sta z:DP_PTR
    lda z:DP_MOD_OFF
    sta z:DP_DST
    jsr cmp8
    tax
    pla
    sta z:DP_PTR
    cpx #1
    bne @bad

    ; Check 8-byte tokenizer digest prefix at +14
    lda z:DP_PTR
    pha
    clc
    adc #14
    sta z:DP_PTR
    lda #expected_tok_sha8
    sta z:DP_DST
    jsr cmp8
    tax
    pla
    sta z:DP_PTR
    cpx #1
    bne @bad

    ; Check CRC-16 over bytes 0..54
    lda #54
    sta z:DP_LEN
    jsr crc16_buf
    lda z:DP_PTR
    clc
    adc #54
    tax
    lda a:$0000, x
    cmp z:DP_CRC
    bne @bad

    lda #1
    rts
@bad:
    lda #0
    rts
.endproc

; Push 32 B from (DP_PTR) into 4-slot WRAM snapshot ring W_RING and into W_CUR_STATE.
; Expects .a16 / .i16.
.proc ring_push
    .a16
    .i16
    ; Copy source -> W_CUR_STATE
    lda z:DP_PTR
    pha
    lda #W_CUR_STATE
    sta z:DP_DST
    lda #STATE_LEN
    sta z:DP_LEN
    jsr copy_bytes

    ; Compute slot address: W_RING + (head * 32)
    lda a:W_RING_HEAD
    and #$0003
    asl a
    asl a
    asl a
    asl a
    asl a
    clc
    adc #W_RING
    sta z:DP_DST
    pla
    sta z:DP_PTR
    lda #STATE_LEN
    sta z:DP_LEN
    jsr copy_bytes

    ; head = (head + 1) & 3
    sep #$20
    .a8
    lda a:W_RING_HEAD
    inc a
    and #$03
    sta a:W_RING_HEAD
    lda a:W_RING_COUNT
    cmp #4
    bcs @full
    inc a
    sta a:W_RING_COUNT
@full:
    rep #$20
    .a16
    rts
.endproc

; Undo one word boundary in 4-slot WRAM snapshot ring:
; drops latest snapshot (if count >= 2) and copies the previous slot into W_CUR_STATE.
.proc ring_undo
    .a16
    .i16
    sep #$20
    .a8
    lda a:W_RING_COUNT
    cmp #2
    bcc @no_undo
    dec a
    sta a:W_RING_COUNT
    lda a:W_RING_HEAD
    dec a
    and #$03
    sta a:W_RING_HEAD
    ; Restore slot at (head - 1) & 3
    dec a
    and #$03
    rep #$20
    .a16
    and #$0003
    asl a
    asl a
    asl a
    asl a
    asl a
    clc
    adc #W_RING
    sta z:DP_PTR
    lda #W_CUR_STATE
    sta z:DP_DST
    lda #STATE_LEN
    sta z:DP_LEN
    jsr copy_bytes
    rts
@no_undo:
    rep #$20
    .a16
    rts
.endproc

; Validate a 64 B SRAM journal page at DP_PTR:
;   [0..4]   "T4RJ"
;   [4..6]   epoch u16
;   [6..8]   seq u16
;   [8..16]  model_sha8
;   [16..24] tok_sha8
;   [24..60] payload (anchor, sampler, tokens)
;   [60..62] crc16 over bytes 0..60
;   [62..64] commit magic $CAFE
; Returns A = 1 if valid, 0 otherwise (.a16 / .i16).
.proc validate_journal_page
    .a16
    .i16
    ldx a:DP_PTR
    lda a:$0000, x
    cmp a:magic_t4 ; "T4"
    bne @bad
    lda a:$0002, x
    cmp #$4a52 ; "RJ"
    bne @bad
    ; Commit magic must be $CAFE at +62
    lda z:DP_PTR
    clc
    adc #62
    tax
    lda a:$0000, x
    cmp #COMMIT_MAGIC
    bne @bad

    ; Check model digest prefix at +8
    lda z:DP_PTR
    pha
    clc
    adc #8
    sta z:DP_PTR
    lda z:DP_MOD_OFF
    sta z:DP_DST
    jsr cmp8
    tax
    pla
    sta z:DP_PTR
    cpx #1
    bne @bad

    ; Check tokenizer digest prefix at +16
    lda z:DP_PTR
    pha
    clc
    adc #16
    sta z:DP_PTR
    lda #expected_tok_sha8
    sta z:DP_DST
    jsr cmp8
    tax
    pla
    sta z:DP_PTR
    cpx #1
    bne @bad

    ; Check CRC-16 over bytes 0..60
    lda #60
    sta z:DP_LEN
    jsr crc16_buf
    lda z:DP_PTR
    clc
    adc #60
    tax
    lda a:$0000, x
    cmp z:DP_CRC
    bne @bad

    lda #1
    rts
@bad:
    lda #0
    rts
.endproc

; Select active journal page between W_PAGE_A and W_PAGE_B using RFC-1982
; modular signed u16 epoch comparison. Outputs DP_SEL_PAGE and DP_SEL_EPOCH.
.proc select_journal_page
    .a16
    .i16
    lda #W_PAGE_A
    sta z:DP_PTR
    jsr validate_journal_page
    sta z:DP_A_OK
    lda a:W_PAGE_A+4
    sta z:DP_A_EPOCH

    lda #W_PAGE_B
    sta z:DP_PTR
    jsr validate_journal_page
    sta z:DP_B_OK
    lda a:W_PAGE_B+4
    sta z:DP_B_EPOCH

    lda z:DP_A_OK
    bne @a_valid
    lda z:DP_B_OK
    bne @pick_b
    lda #$00ff
    sta z:DP_SEL_PAGE
    stz z:DP_SEL_EPOCH
    rts
@a_valid:
    lda z:DP_B_OK
    beq @pick_a
    ; Both valid: pick B if (B_epoch - A_epoch) as i16 > 0 (RFC 1982 wrap).
    lda z:DP_B_EPOCH
    sec
    sbc z:DP_A_EPOCH
    beq @pick_a
    bmi @pick_a
@pick_b:
    lda #1
    sta z:DP_SEL_PAGE
    lda z:DP_B_EPOCH
    sta z:DP_SEL_EPOCH
    rts
@pick_a:
    stz z:DP_SEL_PAGE
    lda z:DP_A_EPOCH
    sta z:DP_SEL_EPOCH
    rts
.endproc

; Validate a 56 B untrusted state snapshot at DP_PTR against DP_MOD_OFF,
; expected_tok_sha8, and active journal sequence DP_JSEQ:
;   [0..4]   "T4SS"
;   [4..6]   seq u16 (must equal DP_JSEQ)
;   [6..14]  model_sha8
;   [14..22] tok_sha8
;   [22..54] state[32]
;   [54..56] crc16 over bytes 0..54
; Returns A = 1 if valid, 0 otherwise (and sets W_NEED_REPLAY = 1 on reject).
.proc validate_snapshot
    .a16
    .i16
    ldx a:DP_PTR
    lda a:$0000, x
    cmp a:magic_t4 ; "T4"
    bne @reject
    lda a:$0002, x
    cmp #$5353 ; "SS"
    bne @reject
    lda a:$0004, x
    cmp z:DP_JSEQ
    bne @reject

    lda z:DP_PTR
    pha
    clc
    adc #6
    sta z:DP_PTR
    lda z:DP_MOD_OFF
    sta z:DP_DST
    jsr cmp8
    tax
    pla
    sta z:DP_PTR
    cpx #1
    bne @reject

    lda z:DP_PTR
    pha
    clc
    adc #14
    sta z:DP_PTR
    lda #expected_tok_sha8
    sta z:DP_DST
    jsr cmp8
    tax
    pla
    sta z:DP_PTR
    cpx #1
    bne @reject

    lda #54
    sta z:DP_LEN
    jsr crc16_buf
    lda z:DP_PTR
    clc
    adc #54
    tax
    lda a:$0000, x
    cmp z:DP_CRC
    bne @reject

    lda #1
    rts
@reject:
    sep #$20
    .a8
    lda #1
    sta a:W_NEED_REPLAY
    rep #$20
    .a16
    lda #0
    rts
.endproc

; Upsert a versioned player note into W_NOTES (4 x 16 B slots):
;   DP_TMP0 low byte = key (1..255)
;   DP_TMP1 low byte = value[0] (fill pattern for deterministic 10 B payload)
; If key exists, bumps version by 1 and overwrites value; else allocates first
; inactive slot with version = 1. Updates per-slot CRC-16 over bytes 0..14.
.proc note_upsert
    .a16
    .i16
    ; Pass 1: search for existing key
    stz z:DP_IDX
    lda #W_NOTES
    sta z:DP_PTR
@find_key:
    lda z:DP_IDX
    cmp #NOTE_SLOTS
    bcs @alloc_new
    ldx a:DP_PTR
    sep #$20
    .a8
    lda a:$0001, x ; flags
    and #$01
    beq @next_find
    lda a:$0000, x ; key
    cmp z:DP_TMP0
    beq @found_slot
@next_find:
    rep #$20
    .a16
    lda z:DP_PTR
    clc
    adc #NOTE_LEN
    sta z:DP_PTR
    inc z:DP_IDX
    bra @find_key

@found_slot:
    rep #$20
    .a16
    ; Bump version at +2
    ldx a:DP_PTR
    lda a:$0002, x
    inc a
    sta a:$0002, x
    bra @write_val

@alloc_new:
    stz z:DP_IDX
    lda #W_NOTES
    sta z:DP_PTR
@find_free:
    lda z:DP_IDX
    cmp #NOTE_SLOTS
    bcs @done_note
    ldx a:DP_PTR
    sep #$20
    .a8
    lda a:$0001, x
    and #$01
    beq @init_slot
    rep #$20
    .a16
    lda z:DP_PTR
    clc
    adc #NOTE_LEN
    sta z:DP_PTR
    inc z:DP_IDX
    bra @find_free

@init_slot:
    .a8
    lda z:DP_TMP0
    sta a:$0000, x ; key
    lda #1
    sta a:$0001, x ; flags = active
    rep #$20
    .a16
    lda #1
    sta a:$0002, x ; version = 1

@write_val:
    ; Fill 10 value bytes at +4..+14 with (DP_TMP1 + offset)
    ldy #0
@fill_val:
    cpy #10
    bcs @seal_note
    tya
    clc
    adc z:DP_PTR
    clc
    adc #4
    tax
    tya
    clc
    adc z:DP_TMP1
    sep #$20
    .a8
    sta a:$0000, x
    rep #$20
    .a16
    iny
    bra @fill_val

@seal_note:
    lda #14
    sta z:DP_LEN
    jsr crc16_buf
    lda z:DP_PTR
    clc
    adc #14
    tax
    lda z:DP_CRC
    sta a:$0000, x
@done_note:
    rts
.endproc

; Tombstone-delete note with key = DP_TMP0 low byte (clears active flag, bumps
; version, recomputes CRC).
.proc note_delete
    .a16
    .i16
    stz z:DP_IDX
    lda #W_NOTES
    sta z:DP_PTR
@loop:
    lda z:DP_IDX
    cmp #NOTE_SLOTS
    bcs @done
    ldx a:DP_PTR
    sep #$20
    .a8
    lda a:$0001, x
    and #$01
    beq @next
    lda a:$0000, x
    cmp z:DP_TMP0
    bne @next
    lda #0
    sta a:$0001, x ; inactive tombstone
    rep #$20
    .a16
    lda a:$0002, x
    inc a
    sta a:$0002, x
    lda #14
    sta z:DP_LEN
    jsr crc16_buf
    lda z:DP_PTR
    clc
    adc #14
    tax
    lda z:DP_CRC
    sta a:$0000, x
    rts
@next:
    rep #$20
    .a16
    lda z:DP_PTR
    clc
    adc #NOTE_LEN
    sta z:DP_PTR
    inc z:DP_IDX
    bra @loop
@done:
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
    phk
    plb

    ; Explicit initialization of every WRAM byte read by runtime (capacity-math 10.3 #6)
    lda #CANARY_VAL
    sta a:W_CANARY
    ldx #0
@clr_wram:
    stz a:$0200, x
    inx
    inx
    cpx #$0300
    bne @clr_wram

    sep #$20
    .a8
    lda #$80
    sta INIDISP
    ppu_quiet
    stz NMITIMEN
    stz HDMAEN
    rep #$20
    .a16

    lda #expected_model_sha8
    sta z:DP_MOD_OFF

    ; ---------------------------------------------------------------- Phase 1
    ; Validate 4 ROM anchors (1 valid + 3 stale/corrupt) and load valid anchor
    stz z:DP_IDX
    lda #anchors
    sta z:DP_PTR
    lda #1
    sta z:DP_TMP1 ; bitmask cursor
@anchor_lp:
    lda z:DP_IDX
    cmp #4
    bcs @anchor_done
    lda z:DP_PTR
    pha
    lda z:DP_TMP1
    pha
    jsr validate_anchor
    tax
    pla
    sta z:DP_TMP1
    pla
    sta z:DP_PTR
    cpx #1
    bne @anchor_next
    sep #$20
    .a8
    lda a:W_ANCHOR_MASK
    ora a:DP_TMP1
    sta a:W_ANCHOR_MASK
    rep #$20
    .a16
    ; Copy first valid anchor's 32 B state to W_CUR_STATE
    lda z:DP_PTR
    pha
    clc
    adc #22
    sta z:DP_PTR
    lda #W_CUR_STATE
    sta z:DP_DST
    lda #STATE_LEN
    sta z:DP_LEN
    jsr copy_bytes
    pla
    sta z:DP_PTR
@anchor_next:
    lda z:DP_TMP1
    asl a
    sta z:DP_TMP1
    lda z:DP_PTR
    clc
    adc #ANCHOR_LEN
    sta z:DP_PTR
    inc z:DP_IDX
    bra @anchor_lp
@anchor_done:
    lda #W_CUR_STATE
    sta z:DP_PTR
    lda #STATE_LEN
    sta z:DP_LEN
    jsr crc16_buf
    lda z:DP_CRC
    sta a:W_ANCHOR_CRC

    ; ---------------------------------------------------------------- Phase 2
    ; Push 5 word-boundary states into 4-slot WRAM snapshot ring, then undo twice
    stz z:DP_IDX
    lda #ring_push_states
    sta z:DP_PTR
@push_lp:
    lda z:DP_IDX
    cmp #5
    bcs @push_done
    lda z:DP_PTR
    pha
    jsr ring_push
    pla
    clc
    adc #STATE_LEN
    sta z:DP_PTR
    inc z:DP_IDX
    bra @push_lp
@push_done:
    jsr ring_undo
    jsr ring_undo
    lda #W_CUR_STATE
    sta z:DP_PTR
    lda #STATE_LEN
    sta z:DP_LEN
    jsr crc16_buf
    lda z:DP_CRC
    sta a:W_UNDO_CRC

    ; ---------------------------------------------------------------- Phase 3A
    ; Two-copy SRAM journal RFC-1982 epoch wraparound ($FFFF -> $0000)
    lda #wrap_page_a
    sta z:DP_PTR
    lda #W_PAGE_A
    sta z:DP_DST
    lda #JOURNAL_LEN
    sta z:DP_LEN
    jsr copy_bytes

    lda #wrap_page_b
    sta z:DP_PTR
    lda #W_PAGE_B
    sta z:DP_DST
    lda #JOURNAL_LEN
    sta z:DP_LEN
    jsr copy_bytes

    jsr select_journal_page
    lda z:DP_SEL_EPOCH
    sta a:W_WRAP_EPOCH
    sep #$20
    .a8
    lda z:DP_SEL_PAGE
    sta a:W_WRAP_PAGE
    rep #$20
    .a16

    ; ---------------------------------------------------------------- Phase 3B
    ; Exhaustive 65-boundary torn-write recovery (cuts 0..=64 bytes across Page B)
    ; Page A holds valid epoch 1; Page B starts erased ($FF) and receives bytes
    ; 0..cut of journal_page_b (epoch 2, commit magic $CAFE at bytes 62..64).
    lda #journal_page_a
    sta z:DP_PTR
    lda #W_PAGE_A
    sta z:DP_DST
    lda #JOURNAL_LEN
    sta z:DP_LEN
    jsr copy_bytes

    stz z:DP_CUT
@cut_lp:
    lda z:DP_CUT
    cmp #(JOURNAL_LEN + 1)
    bcs @cut_done

    ; Fill W_PAGE_B with $FF (erased battery page)
    ldx #0
    lda #$ffff
@fill_ff:
    sta a:W_PAGE_B, x
    inx
    inx
    cpx #JOURNAL_LEN
    bne @fill_ff

    ; Copy first DP_CUT bytes of journal_page_b into W_PAGE_B
    lda #journal_page_b
    sta z:DP_PTR
    lda #W_PAGE_B
    sta z:DP_DST
    lda z:DP_CUT
    sta z:DP_LEN
    jsr copy_bytes

    jsr select_journal_page
    lda z:DP_CUT
    cmp #JOURNAL_LEN
    beq @expect_new
    ; Cuts 0..=63 must recover Page A (page=0, epoch=1)
    lda z:DP_SEL_PAGE
    bne @cut_next
    lda z:DP_SEL_EPOCH
    cmp #1
    bne @cut_next
    inc a:W_CUT_OLD_OK
    bra @cut_next
@expect_new:
    ; Cut 64 (full write incl. commit word $CAFE) must recover Page B (page=1, epoch=2)
    lda z:DP_SEL_PAGE
    cmp #1
    bne @cut_next
    lda z:DP_SEL_EPOCH
    cmp #2
    bne @cut_next
    inc a:W_CUT_NEW_OK
@cut_next:
    inc z:DP_CUT
    bra @cut_lp
@cut_done:

    ; ---------------------------------------------------------------- Phase 4
    ; Untrusted state snapshot cache: 1 valid + 3 rejected (stale, bad CRC, behind seq)
    lda #32
    sta z:DP_JSEQ
    lda #snap_cases
    sta z:DP_PTR
    jsr validate_snapshot
    sep #$20
    .a8
    sta a:W_SNAP_VALID
    rep #$20
    .a16

    lda #(snap_cases + SNAP_LEN)
    sta z:DP_PTR
    jsr validate_snapshot
    sep #$20
    .a8
    sta a:W_SNAP_STALE_REJ
    rep #$20
    .a16

    lda #(snap_cases + SNAP_LEN * 2)
    sta z:DP_PTR
    jsr validate_snapshot
    sep #$20
    .a8
    sta a:W_SNAP_BADCRC_REJ
    rep #$20
    .a16

    lda #(snap_cases + SNAP_LEN * 3)
    sta z:DP_PTR
    jsr validate_snapshot
    sep #$20
    .a8
    sta a:W_SNAP_BEHIND_REJ
    rep #$20
    .a16

    ; ---------------------------------------------------------------- Phase 5
    ; Player-owned versioned note store: insert(1,'E'), update(1,'N'), insert(2,'M'), delete(2)
    lda #1
    sta z:DP_TMP0
    lda #$45 ; 'E' (EAST)
    sta z:DP_TMP1
    jsr note_upsert

    lda #1
    sta z:DP_TMP0
    lda #$4e ; 'N' (NORTH) -> bumps version 1 -> 2
    sta z:DP_TMP1
    jsr note_upsert

    lda #2
    sta z:DP_TMP0
    lda #$4d ; 'M' (MILO)
    sta z:DP_TMP1
    jsr note_upsert

    lda #2
    sta z:DP_TMP0
    jsr note_delete

    ; Count active notes with valid CRC-16 and read key 1 metadata
    stz z:DP_IDX
    lda #W_NOTES
    sta z:DP_PTR
@count_notes:
    lda z:DP_IDX
    cmp #NOTE_SLOTS
    bcs @notes_counted
    ldx a:DP_PTR
    sep #$20
    .a8
    lda a:$0001, x
    and #$01
    rep #$20
    .a16
    beq @next_note
    lda #14
    sta z:DP_LEN
    jsr crc16_buf
    lda z:DP_PTR
    clc
    adc #14
    tax
    lda a:$0000, x
    cmp z:DP_CRC
    bne @next_note
    sep #$20
    .a8
    inc a:W_NOTE_ACTIVE
    ldx a:DP_PTR
    lda a:$0000, x
    cmp #1
    bne @not_k1
    lda a:$0004, x
    sta a:W_NOTE_K1_VAL0
    rep #$20
    .a16
    lda a:$0002, x
    sta a:W_NOTE_K1_VER
    bra @next_note
@not_k1:
    rep #$20
    .a16
@next_note:
    lda z:DP_PTR
    clc
    adc #NOTE_LEN
    sta z:DP_PTR
    inc z:DP_IDX
    bra @count_notes
@notes_counted:

    ; Simulate model digest upgrade: switch expected model digest to upgraded_model_sha8.
    ; Snapshot 0 (previously valid!) must now be rejected, while note key 1 survives!
    lda #upgraded_model_sha8
    sta z:DP_MOD_OFF
    lda #snap_cases
    sta z:DP_PTR
    jsr validate_snapshot
    bne @upgrade_fail
    ; Re-verify note slot 0 CRC & version == 2
    lda #W_NOTES
    sta z:DP_PTR
    lda #14
    sta z:DP_LEN
    jsr crc16_buf
    lda a:W_NOTES+14
    cmp z:DP_CRC
    bne @upgrade_fail
    lda a:W_NOTES+2
    cmp #2
    bne @upgrade_fail
    sep #$20
    .a8
    lda #1
    sta a:W_NOTE_UPGRADE_OK
    rep #$20
    .a16
@upgrade_fail:

    sep #$20
    .a8
    lda #1
    sta a:W_DONE
    sta a:W_DONE_CPU
@halt:
    bra @halt
.endproc

; ---------------------------------------------------------------- Patched ROM data
magic_t4:            .byte "T4"
.byte "T4S-REC-RT1", 0
crc_table:           .res 512
expected_model_sha8: .res 8
expected_tok_sha8:   .res 8
upgraded_model_sha8: .res 8
anchors:             .res (4 * ANCHOR_LEN)
ring_push_states:    .res (5 * STATE_LEN)
journal_page_a:      .res JOURNAL_LEN
journal_page_b:      .res JOURNAL_LEN
wrap_page_a:         .res JOURNAL_LEN
wrap_page_b:         .res JOURNAL_LEN
snap_cases:          .res (4 * SNAP_LEN)

.segment "HEADER"
    .byte "T4S RECURRENT RT1    "
    .byte $20, $00, $05, $00, $01, $00, $00
    .word 0, 0

.segment "VECTORS"
    .word 0, 0, rti_stub, rti_stub, rti_stub, rti_stub, 0, rti_stub
    .word 0, 0, rti_stub, 0, rti_stub, rti_stub, reset, rti_stub
