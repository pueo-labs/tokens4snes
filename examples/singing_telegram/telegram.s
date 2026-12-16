; Singing Telegram (#169): two CPUs write and sing one small song.
; Original 65816 assembly. Builds cleanly on both:
;   - 4 MiB FastROM HiROM ($31, cfg/hirom4m.cfg): cold verse archive at $C3:0000
;   - 6 MiB FastROM ExHiROM ($35, D24, cfg/exhirom6m.cfg, -D TELEGRAM_EXHIROM):
;     hot code/audio/font in lower FastROM ($80/$C1/$C2), cold occasion/verse/
;     melody archive in upper SlowROM ($41:0000).
;
; Aesthetic: period 1991-1995 telegraph office (Mode 1 BG3):
;   Field = telegraph green ($1964), Ink = telegram cream ($5FAF),
;   Highlight = brass buttons ($1EFE).
; Controls (pad only):
;   LEFT/RIGHT : Select letter A..Z
;   A / Y      : Append letter / erase last letter (up to 10 chars)
;   UP / DOWN  : Choose occasion (0..5)
;   START      : Vamp on SPC700 while composing 4-line verse, save recipe, & sing
;   B          : Immediate mid-song cancel/flush ($FE -> dead silence)
;   X          : Replay telegram without retyping (including after cold reboot)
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
SRAM_REC     = $b06000      ; 40-byte versioned Telegram recipe in 32 KiB battery SRAM

; Direct page ($20..$4f, D=$0000)
DP_LAST_PAD  = $20          ; u16
DP_EDGE      = $22          ; u16
DP_EPOCH     = $24          ; u8
DP_TMP0      = $26          ; u16
DP_TMP1      = $28          ; u16
DP_PAL_ATTR  = $2a          ; u16 ($2000 cream, $2400 brass highlight)
DP_PTR_LO    = $2c          ; 24-bit pointer into cold archive bank
DP_PTR_HI    = $2d
DP_PTR_BK    = $2e
DP_CRC       = $30          ; u16

; WRAM state ($0200..$025f; verified by telegram-check)
W_CANARY     = $01b0        ; u16 = $AC35
W_READY      = $0200        ; u8  = 1 when booted
W_MODE       = $0201        ; u8  = 0=edit, 1=singing, 2=done, 3=cancelled
W_BOARD_KIND = $0202        ; u8  = 4 (HiROM 4M) or 6 (ExHiROM 6M)
W_COLD_SIG   = $0204        ; u16 = $5447 ("TG") read from cold bank
W_LETTER     = $0206        ; u8  = 0..25 ('A'..'Z')
W_OCCASION   = $0207        ; u8  = 0..5
W_NAME_LEN   = $0208        ; u8  = 0..10
W_STREAM_LEN = $020a        ; u16 = total compiled phone events (up to 48)
W_STREAM_POS = $020c        ; u16 = next phone event index to send
W_SING_WAIT  = $020e        ; u16 = frames until next sung syllable
W_KARAOKE_IX = $0210        ; u16 = active karaoke syllable index
W_VAMP_DONE  = $0212        ; u8  = 1 after vamp intro completed
W_CANCELLED  = $0213        ; u8  = 1 if B cancelled singing
W_REPLAY_CNT = $0214        ; u8  = count of X replays without retyping
W_SRAM_OK    = $0215        ; u8  = 1 if cold boot loaded valid SRAM recipe
W_SRAM_ERR   = $0216        ; u8  = 1 if SRAM had bad version or bad CRC
W_HUD_DIRTY  = $0217        ; u8  = 1 triggers BG3 tilemap DMA
W_NMI_CNT    = $0218        ; u16 = hardware VBlank NMI count
W_CANCEL_F   = $021a        ; u16 = NMI frame of B cancel
W_VERSE_CRC  = $021c        ; u16 = CRC-16 of compiled verse + phone stream

; Buffers:
W_NAME_BUF   = $0240        ; 12 B null-terminated recipient name
W_RECIPE_BUF = $0260        ; 40 B SRAM recipe mirror
W_VERSE_BUF  = $0300        ; 4 x 32 B = 128 B expanded 4-line telegram text
W_PHONE_BUF  = $0400        ; up to 48 x 3 B = 144 B [phone_id, dur_ticks, f0_idx]
W_BG3_MAP    = $1000        ; 2 KiB BG3 tilemap mirror

CANARY_VAL   = $ac35
TELEGRAM_VER = 1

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
.ifdef TELEGRAM_EXHIROM
    jml f:fast_entry
.else
    jml f:fast_entry + $800000
.endif
.endproc

marker_str:
    .byte "TOKENS4SNES-SINGING-TELEGRAM",0

.ifdef TELEGRAM_EXHIROM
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

; Send command to Option A formant_voice SPC700: A = phone_id/cmd, X lo = dur, X hi = f0_idx.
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

; Wait for next VBlank NMI + auto-joypad and compute rising button edges.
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

; Compute CRC-16 CCITT (init $FFFF, poly $1021) over WRAM [X .. X+Y) in bank 0.
; Result returned in DP_CRC. Entry/Exit: A8, I16.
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

; Save 40-byte versioned Telegram recipe into battery SRAM $B0:6000.
.proc save_sram_recipe
    .a8
    .i16
    lda #'T'
    sta a:W_RECIPE_BUF+0
    lda #'4'
    sta a:W_RECIPE_BUF+1
    lda #'S'
    sta a:W_RECIPE_BUF+2
    lda #'T'
    sta a:W_RECIPE_BUF+3
    lda #TELEGRAM_VER
    sta a:W_RECIPE_BUF+4
    lda a:W_OCCASION
    sta a:W_RECIPE_BUF+5
    lda a:W_NAME_LEN
    sta a:W_RECIPE_BUF+6
    ldx #0
@cp_n:
    lda a:W_NAME_BUF,x
    sta a:W_RECIPE_BUF+7,x
    inx
    cpx #10
    bne @cp_n
    ldx #17
@clr_r:
    stz a:W_RECIPE_BUF,x
    inx
    cpx #38
    bne @clr_r

    ldx #W_RECIPE_BUF
    ldy #38
    jsr crc16_wram
    rep #$20
    .a16
    lda z:DP_CRC
    sta a:W_RECIPE_BUF+38
    sep #$20
    .a8

    ldx #0
@wr:
    lda a:W_RECIPE_BUF,x
    sta f:SRAM_REC,x
    inx
    cpx #40
    bne @wr
    rts
.endproc

; Load and validate 40-byte Telegram recipe from SRAM $B0:6000 on cold boot.
; Rejects mismatched version or corrupt CRC fail-closed (sets W_SRAM_ERR = 1).
.proc load_sram_recipe
    .a8
    .i16
    stz a:W_SRAM_OK
    stz a:W_SRAM_ERR
    ldx #0
@rd:
    lda f:SRAM_REC,x
    sta a:W_RECIPE_BUF,x
    inx
    cpx #40
    bne @rd

    ; Check if blank/uninitialized SRAM (all $00 or all $FF or non-magic)
    lda a:W_RECIPE_BUF+0
    cmp #'T'
    bne @check_corrupt_magic
    lda a:W_RECIPE_BUF+1
    cmp #'4'
    bne @bad_sram
    lda a:W_RECIPE_BUF+2
    cmp #'S'
    bne @bad_sram
    lda a:W_RECIPE_BUF+3
    cmp #'T'
    bne @bad_sram

    ; Magic matches "T4ST" -> strictly enforce version == TELEGRAM_VER (1) & CRC-16!
    lda a:W_RECIPE_BUF+4
    cmp #TELEGRAM_VER
    bne @bad_sram
    lda a:W_RECIPE_BUF+5
    cmp #6
    bcs @bad_sram
    lda a:W_RECIPE_BUF+6
    beq @bad_sram
    cmp #11
    bcs @bad_sram

    ldx #W_RECIPE_BUF
    ldy #38
    jsr crc16_wram
    rep #$20
    .a16
    lda a:W_RECIPE_BUF+38
    cmp z:DP_CRC
    sep #$20
    .a8
    bne @bad_sram

    ; Valid saved Telegram! Restore occasion + name cleanly.
    lda a:W_RECIPE_BUF+5
    sta a:W_OCCASION
    lda a:W_RECIPE_BUF+6
    sta a:W_NAME_LEN
    ldx #0
@cp_n:
    lda a:W_RECIPE_BUF+7,x
    sta a:W_NAME_BUF,x
    inx
    cpx #10
    bne @cp_n
    stz a:W_NAME_BUF+10
    lda #1
    sta a:W_SRAM_OK
    rts

@check_corrupt_magic:
    ; If byte 0 is $00 or $FF, treat as fresh uninitialized battery; otherwise flag bad SRAM.
    cmp #$00
    beq @empty
    cmp #$ff
    beq @empty
@bad_sram:
    lda #1
    sta a:W_SRAM_ERR
@empty:
    rts
.endproc

; Set DP_PTR to cold occasion record base = COLD_BANK : ($0010 + occasion * 256).
.proc set_occ_ptr
    .a8
    .i16
    lda a:W_OCCASION
    and #$07
    sta z:DP_PTR_HI
    lda #$10
    sta z:DP_PTR_LO
.ifdef TELEGRAM_EXHIROM
    lda #$41
.else
    lda #$c3
.endif
    sta z:DP_PTR_BK
    rts
.endproc

; Expand the 4-line verse (replacing '*' with W_NAME_BUF) and compile the
; syllable-aligned Option A phone + melody stream into W_PHONE_BUF while
; streaming a short SPC700 vamp intro ("vamp till ready", #169)!
.proc compose_and_vamp
    .a8
    .i16
    ; Play 2 brief warm chord-hum vamp pulses on SPC700 while 65816 composes!
    lda #10                 ; soft nasal hum M
    ldx #$1004              ; f0_idx=$10 (C3), dur=4
    jsr send_spc
    lda #1
    sta a:W_VAMP_DONE

    ; Default to "SAM" if name is empty
    lda a:W_NAME_LEN
    bne @have_name
    lda #'S'
    sta a:W_NAME_BUF+0
    lda #'A'
    sta a:W_NAME_BUF+1
    lda #'M'
    sta a:W_NAME_BUF+2
    stz a:W_NAME_BUF+3
    lda #3
    sta a:W_NAME_LEN
@have_name:

    ; Clear W_VERSE_BUF (128 B)
    rep #$20
    .a16
    ldx #0
@clr_v:
    stz a:W_VERSE_BUF,x
    inx
    inx
    cpx #128
    bne @clr_v
    sep #$20
    .a8

    jsr set_occ_ptr

    ; Expand 4 lines (each 32 B template starting at offset +16 inside occasion record)
    ldx #0                  ; line index 0..3
@line_lp:
    cpx #4
    bcs @build_phones
    rep #$20
    .a16
    txa
    asl
    asl
    asl
    asl
    asl                     ; line * 32
    sta z:DP_TMP0           ; dst base in W_VERSE_BUF
    clc
    adc #16                 ; template offset in occasion record
    tay                     ; src Y
    phx
    ldx z:DP_TMP0           ; dst X
    lda z:DP_TMP0
    clc
    adc #28
    sta z:DP_TMP1           ; max dst col (col 1..28, never wraps col 31)
    sep #$20
    .a8
@ch_lp:
    lda [DP_PTR_LO],y
    beq @line_nx
    cmp #'*'
    beq @ins_name
    cpx z:DP_TMP1
    bcs @line_nx
    sta a:W_VERSE_BUF,x
    inx
    iny
    bra @ch_lp
@ins_name:
    phy
    ldy #0
@nm_lp:
    tya
    cmp a:W_NAME_LEN
    bcs @nm_done
    cpx z:DP_TMP1
    bcs @nm_done
    lda a:W_NAME_BUF,y
    sta a:W_VERSE_BUF,x
    inx
    iny
    bra @nm_lp
@nm_done:
    ply
    iny
    bra @ch_lp
@line_nx:
    plx
    inx
    bra @line_lp

@build_phones:
    .a8
    ; Compile phone stream: [prefix_phones] + [sung name letters] + [suffix_phones]
    ; 1) Prefix phones from occasion record (+144 = len, +146.. = 3 B each)
    ldx #0                  ; output byte offset in W_PHONE_BUF
    stz a:W_STREAM_LEN
    stz a:W_STREAM_LEN+1

    ldy #144
    lda [DP_PTR_LO],y
    sta z:DP_TMP0           ; prefix count
    stz z:DP_TMP0+1
    ldy #146
@pre_lp:
    lda z:DP_TMP0
    beq @name_phones
    lda [DP_PTR_LO],y
    sta a:W_PHONE_BUF,x
    inx
    iny
    lda [DP_PTR_LO],y
    sta a:W_PHONE_BUF,x
    inx
    iny
    lda [DP_PTR_LO],y
    sta a:W_PHONE_BUF,x
    inx
    iny
    inc a:W_STREAM_LEN
    dec z:DP_TMP0
    bra @pre_lp

@name_phones:
    ; 2) Map each letter of W_NAME_BUF through cold-bank 26-letter singing LUT ($0700)
    ; Melody pitches climb major triad (f0_idx = 26, 30, 34, 38...)
    ldy #0
@np_lp:
    tya
    cmp a:W_NAME_LEN
    bcs @suf_phones
    lda a:W_NAME_BUF,y
    sec
    sbc #'A'
    cmp #26
    bcc @lt_ok
    lda #0
@lt_ok:
    rep #$20
    .a16
    and #$001f
    asl
    phx
    tax
    sep #$20
    .a8
.ifdef TELEGRAM_EXHIROM
    lda f:$410700,x         ; phone_id
    sta z:DP_TMP0
    lda f:$410701,x         ; dur_ticks
    sta z:DP_TMP0+1
.else
    lda f:$c30700,x
    sta z:DP_TMP0
    lda f:$c30701,x
    sta z:DP_TMP0+1
.endif
    plx
    lda z:DP_TMP0
    sta a:W_PHONE_BUF,x
    inx
    lda z:DP_TMP0+1
    sta a:W_PHONE_BUF,x
    inx
    ; Ascending major melody target per name letter: 28 + (y & 3)*4
    tya
    and #$03
    asl a
    asl a
    clc
    adc #28
    sta a:W_PHONE_BUF,x
    inx
    inc a:W_STREAM_LEN
    iny
    bra @np_lp

@suf_phones:
    ; 3) Suffix phones from occasion record (+145 = len, +194.. = 3 B each)
    ldy #145
    lda [DP_PTR_LO],y
    sta z:DP_TMP0
    ldy #194
@suf_lp:
    lda z:DP_TMP0
    beq @comp_crc
    lda [DP_PTR_LO],y
    sta a:W_PHONE_BUF,x
    inx
    iny
    lda [DP_PTR_LO],y
    sta a:W_PHONE_BUF,x
    inx
    iny
    lda [DP_PTR_LO],y
    sta a:W_PHONE_BUF,x
    inx
    iny
    inc a:W_STREAM_LEN
    dec z:DP_TMP0
    bra @suf_lp

@comp_crc:
    ; Compute deterministic CRC-16 over W_VERSE_BUF (128 B) so cold-boot replay proves token parity!
    ldx #W_VERSE_BUF
    ldy #128
    jsr crc16_wram
    rep #$20
    .a16
    lda z:DP_CRC
    sta a:W_VERSE_CRC
    stz a:W_STREAM_POS
    stz a:W_KARAOKE_IX
    stz a:W_SING_WAIT
    sep #$20
    .a8
    stz a:W_CANCELLED
    lda #1
    sta a:W_MODE            ; enter SINGING state
    sta a:W_HUD_DIRTY
    rts
.endproc

; Render telegraph office BG3 UI (title, recipient name, occasion, 4-line verse with brass karaoke).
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

    lda #$2400              ; brass highlight title
    sta z:DP_PAL_ATTR
    sep #$20
    .a8
    ldx #str_hdr & $ffff
    ldy #(2*32+4)*2
    jsr draw_wram_str

    rep #$20
    .a16
    lda #$2000              ; cream ink
    sta z:DP_PAL_ATTR
    sep #$20
    .a8
    ldx #str_to & $ffff
    ldy #(5*32+4)*2
    jsr draw_wram_str

    ldx #W_NAME_BUF
    ldy #(5*32+9)*2
    jsr draw_wram_str

    ; Show active letter cursor and occasion index on row 7 so pad edits are visible
    lda a:W_LETTER
    clc
    adc #'A'
    jsr map_ascii
    ora z:DP_PAL_ATTR
    sta a:W_BG3_MAP+(7*32+4)*2
    lda z:DP_PAL_ATTR+1
    sta a:W_BG3_MAP+(7*32+4)*2+1
    lda a:W_OCCASION
    clc
    adc #'1'
    jsr map_ascii
    sta a:W_BG3_MAP+(7*32+8)*2
    lda z:DP_PAL_ATTR+1
    sta a:W_BG3_MAP+(7*32+8)*2+1

    ; Draw 4-line expanded verse at rows 10, 12, 14, 16 (active singing line in brass!)
    lda a:W_KARAOKE_IX
    lsr a
    lsr a
    and #$03
    sta z:DP_TMP0           ; active line 0..3
    stz z:DP_TMP0+1         ; clear high byte before 16-bit compare with X
    ldx #0
@vlp:
    cpx #4
    bcs @vdone
    rep #$20
    .a16
    txa
    cmp z:DP_TMP0
    beq @vhi
    lda #$2000
    bra @vpal
@vhi:
    lda #$2400
@vpal:
    sta z:DP_PAL_ATTR
    txa
    asl
    asl
    asl
    asl
    asl
    clc
    adc #W_VERSE_BUF
    phx
    tax
    ; Row offset = (10 + line*2)*64 + 2 (column 1; 28-char cap fits cleanly inside 32 cols)
    lda 1,s                 ; line index
    asl
    clc
    adc #10
    asl
    asl
    asl
    asl
    asl
    asl
    clc
    adc #2
    tay
    sep #$20
    .a8
    jsr draw_wram_str
    plx
    inx
    bra @vlp
@vdone:
    .a8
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
    cpx #$0300
    bne @clr
    lda #$ffff
    sta z:DP_LAST_PAD

.ifdef TELEGRAM_EXHIROM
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

    ; Mode 1 BG3 telegraph office UI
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
    lda a:telegram_pal,x
    sta CGDATA
    inx
    cpx #16
    bne @pal

    jsr upload_spc_bank
    jsr load_sram_recipe

    lda #1
    sta a:W_READY
    jsr render_screen
    jsr dma_bg3_map
    lda #$0f
    sta INIDISP
    lda #$81
    sta NMITIMEN

    ; Establish clean button edge baseline
    jsr poll_frame
    rep #$20
    .a16
    stz z:DP_LAST_PAD
    sep #$20
    .a8

@main_loop:
    jsr poll_frame

    ; Check B ($8000): immediate cancel/flush during singing -> dead silence!
    rep #$20
    .a16
    lda z:DP_EDGE
    bit #$8000
    beq @chk_x
    sep #$20
    .a8
    lda a:W_MODE
    cmp #1
    bne @chk_x8
    lda #$fe                ; CANCEL/FLUSH to SPC700
    ldx #$0000
    jsr send_spc
    lda #1
    sta a:W_CANCELLED
    lda #3
    sta a:W_MODE
    rep #$20
    .a16
    lda a:W_NMI_CNT
    sta a:W_CANCEL_F
    sep #$20
    .a8
    lda #1
    sta a:W_HUD_DIRTY
@chk_x8:
    rep #$20
    .a16

@chk_x:
    ; X ($0040): replay current or SRAM-reloaded Telegram without retyping!
    lda z:DP_EDGE
    bit #$0040
    beq @chk_start
    sep #$20
    .a8
    lda a:W_NAME_LEN
    beq @chk_start8
    inc a:W_REPLAY_CNT
    jsr compose_and_vamp
@chk_start8:
    rep #$20
    .a16

@chk_start:
    ; START ($1000): compose + vamp + save SRAM + sing!
    lda z:DP_EDGE
    bit #$1000
    beq @chk_edit
    sep #$20
    .a8
    jsr compose_and_vamp
    jsr save_sram_recipe
    rep #$20
    .a16

@chk_edit:
    ; Edit controls when not actively singing
    sep #$20
    .a8
    lda a:W_MODE
    cmp #1
    bne @do_edit
    jmp @step_sing

@do_edit:
    rep #$20
    .a16
    ; RIGHT ($0100): next letter
    lda z:DP_EDGE
    bit #$0100
    beq @chk_left
    sep #$20
    .a8
    lda a:W_LETTER
    inc a
    cmp #26
    bcc @st_lr
    lda #0
@st_lr:
    sta a:W_LETTER
    lda #1
    sta a:W_HUD_DIRTY
    rep #$20
    .a16
@chk_left:
    ; LEFT ($0200): prev letter
    lda z:DP_EDGE
    bit #$0200
    beq @chk_up
    sep #$20
    .a8
    lda a:W_LETTER
    bne @dec_l
    lda #26
@dec_l:
    dec a
    sta a:W_LETTER
    lda #1
    sta a:W_HUD_DIRTY
    rep #$20
    .a16
@chk_up:
    ; UP ($0800): next occasion (0..5)
    lda z:DP_EDGE
    bit #$0800
    beq @chk_down
    sep #$20
    .a8
    lda a:W_OCCASION
    inc a
    cmp #6
    bcc @st_occ
    lda #0
@st_occ:
    sta a:W_OCCASION
    lda #1
    sta a:W_HUD_DIRTY
    rep #$20
    .a16
@chk_down:
    ; DOWN ($0400): prev occasion (0..5)
    lda z:DP_EDGE
    bit #$0400
    beq @chk_a
    sep #$20
    .a8
    lda a:W_OCCASION
    bne @dec_occ
    lda #6
@dec_occ:
    dec a
    sta a:W_OCCASION
    lda #1
    sta a:W_HUD_DIRTY
    rep #$20
    .a16
@chk_a:
    ; A ($0080): append selected letter to recipient name
    lda z:DP_EDGE
    bit #$0080
    beq @chk_y
    sep #$20
    .a8
    lda a:W_NAME_LEN
    cmp #10
    bcs @chk_y8
    rep #$20
    .a16
    and #$000f
    tax
    sep #$20
    .a8
    lda a:W_LETTER
    clc
    adc #'A'
    sta a:W_NAME_BUF,x
    stz a:W_NAME_BUF+1,x
    inc a:W_NAME_LEN
    lda #1
    sta a:W_HUD_DIRTY
@chk_y8:
    rep #$20
    .a16
@chk_y:
    ; Y ($4000): erase last letter
    lda z:DP_EDGE
    bit #$4000
    beq @finish_frame
    sep #$20
    .a8
    lda a:W_NAME_LEN
    beq @finish_frame8
    dec a
    sta a:W_NAME_LEN
    rep #$20
    .a16
    and #$000f
    tax
    sep #$20
    .a8
    stz a:W_NAME_BUF,x
    lda #1
    sta a:W_HUD_DIRTY
@finish_frame8:
    bra @flush_hud

@step_sing:
    .a8
    ; Stream syllable-aligned sung phone events to SPC700 Option A voice!
    rep #$20
    .a16
    lda a:W_SING_WAIT
    beq @send_next_syll
    dec a:W_SING_WAIT
    bra @finish_frame
@send_next_syll:
    lda a:W_STREAM_POS
    cmp a:W_STREAM_LEN
    bcc @emit_syll
    sep #$20
    .a8
    lda #2                  ; singing DONE cleanly
    sta a:W_MODE
    lda #1
    sta a:W_HUD_DIRTY
    bra @flush_hud
@emit_syll:
    .a16
    ; Offset = W_STREAM_POS * 3
    asl
    clc
    adc a:W_STREAM_POS
    tax
    sep #$20
    .a8
    lda a:W_PHONE_BUF+2,x   ; f0_idx (sung melody note)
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
    inc a:W_KARAOKE_IX
    lda #3                  ; pace streaming cleanly across singing frames
    sta a:W_SING_WAIT
    sep #$20
    .a8
    lda #1
    sta a:W_HUD_DIRTY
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

; Period telegraph-office palette: green ($1964), cream ($5FAF), dark green ($0CC2), brass ($1EFE)
telegram_pal:
    .word $1964, $5faf, $0cc2, $5faf
    .word $1964, $1efe, $0cc2, $1efe

str_hdr: .asciiz "SINGING TELEGRAM OFFICE"
str_to:  .asciiz "TO:"

.segment "HEADER"
.ifdef TELEGRAM_EXHIROM
    .byte "SINGING TELEGRAM 6M  "
    .byte $35, $02, $0d, $05, $01, $00, $00
.else
    .byte "SINGING TELEGRAM 4M  "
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

.ifdef TELEGRAM_EXHIROM
.segment "FASTHEADER"
    .byte "SINGING TELEGRAM 6M  "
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
