; The Sealed Storybook (#167): 4 instant ROM-memoized books + live 65816 wax-seal proof.
; Original 65816 assembly. Builds cleanly on both:
;   - 4 MiB FastROM HiROM ($31, cfg/hirom4m.cfg): cold book archive at $C3:0000
;   - 6 MiB FastROM ExHiROM ($35, D24, cfg/exhirom6m.cfg, -D STORYBOOK_EXHIROM):
;     hot code/font in lower FastROM ($80/$C2), cold book archive in upper
;     SlowROM ($41:0000).
;
; Aesthetic: period 1991-1995 illustrated storybook (Mode 1 BG3):
;   Field = parchment cream ($637B), Ink = storybook charcoal ($14A5),
;   Highlight = wax-seal crimson ($0C77).
; Controls (pad only):
;   LEFT/RIGHT : Select book (0..3)
;   Y          : Toggle Proof View (inspect ROM memo vs live 65816 generator)
;   A / START  : Run live 65816 recomputation -> WAX SEAL (1) or CRACKED SEAL (2)
; Mode-7 safe: zero writes to $211B-$2120 or $4202/$4203.

.p816
.smart
.include "hw.inc"
.include "ppu_init.inc"

RDNMI        = $4210
HVBJOY       = $4212
JOY1L        = $4218

FONT_BANK    = $c2          ; $C2:0000 = 50 2bpp glyphs (800 B)
SRAM_PAGE_A  = $b06000      ; Two-copy 32-byte battery SRAM seal ledger (Page A)
SRAM_PAGE_B  = $b07000      ; Two-copy 32-byte battery SRAM seal ledger (Page B)

; Direct page ($20..$4f, D=$0000)
DP_LAST_PAD  = $20          ; u16
DP_EDGE      = $22          ; u16
DP_PTR_LO    = $24          ; 24-bit pointer into cold book record
DP_PTR_HI    = $25
DP_PTR_BK    = $26
DP_PAL_ATTR  = $28          ; u16
DP_CRC       = $2a          ; u16
DP_STATE     = $2c          ; u16 live generator state
DP_TMP0      = $2e          ; u16
DP_TMP1      = $30          ; u16
DP_POS       = $32          ; u16 token position 0..15
DP_A_OK      = $34          ; u8
DP_B_OK      = $35          ; u8
DP_A_EP      = $36          ; u16
DP_B_EP      = $38          ; u16

; WRAM state ($0200..$025f; verified by storybook-check)
W_CANARY     = $01b0        ; u16 = $AC35
W_READY      = $0200        ; u8  = 1 when booted
W_BOARD_KIND = $0201        ; u8  = 4 (HiROM 4M) or 6 (ExHiROM 6M)
W_COLD_SIG   = $0202        ; u16 = $5342 ("SB") from cold archive
W_CUR_BOOK   = $0204        ; u8  = 0..3 selected book
W_PROOF_VIEW = $0205        ; u8  = 0=reading, 1=proof view
W_SEAL_STATUS = $0206       ; u8  = 0=unverified, 1=WAX SEAL, 2=CRACKED SEAL
W_MATCH_CNT  = $0207        ; u8  = 0..16 live tokens matching ROM memo
W_CRACK_POS  = $0208        ; u8  = $FF if clean, else 0..15 first mismatch pos
W_SEAL_MASK  = $0209        ; u8  = bitmask of sealed books (bits 0..3)
W_SRAM_OK    = $020a        ; u8  = 1 if cold boot restored valid SRAM page
W_SRAM_PAGE  = $020b        ; u8  = 0=none, 1=Page A chosen, 2=Page B chosen
W_HUD_DIRTY  = $020c        ; u8  = 1 triggers BG3 DMA
W_EPOCH      = $020e        ; u16 = monotonic two-copy SRAM epoch
W_PROOF_CRC  = $0210        ; u16 = CRC-16 of 16 live-computed token IDs
W_LIVE_TOK   = $0212        ; u16 = live token ID at crack (or last token)
W_MEMO_TOK   = $0214        ; u16 = ROM memo token ID at crack (or last token)
W_NMI_CNT    = $0216        ; u16 = hardware VBlank NMI count
W_BOOK_CRCS  = $0220        ; 4 x u16 = 8 B persisted proof CRCs per book

; Buffers
W_SRAM_BUF   = $0240        ; 32 B SRAM staging record
W_TITLE_BUF  = $0260        ; 32 B active book title
W_TEXT_BUF   = $0280        ; 2 x 32 B = 64 B active book page lines
W_LIVE_BUF   = $02c0        ; 16 x u16 = 32 B live-computed token IDs
W_BG3_MAP    = $1000        ; 2 KiB BG3 tilemap mirror

CANARY_VAL   = $ac35
SB_VER       = 1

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
.ifdef STORYBOOK_EXHIROM
    jml f:fast_entry
.else
    jml f:fast_entry + $800000
.endif
.endproc

marker_str:
    .byte "TOKENS4SNES-SEALED-STORYBOOK",0

.ifdef STORYBOOK_EXHIROM
.segment "FASTCODE"
.endif

.proc poll_frame
    .a8
    .i16
    rep #$20
    .a16
    lda a:W_NMI_CNT
@wait_nmi:
    cmp a:W_NMI_CNT
    beq @wait_nmi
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

; CRC-16 CCITT (init $FFFF, poly $1021) over WRAM [X .. X+Y). Result in DP_CRC.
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

; Save 32-byte two-copy battery SRAM seal record (alternates Page A / Page B by epoch LSB).
; Layout (32 B):
;   +0..+3  : "T4SB"
;   +4..+5  : W_EPOCH (u16)
;   +6      : SB_VER (1)
;   +7      : W_SEAL_MASK (bits 0..3)
;   +8..+15 : W_BOOK_CRCS[4] (4 x u16)
;   +16..+29: reserved (0)
;   +30..+31: CRC-16 over bytes 0..30
.proc save_sram_seals
    .a8
    .i16
    rep #$20
    .a16
    inc a:W_EPOCH
    sep #$20
    .a8

    lda #'T'
    sta a:W_SRAM_BUF+0
    lda #'4'
    sta a:W_SRAM_BUF+1
    lda #'S'
    sta a:W_SRAM_BUF+2
    lda #'B'
    sta a:W_SRAM_BUF+3
    rep #$20
    .a16
    lda a:W_EPOCH
    sta a:W_SRAM_BUF+4
    sep #$20
    .a8
    lda #SB_VER
    sta a:W_SRAM_BUF+6
    lda a:W_SEAL_MASK
    sta a:W_SRAM_BUF+7

    ldx #0
@cp_c:
    lda a:W_BOOK_CRCS,x
    sta a:W_SRAM_BUF+8,x
    inx
    cpx #8
    bne @cp_c

    ldx #16
@clr_r:
    stz a:W_SRAM_BUF,x
    inx
    cpx #30
    bne @clr_r

    ldx #W_SRAM_BUF
    ldy #30
    jsr crc16_wram
    rep #$20
    .a16
    lda z:DP_CRC
    sta a:W_SRAM_BUF+30
    sep #$20
    .a8

    ; Write Page A on odd epoch, Page B on even epoch (two-copy torn-write protection!)
    lda a:W_EPOCH
    and #$01
    beq @wr_b
    ldx #0
@lp_a:
    lda a:W_SRAM_BUF,x
    sta f:SRAM_PAGE_A,x
    inx
    cpx #32
    bne @lp_a
    rts
@wr_b:
    ldx #0
@lp_b:
    lda a:W_SRAM_BUF,x
    sta f:SRAM_PAGE_B,x
    inx
    cpx #32
    bne @lp_b
    rts
.endproc

; Validate W_SRAM_BUF (32 B). Returns A=1 if valid else A=0.
.proc validate_sram_buf
    .a8
    .i16
    lda a:W_SRAM_BUF+0
    cmp #'T'
    bne @no
    lda a:W_SRAM_BUF+1
    cmp #'4'
    bne @no
    lda a:W_SRAM_BUF+2
    cmp #'S'
    bne @no
    lda a:W_SRAM_BUF+3
    cmp #'B'
    bne @no
    lda a:W_SRAM_BUF+6
    cmp #SB_VER
    bne @no
    ldx #W_SRAM_BUF
    ldy #30
    jsr crc16_wram
    rep #$20
    .a16
    lda z:DP_CRC
    cmp a:W_SRAM_BUF+30
    sep #$20
    .a8
    bne @no
    lda #1
    rts
@no:
    lda #0
    rts
.endproc

; Load newer valid two-copy battery SRAM seal page (recovers cleanly if Page B is torn!).
.proc load_sram_seals
    .a8
    .i16
    stz z:DP_A_OK
    stz z:DP_B_OK
    stz a:W_SRAM_OK
    stz a:W_SRAM_PAGE

    ldx #0
@rd_a:
    lda f:SRAM_PAGE_A,x
    sta a:W_SRAM_BUF,x
    inx
    cpx #32
    bne @rd_a
    jsr validate_sram_buf
    sta z:DP_A_OK
    beq @chk_b
    rep #$20
    .a16
    lda a:W_SRAM_BUF+4
    sta z:DP_A_EP
    sep #$20
    .a8

@chk_b:
    ldx #0
@rd_b:
    lda f:SRAM_PAGE_B,x
    sta a:W_SRAM_BUF,x
    inx
    cpx #32
    bne @rd_b
    jsr validate_sram_buf
    sta z:DP_B_OK
    beq @pick
    rep #$20
    .a16
    lda a:W_SRAM_BUF+4
    sta z:DP_B_EP
    sep #$20
    .a8

@pick:
    lda z:DP_A_OK
    ora z:DP_B_OK
    bne @has_one
    rts
@has_one:
    lda z:DP_B_OK
    beq @use_a
    lda z:DP_A_OK
    beq @use_b
    rep #$20
    .a16
    lda z:DP_B_EP
    cmp z:DP_A_EP
    sep #$20
    .a8
    bcs @use_b
@use_a:
    ldx #0
@re_a:
    lda f:SRAM_PAGE_A,x
    sta a:W_SRAM_BUF,x
    inx
    cpx #32
    bne @re_a
    lda #1
    sta a:W_SRAM_PAGE
    bra @apply
@use_b:
    lda #2
    sta a:W_SRAM_PAGE
@apply:
    rep #$20
    .a16
    lda a:W_SRAM_BUF+4
    sta a:W_EPOCH
    sep #$20
    .a8
    lda a:W_SRAM_BUF+7
    sta a:W_SEAL_MASK
    ldx #0
@cp_c:
    lda a:W_SRAM_BUF+8,x
    sta a:W_BOOK_CRCS,x
    inx
    cpx #8
    bne @cp_c
    lda #1
    sta a:W_SRAM_OK
    rts
.endproc

; Set DP_PTR_LO..BK to cold record for W_CUR_BOOK (base + $0010 + book * 256).
; Cold book record layout (256 B per book):
;   +0..+31   : title (32 B)
;   +32..+95  : 2 x 32 B story lines (64 B)
;   +96..+97  : initial u16 seed
;   +98..+129 : 16 x u16 per-position mixing weights
;   +130..+161: 16 x u16 ROM-memoized 9-bit token IDs
.proc set_book_ptr
    .a8
    .i16
    lda #$10
    sta z:DP_PTR_LO
    lda a:W_CUR_BOOK
    and #$03
    sta z:DP_PTR_HI
.ifdef STORYBOOK_EXHIROM
    lda #$41
.else
    lda #$c3
.endif
    sta z:DP_PTR_BK
    rts
.endproc

; Load instant ROM-memoized book pages into WRAM display buffers.
.proc open_cur_book
    .a8
    .i16
    jsr set_book_ptr
    ldy #0
@cp_t:
    lda [DP_PTR_LO],y
    sta a:W_TITLE_BUF,y
    iny
    cpy #32
    bne @cp_t
    ldx #0
@cp_l:
    lda [DP_PTR_LO],y
    sta a:W_TEXT_BUF,x
    inx
    iny
    cpx #64
    bne @cp_l
    stz a:W_SEAL_STATUS
    stz a:W_MATCH_CNT
    lda #$ff
    sta a:W_CRACK_POS
    lda #1
    sta a:W_HUD_DIRTY
    rts
.endproc

; Live 65816 recomputation of all 16 tokens for W_CUR_BOOK, comparing bit-for-bit
; against the ROM-memoized tokens at +130..+161!
; Recurrence (exact 16-bit integer match to Rust reference, Mode-7 safe):
;   state_next = ((state << 3) ^ (state >> 5)) + weight[pos] + (pos * 17 + $0029)
;   live_tok   = state_next & $01FF
.proc verify_book_live
    .a8
    .i16
    jsr set_book_ptr

    ; Read initial 16-bit seed at +96
    rep #$20
    .a16
    ldy #96
    lda [DP_PTR_LO],y
    sta z:DP_STATE
    stz z:DP_POS
    stz a:W_LIVE_TOK
    stz a:W_MEMO_TOK
    sep #$20
    .a8
    stz a:W_MATCH_CNT
    lda #$ff
    sta a:W_CRACK_POS

@tok_lp:
    rep #$20
    .a16
    lda z:DP_POS
    cmp #16
    bcc @do_step
    jmp @done_steps

@do_step:
    ; DP_TMP0 = state << 3
    lda z:DP_STATE
    asl a
    asl a
    asl a
    sta z:DP_TMP0

    ; DP_TMP1 = state >> 5
    lda z:DP_STATE
    lsr a
    lsr a
    lsr a
    lsr a
    lsr a
    eor z:DP_TMP0
    sta z:DP_TMP0           ; (state << 3) ^ (state >> 5)

    ; Load weight[pos] at offset 98 + pos*2
    lda z:DP_POS
    asl a
    clc
    adc #98
    tay
    lda [DP_PTR_LO],y
    clc
    adc z:DP_TMP0
    sta z:DP_TMP0

    ; Add pos * 17 + $0029  (pos*17 = (pos << 4) + pos)
    lda z:DP_POS
    asl a
    asl a
    asl a
    asl a
    clc
    adc z:DP_POS
    clc
    adc #$0029
    clc
    adc z:DP_TMP0
    sta z:DP_STATE

    ; live_tok = state & $01FF
    and #$01ff
    sta z:DP_TMP0           ; DP_TMP0 = live_tok

    ; Store live_tok into W_LIVE_BUF[pos]
    lda z:DP_POS
    asl a
    tax
    lda z:DP_TMP0
    sta a:W_LIVE_BUF,x

    ; Load memo_tok[pos] at offset 130 + pos*2
    lda z:DP_POS
    asl a
    clc
    adc #130
    tay
    lda [DP_PTR_LO],y
    sta z:DP_TMP1           ; DP_TMP1 = memo_tok

    cmp z:DP_TMP0
    bne @mismatch

    sep #$20
    .a8
    inc a:W_MATCH_CNT
    bra @nx_pos

@mismatch:
    ; Record first crack position and live/memo mismatch words!
    sep #$20
    .a8
    lda a:W_CRACK_POS
    cmp #$ff
    bne @nx_pos
    lda z:DP_POS
    sta a:W_CRACK_POS
    rep #$20
    .a16
    lda z:DP_TMP0
    sta a:W_LIVE_TOK
    lda z:DP_TMP1
    sta a:W_MEMO_TOK
    sep #$20
    .a8

@nx_pos:
    rep #$20
    .a16
    inc z:DP_POS
    jmp @tok_lp

@done_steps:
    sep #$20
    .a8
    ; Compute CRC-16 over W_LIVE_BUF (32 B)
    ldx #W_LIVE_BUF
    ldy #32
    jsr crc16_wram
    rep #$20
    .a16
    lda z:DP_CRC
    sta a:W_PROOF_CRC
    sep #$20
    .a8

    lda a:W_MATCH_CNT
    cmp #16
    bne @cracked

    ; WAX SEAL! Record last token, set book bit in W_SEAL_MASK, store proof CRC, save two-copy SRAM!
    lda #1
    sta a:W_SEAL_STATUS
    lda a:W_CUR_BOOK
    and #$03
    rep #$20
    .a16
    and #$0003
    tax
    asl a
    tay
    lda a:W_PROOF_CRC
    sta a:W_BOOK_CRCS,y
    sep #$20
    .a8
    lda f:BOOK_BITS,x
    ora a:W_SEAL_MASK
    sta a:W_SEAL_MASK
    jsr save_sram_seals
    lda #1
    sta a:W_HUD_DIRTY
    rts

@cracked:
    ; CRACKED SEAL! Do NOT set seal bit, do NOT write SRAM!
    lda #2
    sta a:W_SEAL_STATUS
    lda #1
    sta a:W_HUD_DIRTY
    rts
.endproc

BOOK_BITS:
    .byte $01, $02, $04, $08

.proc map_ascii
    .a8
    .i16
    cmp #' '
    beq @sp
    cmp #'A'
    bcc @chk_dig
    cmp #'Z'+1
    bcs @sp
    sec
    sbc #'A'-1
    rts
@chk_dig:
    cmp #'0'
    bcc @chk_sym
    cmp #'9'+1
    bcs @chk_sym
    sec
    sbc #'0'-27
    rts
@chk_sym:
    cmp #':'
    beq @col
    cmp #'-'
    beq @dsh
    cmp #'*'
    beq @st
    cmp #'/'
    beq @sl
@sp:
    lda #0
    rts
@col:
    lda #37
    rts
@dsh:
    lda #38
    rts
@st:
    lda #40
    rts
@sl:
    lda #42
    rts
.endproc

.proc draw_wram_str
    .a8
    .i16
@lp:
    lda a:0,x
    beq @done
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
@done:
    rts
.endproc

.proc render_screen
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

    lda #$2400              ; wax-seal crimson highlight
    sta z:DP_PAL_ATTR
    sep #$20
    .a8
    ldx #str_hdr & $ffff
    ldy #(2*32+4)*2
    jsr draw_wram_str

    rep #$20
    .a16
    lda #$2000              ; charcoal ink
    sta z:DP_PAL_ATTR
    sep #$20
    .a8
    ldx #W_TITLE_BUF
    ldy #(6*32+4)*2
    jsr draw_wram_str

    ldx #W_TEXT_BUF
    ldy #(9*32+4)*2
    jsr draw_wram_str

    ldx #W_TEXT_BUF+32
    ldy #(11*32+4)*2
    jsr draw_wram_str

    ; Status line in crimson highlight
    rep #$20
    .a16
    lda #$2400
    sta z:DP_PAL_ATTR
    sep #$20
    .a8
    lda a:W_SEAL_STATUS
    cmp #1
    beq @st_wax
    cmp #2
    beq @st_crk
    ldx #str_memo & $ffff
    bra @st_draw
@st_wax:
    ldx #str_wax & $ffff
    bra @st_draw
@st_crk:
    ldx #str_crk & $ffff
@st_draw:
    ldy #(15*32+4)*2
    jsr draw_wram_str
    lda a:W_PROOF_VIEW
    beq @no_pv
    ldx #str_proof & $ffff
    ldy #(18*32+4)*2
    jsr draw_wram_str
@no_pv:
    rts
.endproc

.proc dma_bg3_map
    .a8
    .i16
@act:
    lda HVBJOY
    bmi @act
@blk:
    lda HVBJOY
    bpl @blk
    lda #$80
    sta VMAIN
    lda #$00
    sta VMADD
    lda #$40
    sta VMADD+1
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

.proc fast_entry
    .a8
    .i16
    phk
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
    cpx #$0200
    bne @clr
    lda #$ffff
    sta z:DP_LAST_PAD

.ifdef STORYBOOK_EXHIROM
    lda f:$410000
    sta a:W_COLD_SIG
    sep #$20
    .a8
    lda #6
    sta a:W_BOARD_KIND
.else
    lda f:$c30000
    sta a:W_COLD_SIG
    sep #$20
    .a8
    lda #4
    sta a:W_BOARD_KIND
.endif

    ; Mode 1 BG3 illustrated storybook UI
    lda #$09
    sta BGMODE
    lda #$04
    sta TM
    lda #$40
    sta BG3SC
    lda #$03
    sta BG34NBA
    stz BG3HOFS
    stz BG3HOFS
    stz BG3VOFS
    stz BG3VOFS

    ; Upload 2bpp font ($C2:0000 -> VRAM $3000)
    lda #$80
    sta VMAIN
    lda #$00
    sta VMADD
    lda #$30
    sta VMADD+1
    lda #$01
    sta a:$4300
    lda #$18
    sta a:$4301
    ldx #$0000
    stx a:$4302
    lda #FONT_BANK
    sta a:$4304
    ldx #800
    stx a:$4305
    lda #$01
    sta a:$420b

    stz CGADD
    ldx #0
@pal:
    lda a:book_pal,x
    sta CGDATA
    inx
    cpx #16
    bne @pal

    jsr load_sram_seals
    jsr open_cur_book

    lda #1
    sta a:W_READY
    jsr render_screen
    jsr dma_bg3_map
    lda #$0f
    sta INIDISP
    lda #$81
    sta NMITIMEN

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
    ; RIGHT ($0100): next book (0..3)
    lda z:DP_EDGE
    bit #$0100
    beq @chk_left
    sep #$20
    .a8
    lda a:W_CUR_BOOK
    inc a
    and #$03
    sta a:W_CUR_BOOK
    jsr open_cur_book
    rep #$20
    .a16

@chk_left:
    ; LEFT ($0200): prev book (0..3)
    lda z:DP_EDGE
    bit #$0200
    beq @chk_y
    sep #$20
    .a8
    lda a:W_CUR_BOOK
    dec a
    and #$03
    sta a:W_CUR_BOOK
    jsr open_cur_book
    rep #$20
    .a16

@chk_y:
    ; Y ($4000): toggle Proof View
    lda z:DP_EDGE
    bit #$4000
    beq @chk_verify
    sep #$20
    .a8
    lda a:W_PROOF_VIEW
    eor #$01
    sta a:W_PROOF_VIEW
    lda #1
    sta a:W_HUD_DIRTY
    rep #$20
    .a16

@chk_verify:
    ; A ($0080) or START ($1000): run live 65816 recomputation & check wax seal!
    lda z:DP_EDGE
    bit #$1080
    beq @flush
    sep #$20
    .a8
    lda #1
    sta a:W_PROOF_VIEW
    jsr verify_book_live
    rep #$20
    .a16

@flush:
    sep #$20
    .a8
    lda a:W_HUD_DIRTY
    beq @next
    jsr render_screen
    jsr dma_bg3_map
@next:
    jmp @main_loop
.endproc

; Period storybook palette: parchment ($637B), charcoal ($14A5), warm sepia ($4294), crimson ($0C77)
book_pal:
    .word $637b, $14a5, $4294, $14a5
    .word $637b, $0c77, $4294, $0c77

str_hdr:   .asciiz "THE SEALED STORYBOOK"
str_memo:  .asciiz "ROM MEMO - PRESS Y AND A"
str_wax:   .asciiz "WAX SEAL VERIFIED 16/16"
str_crk:   .asciiz "CRACKED SEAL - MISMATCH"
str_proof: .asciiz "PROOF VIEW - PRESS A TO SEAL"

.segment "HEADER"
.ifdef STORYBOOK_EXHIROM
    .byte "SEALED STORYBOOK 6M  "
    .byte $35, $02, $0d, $05, $01, $00, $00
.else
    .byte "SEALED STORYBOOK 4M  "
    .byte $31, $02, $0c, $05, $01, $00, $00
.endif
    .word $0000, $0000

.segment "VECTORS"
    .word $0000, $0000
    .word rti_stub, rti_stub, rti_stub, nmi_handler
    .word $0000, rti_stub
    .word $0000, $0000
    .word rti_stub, $0000, rti_stub, rti_stub
    .word reset, rti_stub

.ifdef STORYBOOK_EXHIROM
.segment "FASTHEADER"
    .byte "SEALED STORYBOOK 6M  "
    .byte $35, $02, $0d, $05, $01, $00, $00
    .word $0000, $0000

.segment "FASTVECTORS"
    .word $0000, $0000
    .word rti_stub, rti_stub, rti_stub, nmi_handler
    .word $0000, rti_stub
    .word $0000, $0000
    .word rti_stub, $0000, rti_stub, rti_stub
    .word reset, rti_stub
.endif
