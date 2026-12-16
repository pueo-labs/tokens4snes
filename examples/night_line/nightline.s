; Night Line (#166): phone booth at night with SPC700 Option A Formant Voice + captions.
; Original 65816 assembly. Builds cleanly on both:
;   - 4 MiB FastROM HiROM ($31, cfg/hirom4m.cfg): cold phonebook at $C3:0000
;   - 6 MiB FastROM ExHiROM ($35, D24, cfg/exhirom6m.cfg, -D NIGHTLINE_EXHIROM):
;     hot code/audio/font in lower FastROM ($80/$C1/$C2), cold phonebook in upper
;     SlowROM ($41:0000).
;
; Aesthetic: period 1991-1995 midnight phone booth (Mode 1 BG3):
;   Field = booth slate blue ($2D08), Ink = receiver ivory ($77BD),
;   Highlight = dial amber ($1EFE).
; Controls (pad only):
;   LEFT/RIGHT : Select digit 0..9
;   A / Y      : Dial digit (up to 3) / clear dial buffer
;   START      : Place call (100=Speaking Clock, 204=Harbor Baker, else Operator)
;   B          : Immediate hang-up mid-call ($FE cancel/flush -> dead silence)
;   X          : Redial last call from battery SRAM without re-dialing
;   SELECT     : Toggle captions-only mute mode ($FD mute to SPC700)
; Mode-7 safe: zero writes to $211B-$2120 or $4202/$4203.

.p816
.smart
.include "hw.inc"
.include "ppu_init.inc"

RDNMI        = $4210
HVBJOY       = $4212
JOY1L        = $4218

APU_BANK     = $c1          ; $C1:0000 = u16 len, $C1:0002.. = formant_voice bank
FONT_BANK    = $c2          ; $C2:0000 = 50 2bpp glyphs (800 B)
SRAM_LOG     = $b06000      ; 32-byte versioned call-log record in battery SRAM

; Direct page ($20..$4f, D=$0000)
DP_LAST_PAD  = $20          ; u16
DP_EDGE      = $22          ; u16
DP_EPOCH     = $24          ; u8
DP_TMP0      = $26          ; u16
DP_TMP1      = $28          ; u16
DP_PAL_ATTR  = $2a          ; u16
DP_PTR_LO    = $2c          ; 24-bit pointer into cold phonebook bank
DP_PTR_HI    = $2d
DP_PTR_BK    = $2e
DP_CRC       = $30          ; u16

; WRAM state ($0200..$025f; verified by nightline-check)
W_CANARY     = $01b0        ; u16 = $AC35
W_READY      = $0200        ; u8  = 1 when booted
W_MODE       = $0201        ; u8  = 0=idle, 1=speaking, 2=done, 3=hung_up
W_BOARD_KIND = $0202        ; u8  = 4 (HiROM 4M) or 6 (ExHiROM 6M)
W_COLD_SIG   = $0204        ; u16 = $4E4C ("NL") read from cold bank
W_DIGIT      = $0206        ; u8  = 0..9 currently highlighted digit
W_DIAL_LEN   = $0207        ; u8  = 0..3 dialed digits
W_CALLER_ID  = $0208        ; u8  = 0=Operator, 1=Speaking Clock (100), 2=Harbor Baker (204)
W_MUTED      = $0209        ; u8  = 0=audible, 1=captions-only mute
W_STREAM_LEN = $020a        ; u16 = total compiled phone events (up to 48)
W_STREAM_POS = $020c        ; u16 = next phone index to send
W_SPEAK_WAIT = $020e        ; u16 = frames until next phone
W_HUNG_UP    = $0210        ; u8  = 1 if B cut off active call
W_REDIAL_CNT = $0211        ; u8  = count of X redials without re-dialing
W_CALL_CNT   = $0212        ; u8  = total placed calls (persisted in SRAM)
W_SRAM_OK    = $0213        ; u8  = 1 if cold boot loaded valid SRAM call log
W_SRAM_ERR   = $0214        ; u8  = 1 if SRAM had bad version or bad CRC
W_HUD_DIRTY  = $0215        ; u8  = 1 triggers BG3 tilemap DMA
W_NMI_CNT    = $0216        ; u16 = hardware VBlank NMI count
W_HANG_F     = $0218        ; u16 = NMI frame of B hang-up
W_CALL_CRC   = $021a        ; u16 = CRC-16 of active caption + phone stream
W_SPOKEN_CNT = $021c        ; u16 = total phones streamed to SPC700 in active call

; Buffers
W_DIAL_BUF   = $0240        ; 4 B ASCII dialed digits + NUL
W_LOG_BUF    = $0250        ; 32 B SRAM call-log mirror
W_TITLE_BUF  = $0280        ; 32 B caller name
W_CAP_BUF    = $0300        ; 2 x 32 B = 64 B caption lines
W_PHONE_BUF  = $0360        ; up to 48 x 3 B = 144 B [phone_id, dur_ticks, f0_idx]
W_BG3_MAP    = $1000        ; 2 KiB BG3 tilemap mirror

CANARY_VAL   = $ac35
NIGHTLINE_VER = 1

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
.ifdef NIGHTLINE_EXHIROM
    jml f:fast_entry
.else
    jml f:fast_entry + $800000
.endif
.endproc

marker_str:
    .byte "TOKENS4SNES-NIGHT-LINE",0

.ifdef NIGHTLINE_EXHIROM
.segment "FASTCODE"
.endif

; Upload SPC700 Option A formant_voice bank from $C1:0000 -> ARAM $0200.
.proc upload_spc_bank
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
@wait_kick:
    cmp a:$2140
    bne @wait_kick

    rep #$20
    .a16
    lda f:$c10000
    sta z:DP_TMP0
    ldx #0
    sep #$20
    .a8
    stz z:DP_TMP1
@tx_lp:
    cpx z:DP_TMP0
    bcs @tx_done
    lda f:$c10002,x
    sta a:$2141
    lda z:DP_TMP1
    sta a:$2140
@wait_b:
    cmp a:$2140
    bne @wait_b
    inc z:DP_TMP1
    inx
    bra @tx_lp

@tx_done:
    lda #$00
    sta a:$2142
    lda #$02
    sta a:$2143
    stz a:$2141
    lda z:DP_TMP1
    clc
    adc #$02
    bne @go_nz
    inc a
@go_nz:
    sta a:$2140
@wait_boot:
    lda a:$2143
    cmp #$a5
    bne @wait_boot
    lda a:$2140
    sta z:DP_EPOCH
    rts
.endproc

; Send command to Option A formant_voice SPC700: A = cmd/phone_id, X lo = dur/arg, X hi = f0_idx.
.proc send_spc
    .a8
    .i16
    sta a:$2141
    rep #$20
    .a16
    txa
    sep #$20
    .a8
    sta a:$2142
    xba
    sta a:$2143
    lda z:DP_EPOCH
    inc a
    bne @nz
    inc a
@nz:
    sta z:DP_EPOCH
    sta a:$2140
    ldy #0
@wait_ack:
    dey
    beq @out
    cmp a:$2140
    bne @wait_ack
@out:
    rts
.endproc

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

; Save 32-byte versioned call log into battery SRAM $B0:6000.
.proc save_sram_log
    .a8
    .i16
    lda #'T'
    sta a:W_LOG_BUF+0
    lda #'4'
    sta a:W_LOG_BUF+1
    lda #'N'
    sta a:W_LOG_BUF+2
    lda #'L'
    sta a:W_LOG_BUF+3
    lda #NIGHTLINE_VER
    sta a:W_LOG_BUF+4
    lda a:W_CALLER_ID
    sta a:W_LOG_BUF+5
    lda a:W_DIAL_LEN
    sta a:W_LOG_BUF+6
    lda a:W_CALL_CNT
    sta a:W_LOG_BUF+7
    lda a:W_DIAL_BUF+0
    sta a:W_LOG_BUF+8
    lda a:W_DIAL_BUF+1
    sta a:W_LOG_BUF+9
    lda a:W_DIAL_BUF+2
    sta a:W_LOG_BUF+10
    lda a:W_CALL_CRC+0
    sta a:W_LOG_BUF+11
    lda a:W_CALL_CRC+1
    sta a:W_LOG_BUF+12
    ldx #13
@clr:
    stz a:W_LOG_BUF,x
    inx
    cpx #30
    bne @clr

    ldx #W_LOG_BUF
    ldy #30
    jsr crc16_wram
    rep #$20
    .a16
    lda z:DP_CRC
    sta a:W_LOG_BUF+30
    sep #$20
    .a8

    ldx #0
@wr:
    lda a:W_LOG_BUF,x
    sta f:SRAM_LOG,x
    inx
    cpx #32
    bne @wr
    rts
.endproc

; Load and validate battery SRAM call log; reject corrupt or bad-version fail-closed.
.proc load_sram_log
    .a8
    .i16
    ldx #0
@rd:
    lda f:SRAM_LOG,x
    sta a:W_LOG_BUF,x
    inx
    cpx #32
    bne @rd

    ; Uninitialized $FF/$00 SRAM stays clean without error flag.
    lda a:W_LOG_BUF+0
    cmp #$ff
    beq @empty
    cmp #$00
    beq @empty

    cmp #'T'
    bne @bad
    lda a:W_LOG_BUF+1
    cmp #'4'
    bne @bad
    lda a:W_LOG_BUF+2
    cmp #'N'
    bne @bad
    lda a:W_LOG_BUF+3
    cmp #'L'
    bne @bad
    lda a:W_LOG_BUF+4
    cmp #NIGHTLINE_VER
    bne @bad
    lda a:W_LOG_BUF+5
    cmp #3
    bcs @bad
    lda a:W_LOG_BUF+6
    cmp #4
    bcs @bad

    ldx #W_LOG_BUF
    ldy #30
    jsr crc16_wram
    rep #$20
    .a16
    lda z:DP_CRC
    cmp a:W_LOG_BUF+30
    sep #$20
    .a8
    bne @bad

    lda a:W_LOG_BUF+5
    sta a:W_CALLER_ID
    lda a:W_LOG_BUF+6
    sta a:W_DIAL_LEN
    lda a:W_LOG_BUF+7
    sta a:W_CALL_CNT
    lda a:W_LOG_BUF+8
    sta a:W_DIAL_BUF+0
    lda a:W_LOG_BUF+9
    sta a:W_DIAL_BUF+1
    lda a:W_LOG_BUF+10
    sta a:W_DIAL_BUF+2
    stz a:W_DIAL_BUF+3
    lda #1
    sta a:W_SRAM_OK
    stz a:W_SRAM_ERR
    rts
@empty:
    stz a:W_SRAM_OK
    stz a:W_SRAM_ERR
    rts
@bad:
    stz a:W_SRAM_OK
    lda #1
    sta a:W_SRAM_ERR
    rts
.endproc

; Resolve dialed 3-digit buffer W_DIAL_BUF -> W_CALLER_ID (1=100, 2=204, 0=Operator),
; load caller record from cold archive ($C3:0010 / $41:0010 + caller * 256), and start call!
; Cold record layout (256 B per caller):
;   +0..+31   : caller title (32 B)
;   +32..+95  : 2 x 32 B caption lines (64 B)
;   +96       : phone_count (u8, <= 48)
;   +97..+240 : phone_count * 3 B [phone_id, dur_ticks, f0_idx]
.proc place_call
    .a8
    .i16
    ; Cancel any prior SPC audio before starting a new line
    lda #$fe
    ldx #$0000
    jsr send_spc

    ; Match "100" -> 1 (Speaking Clock), "204" -> 2 (Harbor Baker), else 0 (Operator)
    lda #0
    sta a:W_CALLER_ID
    lda a:W_DIAL_LEN
    cmp #3
    bne @load_rec
    lda a:W_DIAL_BUF+0
    cmp #'1'
    bne @chk_204
    lda a:W_DIAL_BUF+1
    cmp #'0'
    bne @load_rec
    lda a:W_DIAL_BUF+2
    cmp #'0'
    bne @load_rec
    lda #1
    sta a:W_CALLER_ID
    bra @load_rec
@chk_204:
    cmp #'2'
    bne @load_rec
    lda a:W_DIAL_BUF+1
    cmp #'0'
    bne @load_rec
    lda a:W_DIAL_BUF+2
    cmp #'4'
    bne @load_rec
    lda #2
    sta a:W_CALLER_ID

@load_rec:
    ; Set 24-bit pointer to cold record: base + $0010 + caller_id * 256
    lda #$10
    sta z:DP_PTR_LO
    lda a:W_CALLER_ID
    sta z:DP_PTR_HI
.ifdef NIGHTLINE_EXHIROM
    lda #$41
.else
    lda #$c3
.endif
    sta z:DP_PTR_BK

    ; Copy 32 B title
    ldy #0
@cp_t:
    lda [DP_PTR_LO],y
    sta a:W_TITLE_BUF,y
    iny
    cpy #32
    bne @cp_t

    ; Copy 64 B captions (+32..+95 -> W_CAP_BUF)
    ldx #0
@cp_c:
    lda [DP_PTR_LO],y
    sta a:W_CAP_BUF,x
    inx
    iny
    cpx #64
    bne @cp_c

    ; Read phone_count at +96
    lda [DP_PTR_LO],y
    rep #$20
    .a16
    and #$00ff
    sta a:W_STREAM_LEN
    ; Byte count = phone_count * 3
    asl
    clc
    adc a:W_STREAM_LEN
    sta z:DP_TMP0
    sep #$20
    .a8

    iny                     ; Y = 97
    ldx #0
@clr_p:
    stz a:W_PHONE_BUF,x
    inx
    cpx #144
    bne @clr_p
    ldx #0
@cp_p:
    cpx z:DP_TMP0
    bcs @done_cp
    lda [DP_PTR_LO],y
    sta a:W_PHONE_BUF,x
    inx
    iny
    bra @cp_p

@done_cp:
    ; Compute deterministic CRC-16 over W_CAP_BUF + W_PHONE_BUF (240 B)
    ldx #W_CAP_BUF
    ldy #240
    jsr crc16_wram
    rep #$20
    .a16
    lda z:DP_CRC
    sta a:W_CALL_CRC
    stz a:W_STREAM_POS
    stz a:W_SPEAK_WAIT
    stz a:W_SPOKEN_CNT
    sep #$20
    .a8
    stz a:W_HUNG_UP
    inc a:W_CALL_CNT
    lda #1
    sta a:W_MODE            ; SPEAKING
    sta a:W_HUD_DIRTY
    rts
.endproc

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

    lda #$2400              ; dial amber highlight
    sta z:DP_PAL_ATTR
    sep #$20
    .a8
    ldx #str_hdr & $ffff
    ldy #(2*32+4)*2
    jsr draw_wram_str

    rep #$20
    .a16
    lda #$2000              ; receiver ivory
    sta z:DP_PAL_ATTR
    sep #$20
    .a8
    ldx #str_dial & $ffff
    ldy #(5*32+4)*2
    jsr draw_wram_str
    ldx #W_DIAL_BUF
    ldy #(5*32+10)*2
    jsr draw_wram_str

    ; Show active dial digit cursor + mute flag on row 6
    lda a:W_DIGIT
    clc
    adc #'0'
    jsr map_ascii
    sta a:W_BG3_MAP+(6*32+4)*2
    lda #$24
    sta a:W_BG3_MAP+(6*32+4)*2+1
    lda a:W_MUTED
    beq @not_muted
    lda #'M'
    jsr map_ascii
    sta a:W_BG3_MAP+(6*32+8)*2
    lda #$24
    sta a:W_BG3_MAP+(6*32+8)*2+1
@not_muted:

    ldx #W_TITLE_BUF
    ldy #(8*32+4)*2
    jsr draw_wram_str

    ldx #W_CAP_BUF
    ldy #(11*32+4)*2
    jsr draw_wram_str

    ldx #W_CAP_BUF+32
    ldy #(13*32+4)*2
    jsr draw_wram_str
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
    cpx #$0280
    bne @clr
    lda #$ffff
    sta z:DP_LAST_PAD

.ifdef NIGHTLINE_EXHIROM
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

    ; Mode 1 BG3 midnight phone-booth UI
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
    lda a:booth_pal,x
    sta CGDATA
    inx
    cpx #16
    bne @pal

    jsr upload_spc_bank
    jsr load_sram_log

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

    ; B ($8000): immediate hang-up mid-call ($FE cancel/flush -> dead silence)
    rep #$20
    .a16
    lda z:DP_EDGE
    bit #$8000
    beq @chk_sel
    sep #$20
    .a8
    lda a:W_MODE
    cmp #1
    bne @chk_sel8
    lda #$fe
    ldx #$0000
    jsr send_spc
    lda #1
    sta a:W_HUNG_UP
    lda #3
    sta a:W_MODE
    rep #$20
    .a16
    lda a:W_NMI_CNT
    sta a:W_HANG_F
    sep #$20
    .a8
    lda #1
    sta a:W_HUD_DIRTY
@chk_sel8:
    rep #$20
    .a16

@chk_sel:
    ; SELECT ($2000): toggle captions-only mute mode ($FD to SPC700)
    lda z:DP_EDGE
    bit #$2000
    beq @chk_x
    sep #$20
    .a8
    lda a:W_MUTED
    eor #$01
    sta a:W_MUTED
    rep #$20
    .a16
    and #$0001
    tax
    sep #$20
    .a8
    lda #$fd
    jsr send_spc
    lda #1
    sta a:W_HUD_DIRTY
    rep #$20
    .a16

@chk_x:
    ; X ($0040): redial last call from battery SRAM without re-dialing
    lda z:DP_EDGE
    bit #$0040
    beq @chk_start
    sep #$20
    .a8
    lda a:W_DIAL_LEN
    beq @chk_start8
    inc a:W_REDIAL_CNT
    jsr place_call
@chk_start8:
    rep #$20
    .a16

@chk_start:
    ; START ($1000): place call + save SRAM call log
    lda z:DP_EDGE
    bit #$1000
    beq @chk_dial
    sep #$20
    .a8
    jsr place_call
    jsr save_sram_log
    rep #$20
    .a16

@chk_dial:
    sep #$20
    .a8
    lda a:W_MODE
    cmp #1
    bne @do_dial
    jmp @step_speak

@do_dial:
    rep #$20
    .a16
    ; RIGHT ($0100): digit + 1 (0..9)
    lda z:DP_EDGE
    bit #$0100
    beq @chk_left
    sep #$20
    .a8
    lda a:W_DIGIT
    inc a
    cmp #10
    bcc @st_dr
    lda #0
@st_dr:
    sta a:W_DIGIT
    lda #1
    sta a:W_HUD_DIRTY
    rep #$20
    .a16
@chk_left:
    ; LEFT ($0200): digit - 1 (0..9)
    lda z:DP_EDGE
    bit #$0200
    beq @chk_a
    sep #$20
    .a8
    lda a:W_DIGIT
    bne @dec_d
    lda #10
@dec_d:
    dec a
    sta a:W_DIGIT
    lda #1
    sta a:W_HUD_DIRTY
    rep #$20
    .a16
@chk_a:
    ; A ($0080): append digit (up to 3)
    lda z:DP_EDGE
    bit #$0080
    beq @chk_y
    sep #$20
    .a8
    lda a:W_DIAL_LEN
    cmp #3
    bcs @chk_y8
    rep #$20
    .a16
    and #$0003
    tax
    sep #$20
    .a8
    lda a:W_DIGIT
    clc
    adc #'0'
    sta a:W_DIAL_BUF,x
    stz a:W_DIAL_BUF+1,x
    inc a:W_DIAL_LEN
    lda #1
    sta a:W_HUD_DIRTY
@chk_y8:
    rep #$20
    .a16
@chk_y:
    ; Y ($4000): clear dial buffer
    lda z:DP_EDGE
    bit #$4000
    beq @finish_frame
    sep #$20
    .a8
    stz a:W_DIAL_LEN
    stz a:W_DIAL_BUF+0
    stz a:W_DIAL_BUF+1
    stz a:W_DIAL_BUF+2
    stz a:W_DIAL_BUF+3
    lda #1
    sta a:W_HUD_DIRTY
    bra @flush_hud

@step_speak:
    .a8
    rep #$20
    .a16
    lda a:W_SPEAK_WAIT
    beq @send_phone
    dec a:W_SPEAK_WAIT
    bra @finish_frame
@send_phone:
    lda a:W_STREAM_POS
    cmp a:W_STREAM_LEN
    bcc @emit_p
    sep #$20
    .a8
    lda #2                  ; call DONE cleanly
    sta a:W_MODE
    lda #1
    sta a:W_HUD_DIRTY
    bra @flush_hud
@emit_p:
    .a16
    asl
    clc
    adc a:W_STREAM_POS
    tax
    sep #$20
    .a8
    lda a:W_PHONE_BUF+2,x   ; f0_idx
    xba
    lda a:W_PHONE_BUF+1,x   ; dur_ticks
    rep #$20
    .a16
    tay
    sep #$20
    .a8
    lda a:W_PHONE_BUF+0,x   ; phone_id
    tyx
    jsr send_spc
    rep #$20
    .a16
    inc a:W_STREAM_POS
    inc a:W_SPOKEN_CNT
    lda #3
    sta a:W_SPEAK_WAIT
    sep #$20
    .a8
    bra @flush_hud

@finish_frame:
    sep #$20
    .a8
@flush_hud:
    lda a:W_HUD_DIRTY
    beq @next_f
    jsr render_screen
    jsr dma_bg3_map
@next_f:
    jmp @main_loop
.endproc

; Period midnight phone-booth palette: slate ($2D08), ivory ($77BD), dark slate ($1864), amber ($1EFE)
booth_pal:
    .word $2d08, $77bd, $1864, $77bd
    .word $2d08, $1efe, $1864, $1efe

str_hdr:  .asciiz "NIGHT LINE PHONE BOOTH"
str_dial: .asciiz "DIAL:"

.segment "HEADER"
.ifdef NIGHTLINE_EXHIROM
    .byte "NIGHT LINE 6M        "
    .byte $35, $02, $0d, $05, $01, $00, $00
.else
    .byte "NIGHT LINE 4M        "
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

.ifdef NIGHTLINE_EXHIROM
.segment "FASTHEADER"
    .byte "NIGHT LINE 6M        "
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
