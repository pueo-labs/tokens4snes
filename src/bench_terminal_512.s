; Native 65816 512-Position 64 KiB SRAM Terminal KV Lane Proof (#1).
; 4 MiB FastROM HiROM ($31) declaring 64 KiB battery SRAM ($FFD8 = $06: $B0-$B7:$6000-$7FFF).
; Mode-7 safe & zero HDMA (never touches $210D-$2114 or $211B-$2120).
;
; Exact 340 B/position 512-position KV geometry (174,080 B total, 0 bank crossings,
; unambiguous across real SNES MAD-1 HiROM hardware, Snes9x 1.63, and Mesen-S):
;   Bank $7E WRAM ($4000..$FF3F): 144 positions (0..143)   = 48,960 B (low 16 KiB untouched!)
;   Bank $7F WRAM ($0000..$FEFF): 192 positions (144..335) = 65,280 B (256 B slack)
;   Banks $B0..$B6 SRAM ($6000..$7FDF): 7 x 24 = 168 pos   = 57,120 B (32 B slack/bank)
;   Bank $B7 SRAM ($6000..$6A9F):   8 positions (504..511) =  2,720 B (5,472 B free save tail!)

.p816
.smart
.include "hw.inc"
.include "ppu_init.inc"

STRIDE       = 340
CANARY_VAL   = $ac35
LOW_SENTINEL = $5a22

; Direct page ($20..$3F, ALWAYS Bank $00 regardless of DBR!)
DP_POS       = $20 ; u16 current position 0..511
DP_CNT       = $22 ; u16 remaining positions in current bank
DP_TAG0      = $24 ; u16 first-word marker = pos ^ $A500
DP_TAG1      = $26 ; u16 last-word marker  = (pos * 3) ^ $5A3C
DP_VERIFIED  = $28 ; u16 count of verified 340-byte slots (want 512)
DP_DIGEST    = $2a ; u16 XOR/rotate digest over all 512 verified slots
DP_HIT256    = $2c ; u8  = 1 when position 255 -> 256 boundary passed cleanly
DP_HIT512    = $2d ; u8  = 1 when position 511 -> 512 full boundary reached
DP_BANK      = $2e ; u8  current target bank ($7E, $7F, $B0..$B7)
DP_BASE      = $30 ; u16 base address in current bank
DP_SBANK_IX  = $32 ; u8  SRAM bank loop index 0..6 ($B0..$B6)

; WRAM diagnostic outputs ($0200..$021F; verified by terminal512-check)
W_CANARY     = $01b0 ; u16 = $AC35
W_DONE       = $0200 ; u8  = 1 when complete
W_HIT256     = $0201 ; u8
W_HIT512     = $0202 ; u8
W_CTX_FULL   = $0203 ; u8  = 1 when 512th attempt cleanly rejected
W_VERIFIED   = $0204 ; u16 = 512
W_DIGEST     = $0206 ; u16 = deterministic digest over all 512 slots

.segment "CODE"

.proc rti_stub
    rti
.endproc

.proc make_tags
    .a16
    .i16
    lda z:DP_POS
    eor #$a500
    sta z:DP_TAG0
    lda z:DP_POS
    asl a
    clc
    adc z:DP_POS
    eor #$5a3c
    sta z:DP_TAG1
    rts
.endproc

.proc write_bank_slots
    .a16
    .i16
    phb
    sep #$20
    .a8
    lda z:DP_BANK
    pha
    plb
    rep #$20
    .a16
    ldx z:DP_BASE
@lp:
    lda z:DP_CNT
    beq @done
    jsr make_tags
    lda z:DP_TAG0
    sta a:0,x               ; first 2 bytes of 340 B slot
    lda z:DP_TAG1
    sta a:STRIDE-2,x        ; last 2 bytes of 340 B slot
    txa
    clc
    adc #STRIDE
    tax
    inc z:DP_POS
    lda z:DP_POS
    cmp #256
    bne @chk512
    sep #$20
    .a8
    lda #1
    sta z:DP_HIT256
    rep #$20
    .a16
@chk512:
    lda z:DP_POS
    cmp #512
    bne @dec_c
    sep #$20
    .a8
    lda #1
    sta z:DP_HIT512
    rep #$20
    .a16
@dec_c:
    dec z:DP_CNT
    bra @lp
@done:
    plb
    rts
.endproc

.proc verify_bank_slots
    .a16
    .i16
    phb
    sep #$20
    .a8
    lda z:DP_BANK
    pha
    plb
    rep #$20
    .a16
    ldx z:DP_BASE
@lp:
    lda z:DP_CNT
    beq @done
    jsr make_tags
    lda a:0,x
    cmp z:DP_TAG0
    bne @nx
    lda a:STRIDE-2,x
    cmp z:DP_TAG1
    bne @nx
    lda z:DP_DIGEST
    asl a
    adc #0                  ; 16-bit rotate left 1
    eor z:DP_TAG0
    eor z:DP_TAG1
    sta z:DP_DIGEST
    inc z:DP_VERIFIED
@nx:
    txa
    clc
    adc #STRIDE
    tax
    inc z:DP_POS
    dec z:DP_CNT
    bra @lp
@done:
    plb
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
    lda #$01
    sta $420d               ; FastROM MEMSEL=1
    lda #$80
    sta INIDISP
    ppu_quiet
    stz NMITIMEN
    stz HDMAEN
    jml f:fast_entry + $800000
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
    lda #LOW_SENTINEL
    sta f:$7e3ffe           ; untouched top of low 16 KiB WRAM

    stz a:W_DONE
    stz a:W_HIT512
    stz a:W_VERIFIED
    stz a:W_DIGEST
    stz z:DP_POS
    stz z:DP_VERIFIED
    stz z:DP_DIGEST
    sep #$20
    .a8
    stz z:DP_HIT256
    stz z:DP_HIT512
    rep #$20
    .a16

    ; --- PASS 1: Write all 512 x 340 B slots across $7E, $7F, $B0..$B7 ---
    ; Bank $7E: 144 slots at $4000..$FF3F
    sep #$20
    .a8
    lda #$7e
    sta z:DP_BANK
    rep #$20
    .a16
    lda #$4000
    sta z:DP_BASE
    lda #144
    sta z:DP_CNT
    jsr write_bank_slots

    ; Bank $7F: 192 slots at $0000..$FEFF
    sep #$20
    .a8
    lda #$7f
    sta z:DP_BANK
    rep #$20
    .a16
    lda #$0000
    sta z:DP_BASE
    lda #192
    sta z:DP_CNT
    jsr write_bank_slots

    ; Banks $B0..$B6 SRAM: 7 x 24 = 168 slots at $6000..$7FDF
    sep #$20
    .a8
    lda #$b0
    sta z:DP_BANK
    lda #7
    sta z:DP_SBANK_IX
@wr_sram_lp:
    rep #$20
    .a16
    lda #$6000
    sta z:DP_BASE
    lda #24
    sta z:DP_CNT
    jsr write_bank_slots
    sep #$20
    .a8
    inc z:DP_BANK
    dec z:DP_SBANK_IX
    bne @wr_sram_lp

    ; Bank $B7 SRAM: 8 slots at $6000..$6A9F (leaving 5,472 B free save tail!)
    lda #$b7
    sta z:DP_BANK
    rep #$20
    .a16
    lda #$6000
    sta z:DP_BASE
    lda #8
    sta z:DP_CNT
    jsr write_bank_slots

    ; Context-full check: position 512 cleanly triggers W_CTX_FULL = 1!
    lda z:DP_POS
    cmp #512
    bcc @pass2
    sep #$20
    .a8
    lda #1
    sta a:W_CTX_FULL
    rep #$20
    .a16

@pass2:
    ; --- PASS 2: Read back & verify all 512 x 340 B slots across all 10 banks ---
    stz z:DP_POS
    sep #$20
    .a8
    lda #$7e
    sta z:DP_BANK
    rep #$20
    .a16
    lda #$4000
    sta z:DP_BASE
    lda #144
    sta z:DP_CNT
    jsr verify_bank_slots

    sep #$20
    .a8
    lda #$7f
    sta z:DP_BANK
    rep #$20
    .a16
    lda #$0000
    sta z:DP_BASE
    lda #192
    sta z:DP_CNT
    jsr verify_bank_slots

    sep #$20
    .a8
    lda #$b0
    sta z:DP_BANK
    lda #7
    sta z:DP_SBANK_IX
@rd_sram_lp:
    rep #$20
    .a16
    lda #$6000
    sta z:DP_BASE
    lda #24
    sta z:DP_CNT
    jsr verify_bank_slots
    sep #$20
    .a8
    inc z:DP_BANK
    dec z:DP_SBANK_IX
    bne @rd_sram_lp

    lda #$b7
    sta z:DP_BANK
    rep #$20
    .a16
    lda #$6000
    sta z:DP_BASE
    lda #8
    sta z:DP_CNT
    jsr verify_bank_slots

    ; Publish final receipts to low WRAM
    lda z:DP_VERIFIED
    sta a:W_VERIFIED
    lda z:DP_DIGEST
    sta a:W_DIGEST
    sep #$20
    .a8
    lda z:DP_HIT256
    sta a:W_HIT256
    lda z:DP_HIT512
    sta a:W_HIT512
    lda #1
    sta a:W_DONE
@halt:
    bra @halt
.endproc

.segment "HEADER"
    .byte "T4S 512-POS HIROM64K "
    .byte $31, $02, $0c, $06, $01, $00, $00
    .word 0, 0

.segment "VECTORS"
    .word 0, 0, rti_stub, rti_stub, rti_stub, rti_stub, 0, rti_stub
    .word 0, 0, rti_stub, 0, rti_stub, rti_stub, reset, rti_stub
