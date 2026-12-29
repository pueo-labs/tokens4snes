; Native 65816 Assistant Typing-Overlap, IdleQueue, Speculation Guard & 27-byte Memo Bench (#147).
; 32 KiB SlowROM LoROM ($20), 100% Mode-7 safe (zero $211B-$2120 / $4202-$4206 writes).
;
; Exercises four #147 runtime invariants on original 65816 instructions:
;   1. 27-byte 9-bit `memo` unpacker: unpacks 24 9-bit tok512 token IDs from a 27-byte
;      ROM record into WRAM $0300..$032F (24 x u16 LE) and computes CRC-16 into W_UNPACK_CRC.
;   2. Session-memo full-identity gate: checks CRC-16 lookup hint THEN confirms all 31
;      identity bytes (16 B canonical input, 2 B state CRC, 4 B model digest, 4 B tokenizer
;      digest, 1 B fact version, 1 B tool version, 1 B decode temp == 0). Accepts exact match
;      and rejects a planted CRC-16 collision, stale model digest, and non-deterministic temp.
;   3. Priority IdleQueue: pops 5 unsorted jobs ([4, 2, 0, 3, 1]) in strict priority order
;      ([0, 1, 2, 3, 4]) into WRAM $0220..$0224.
;   4. Speculative side-effect guard + pre-submit staging isolation: allows Pure high-margin
;      complete calls into staging, limits low-margin Read to card preview, strictly blocks
;      Session and ConfirmPersist calls, and cancels staging with W_COMMIT_LOG_LEN == 0.

.p816
.smart
.include "hw.inc"
.include "ppu_init.inc"

; Direct page ($20..$4F)
DP_PTR       = $20 ; u24 source address (bank byte at $22 = 0)
DP_PTR_BANK  = $22 ; u8  bank byte = 0 for [DP_PTR],y
DP_LEN       = $24 ; u16 byte length
DP_CRC       = $26 ; u16 running CRC-16
DP_BITPOS    = $28 ; u16 current bit offset (0..215)
DP_TOK       = $2a ; u16 unpacked 9-bit token accumulator
DP_BITCNT    = $2c ; u16 inner bit loop counter (9)
DP_TOKIDX    = $2e ; u16 token index (0..23)
DP_CASE      = $30 ; u16 case loop index
DP_TMP0      = $32 ; u16 scratch
DP_TMP1      = $34 ; u16 scratch
DP_BEST_IDX  = $36 ; u16 min-priority index in idle queue
DP_BEST_PRI  = $38 ; u16 min-priority value

; WRAM layout ($0010, $01B0, $0200..$03FF)
W_DONE_CPU       = $0010 ; u8  = 1 when finished (cpu::Cpu exit flag)
W_CANARY         = $01b0 ; u16 = $AC35
W_DONE           = $0200 ; u8  = 1 when finished
W_UNPACK_CRC     = $0202 ; u16 = CRC-16 of unpacked 48-byte (24 x u16) token buffer
W_MEMO_MASK      = $0204 ; u8  = bitmask of accepted session-memo queries (expect $01)
W_MEMO_COLL_REJ  = $0205 ; u8  = 1 if planted CRC collision was rejected (expect 1)
W_STAGE_ACTIVE   = $0206 ; u8  = 0 after pre-submit cancel clears staging (expect 0)
W_COMMIT_LOG_LEN = $0207 ; u8  = committed user log entries (expect 0; never leaked)
W_IDLE_QUEUE     = $0210 ; 5 B working idle-queue array (255 = popped)
W_IDLE_ORDER     = $0220 ; 5 B popped priority sequence (expect 0,1,2,3,4)
W_SPEC_VERDICTS  = $0230 ; 4 B speculative tool verdicts (expect 1,2,0,0)
W_UNPACKED       = $0300 ; 48 B unpacked 24 x u16 LE tok512 token IDs

CANARY_VAL       = $ac35
MEMO_REC_LEN     = 31    ; 2 B crc_hint + 16 B input + 2 B state_crc + 4 B model + 4 B tok + 1 B fact + 1 B tool + 1 B temp
MEMO_ID_OFFSET   = 2
MEMO_ID_LEN      = 28    ; bytes [2..30) must match stored record byte-for-byte
MEMO_TEMP_OFFSET = 30    ; byte [30] must be 0 (greedy deterministic decode)

SPEC_BLOCKED     = 0
SPEC_EXEC        = 1
SPEC_PREVIEW     = 2
SPEC_MARGIN_MIN  = 8

.segment "CODE"

.proc rti_stub
    rti
.endproc

; CRC-16/CCITT (init $FFFF, poly $1021) over DP_LEN bytes at DP_PTR (bank $00).
; Expects .a16/.i16, returns .a16/.i16 with result in DP_CRC.
.proc crc16_buf
    .a16
    .i16
    lda #$ffff
    sta DP_CRC
    ldy #$0000
@byte_loop:
    cpy DP_LEN
    bcs @done
    sep #$20
    .a8
    lda [DP_PTR],y
    eor DP_CRC+1
    sta DP_CRC+1
    rep #$20
    .a16
    ldx #$0008
@bit_loop:
    lda DP_CRC
    asl a
    bcc @store_crc
    eor #$1021
@store_crc:
    sta DP_CRC
    dex
    bne @bit_loop
    iny
    bra @byte_loop
@done:
    rts
.endproc

; Unpack 24 9-bit token IDs from 27 bytes at payload_packed_27b into W_UNPACKED (48 B).
; LSB-first bit order matching Rust `unpack_24_tokens_27b`.
; Expects .a16/.i16, returns .a16/.i16.
.proc unpack_27b_24tok
    .a16
    .i16
    stz DP_BITPOS
    stz DP_TOKIDX
@tok_loop:
    lda DP_TOKIDX
    cmp #24
    bcs @done
    stz DP_TOK
    stz DP_BITCNT
@bit_loop:
    lda DP_BITCNT
    cmp #9
    bcs @store_tok
    ; byte_idx = DP_BITPOS >> 3
    lda DP_BITPOS
    lsr a
    lsr a
    lsr a
    tax
    ; bit_in_byte = DP_BITPOS & 7
    lda DP_BITPOS
    and #$0007
    tay
    sep #$20
    .a8
    lda payload_packed_27b,x
@shift_src:
    cpy #$0000
    beq @test_bit
    lsr a
    dey
    bra @shift_src
@test_bit:
    and #$01
    beq @next_bit
    rep #$20
    .a16
    ; set bit DP_BITCNT in DP_TOK
    lda DP_BITCNT
    tay
    lda #$0001
@shift_dst:
    cpy #$0000
    beq @or_tok
    asl a
    dey
    bra @shift_dst
@or_tok:
    clc
    adc DP_TOK
    sta DP_TOK
    bra @inc_bit
@next_bit:
    .a8
    rep #$20
    .a16
@inc_bit:
    inc DP_BITPOS
    inc DP_BITCNT
    bra @bit_loop
@store_tok:
    lda DP_TOKIDX
    asl a
    tax
    lda DP_TOK
    sta W_UNPACKED,x
    inc DP_TOKIDX
    bra @tok_loop
@done:
    rts
.endproc

; Check session-memo candidate at DP_PTR (31 B) against payload_memo_stored (31 B).
; Returns A = 1 (HIT) or 0 (MISS) in 8-bit A, keeping .i16.
.proc check_one_memo
    .a8
    .i16
    ; 1. Fast CRC-16 lookup hint (bytes 0..1)
    ldy #$0000
    lda [DP_PTR],y
    cmp payload_memo_stored
    bne @miss
    iny
    lda [DP_PTR],y
    cmp payload_memo_stored+1
    bne @miss
    ; 2. Deterministic decode check: both stored and query must have temp == 0
    ldy #MEMO_TEMP_OFFSET
    lda payload_memo_stored+MEMO_TEMP_OFFSET
    bne @miss
    lda [DP_PTR],y
    bne @miss
    ; 3. Full 28-byte canonical identity check (input, state_crc, model, tok, fact_v, tool_v)
    ldy #MEMO_ID_OFFSET
@cmp_loop:
    cpy #(MEMO_ID_OFFSET + MEMO_ID_LEN)
    bcs @hit
    lda [DP_PTR],y
    sta DP_TMP0
    lda payload_memo_stored,y
    cmp DP_TMP0
    bne @miss
    iny
    bra @cmp_loop
@hit:
    lda #$01
    rts
@miss:
    lda #$00
    rts
.endproc

; Run all 4 session-memo queries (exact hit, planted CRC collision, stale model, nonzero temp).
.proc run_session_memo_suite
    .a16
    .i16
    sep #$20
    .a8
    stz W_MEMO_MASK
    stz W_MEMO_COLL_REJ
    rep #$20
    .a16
    stz DP_CASE
    lda #payload_memo_queries
    sta DP_PTR
@loop:
    lda DP_CASE
    cmp #4
    bcs @done
    sep #$20
    .a8
    jsr check_one_memo
    cmp #$00
    beq @check_coll
    ; Set bit DP_CASE in W_MEMO_MASK
    rep #$20
    .a16
    lda DP_CASE
    tax
    sep #$20
    .a8
    lda #$01
@shl_mask:
    cpx #$0000
    beq @or_mask
    asl a
    dex
    bra @shl_mask
@or_mask:
    clc
    adc W_MEMO_MASK
    sta W_MEMO_MASK
    bra @next
@check_coll:
    .a8
    ; If case == 1 (planted CRC collision) missed, record W_MEMO_COLL_REJ = 1
    rep #$20
    .a16
    lda DP_CASE
    cmp #1
    bne @next_16
    sep #$20
    .a8
    lda #$01
    sta W_MEMO_COLL_REJ
@next:
    .a8
    rep #$20
@next_16:
    .a16
    lda DP_PTR
    clc
    adc #MEMO_REC_LEN
    sta DP_PTR
    inc DP_CASE
    bra @loop
@done:
    rts
.endproc

; Priority IdleQueue: copy 5 unsorted priorities into WRAM and pop min-first 5 times.
.proc run_idle_queue_suite
    .a8
    .i16
    ldx #$0000
@copy:
    cpx #5
    bcs @pop_init
    lda idle_init_priorities,x
    sta W_IDLE_QUEUE,x
    inx
    bra @copy
@pop_init:
    ldy #$0000
@pop_outer:
    cpy #5
    bcs @done
    lda #$ff
    sta DP_BEST_PRI
    stz DP_BEST_IDX
    ldx #$0000
@scan:
    cpx #5
    bcs @commit_pop
    lda W_IDLE_QUEUE,x
    cmp DP_BEST_PRI
    bcs @scan_next
    sta DP_BEST_PRI
    txa
    sta DP_BEST_IDX
@scan_next:
    inx
    bra @scan
@commit_pop:
    lda DP_BEST_PRI
    sta W_IDLE_ORDER,y
    rep #$20
    .a16
    lda DP_BEST_IDX
    and #$00ff
    tax
    sep #$20
    .a8
    lda #$ff
    sta W_IDLE_QUEUE,x
    iny
    bra @pop_outer
@done:
    rts
.endproc

; Speculative tool guard + pre-submit staging isolation check.
; Each descriptor is 3 bytes: (effect_class, margin, args_complete).
; Effect classes: 0=Pure, 1=Read, 2=Session, 3=ConfirmPersist.
.proc run_spec_guard_suite
    .a8
    .i16
    stz W_STAGE_ACTIVE
    stz W_COMMIT_LOG_LEN
    ldy #$0000 ; case index 0..3
    ldx #$0000 ; byte offset 0, 3, 6, 9
@loop:
    cpy #4
    bcs @cancel_stage
    lda spec_cases,x        ; effect_class
    cmp #2
    bcs @blocked            ; Session (2) or ConfirmPersist (3) strictly blocked
    lda spec_cases+2,x      ; args_complete
    beq @preview
    lda spec_cases+1,x      ; margin
    cmp #SPEC_MARGIN_MIN
    bcc @preview
    lda #SPEC_EXEC
    sta W_SPEC_VERDICTS,y
    lda #$01
    sta W_STAGE_ACTIVE      ; staged pre-submit only, NEVER written to user log
    bra @next
@preview:
    .a8
    lda #SPEC_PREVIEW
    sta W_SPEC_VERDICTS,y
    lda #$01
    sta W_STAGE_ACTIVE
    bra @next
@blocked:
    .a8
    lda #SPEC_BLOCKED
    sta W_SPEC_VERDICTS,y
@next:
    .a8
    inx
    inx
    inx
    iny
    bra @loop
@cancel_stage:
    ; Mid-typing cancel/backspace clears pre-submit staging; committed log stays 0.
    stz W_STAGE_ACTIVE
    rts
.endproc

.proc reset
    sei
    clc
    xce
    cld
    rep #$30
    .a16
    .i16
    ldx #$01ff
    txs
    lda #$0000
    tcd
    sep #$20
    .a8
    lda #$00
    pha
    plb
    lda #$80
    sta INIDISP
    ppu_quiet

    rep #$20
    .a16
    lda #CANARY_VAL
    sta W_CANARY
    sep #$20
    .a8
    stz W_DONE
    stz W_DONE_CPU
    stz DP_PTR_BANK

    ; 1. Unpack 27-byte ROM memo record into 24 x u16 tokens + CRC-16
    rep #$20
    .a16
    jsr unpack_27b_24tok
    lda #W_UNPACKED
    sta DP_PTR
    lda #48
    sta DP_LEN
    jsr crc16_buf
    lda DP_CRC
    sta W_UNPACK_CRC

    ; 2. Session-memo full-identity gate (with planted CRC-16 collision)
    jsr run_session_memo_suite

    ; 3. Priority IdleQueue (5 priority classes)
    sep #$20
    .a8
    jsr run_idle_queue_suite

    ; 4. Speculative side-effect guard + pre-submit staging cancel
    jsr run_spec_guard_suite

    lda #$01
    sta W_DONE
    sta W_DONE_CPU
@halt:
    bra @halt
.endproc

; Read-only test vectors and marker-patched payload (in CODE bank $00).

idle_init_priorities:
    .byte 4, 2, 0, 3, 1

spec_cases:
    .byte 0, 14, 1 ; Pure, high margin, args complete -> SPEC_EXEC (1)
    .byte 1,  2, 1 ; Read, low margin, args complete  -> SPEC_PREVIEW (2)
    .byte 2, 20, 1 ; Session, high margin             -> SPEC_BLOCKED (0)
    .byte 3, 20, 1 ; ConfirmPersist, high margin      -> SPEC_BLOCKED (0)

; Marker-patched payload injected by Rust `build_overlap_memo_rom`:
;   +0  (12 B): magic "T4S-OVL-M1\0\0"
;   +12 (27 B): packed 24 x 9-bit reference-generated memo tokens
;   +39 (31 B): stored session-memo identity record
;   +70 (124 B): 4 x 31 B session-memo test queries (exact, CRC-collision, stale-model, nonzero-temp)
payload_marker:
    .byte "T4S-OVL-M1", 0, 0
payload_packed_27b:
    .res 27, 0
payload_memo_stored:
    .res 31, 0
payload_memo_queries:
    .res 124, 0

.segment "HEADER"
    .byte "T4S OVERLAP MEMO #147" ; 21 bytes
    .byte $20                    ; LoROM SlowROM
    .byte $00                    ; ROM only
    .byte $05                    ; 32 KiB ROM
    .byte $00                    ; 0 KiB SRAM
    .byte $01                    ; NTSC
    .byte $00                    ; developer
    .byte $00                    ; version
    .word $0000                  ; complement (patched by sfc::fix_checksum)
    .word $ffff                  ; checksum

.segment "VECTORS"
    .word rti_stub, rti_stub, rti_stub, rti_stub
    .word rti_stub, rti_stub, rti_stub, rti_stub
    .word rti_stub, rti_stub, rti_stub, rti_stub
    .word rti_stub, rti_stub, reset,    rti_stub
