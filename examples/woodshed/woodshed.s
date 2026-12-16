; Woodshed (#161, #152): practice-room blues trio living in the SPC700.
; Original 65816 assembly. Builds cleanly on both:
;   - 4 MiB FastROM HiROM ($31, cfg/hirom4m.cfg): cold archive at $C3:0000
;   - 6 MiB FastROM ExHiROM ($35, D24, cfg/exhirom6m.cfg, -D WOODSHED_EXHIROM):
;     hot code/audio/font in lower FastROM ($80/$C1/$C2), cold chart/style
;     archive in upper SlowROM ($41:0000).
;
; Aesthetic: period 1991-1995 SNES Mode 1 BG3 chart room:
;   Field = warm wood brown ($0CA8), Ink = chart-paper cream ($5B9E),
;   Highlight = amber valve glow ($1ADF).
; Controls:
;   UP / DOWN : Tempo preset (96 / 120 / 144 / 160 BPM, commits at bar line)
;   SELECT    : Toggle generative SPC700 model ON vs authored loop control
;   L / R     : Cue bar-line fill (L) or stop-time break (R)
;   A / X / Y / B : Play pad solo blues notes (Voice 5 vibe) + cue trading fours
;   START     : Restart seeded 12-bar blues in F
; Mode-7 safe: zero writes to $211B-$2120 or $4202/$4203.

.p816
.smart
.include "hw.inc"
.include "ppu_init.inc"

RDNMI        = $4210
HVBJOY       = $4212
JOY1L        = $4218

APU_BANK     = $c1          ; $C1:0000 = u16 len, $C1:0002.. = SPC700 image for ARAM $0200
FONT_BANK    = $c2          ; $C2:0000 = 50 2bpp glyphs (800 B)

; Direct page ($20..$4f, D=$0000)
DP_LAST_PAD  = $20          ; u16
DP_EDGE      = $22          ; u16
DP_EPOCH     = $24          ; u8
DP_TMP0      = $26          ; u16
DP_TMP1      = $28          ; u16
DP_PAL_ATTR  = $2a          ; u16 ($2000 cream, $2400 amber highlight)
DP_ROW_OFF   = $2c          ; u16

; WRAM telemetry & status ($0200..$023f; verified by woodshed-check)
W_CANARY     = $01b0        ; u16 = $AC35
W_READY      = $0200        ; u8  = 1 when booted & trio started
W_PLAYING    = $0201        ; u8  = 1 while transport active
W_MODEL_ON   = $0202        ; u8  = 1 generative, 0 authored loop control
W_TEMPO_IDX  = $0203        ; u8  = 0..3 (96/120/144/160 BPM)
W_BAR_BEAT   = $0204        ; u8  = latest SPC $2141 (bar<<2 | beat)
W_CELL_FLAGS = $0205        ; u8  = latest SPC $2142 (model/trade/fill/bass_cell)
W_LAST_BEAT  = $0206        ; u8  = latest SPC $2143 monotonic beat_seq
W_HUD_DIRTY  = $0207        ; u8  = 1 triggers BG3 tilemap DMA
W_LOG_COUNT  = $0208        ; u16 = number of logged beats (0..256)
W_NMI_CNT    = $020a        ; u16 = hardware VBlank NMI count
W_WORK_CNT   = $020c        ; u16 = heavy 65816 compute rounds completed
W_WORK_CRC   = $020e        ; u16 = deterministic compute workload checksum
W_BOARD_KIND = $0210        ; u8  = 4 (HiROM 4M) or 6 (ExHiROM 6M)
W_COLD_SIG   = $0212        ; u16 = signature read from cold bank ($C3 or $41)
W_FILL_SENT  = $0214        ; u8  = count of L/R cues sent
W_SOLO_SENT  = $0215        ; u8  = count of pad solo calls sent

; 64-byte neural-style heavy compute state ($0300..$033f)
W_STATE      = $0300
; 256-entry beat telemetry ring ($0400..$07ff: 4 B each = [beat_seq, bar_beat, cell_flags, nmi_lo])
W_BEAT_LOG   = $0400
; BG3 32x32 tilemap mirror ($1000..$17ff)
W_BG3_MAP    = $1000

CANARY_VAL   = $ac35

.segment "CODE"

.proc rti_stub
    rti
.endproc

; Hardware VBlank NMI: increments W_NMI_CNT and captures SPC700 beat telemetry
; immediately on VBlank even while the main 65816 loop executes heavy compute.
; No JSR inside NMI (passes sfc::preflight static NMI trace).
.proc nmi_handler
    php
    rep #$30
    .a16
    .i16
    pha
    phx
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
    sep #$20
    .a8
    lda a:W_PLAYING
    beq @nmi_done
    lda a:$2143
    cmp a:W_LAST_BEAT
    beq @nmi_done
    sta a:W_LAST_BEAT
    lda a:$2141
    sta a:W_BAR_BEAT
    lda a:$2142
    sta a:W_CELL_FLAGS
    lda #1
    sta a:W_HUD_DIRTY
    rep #$20
    .a16
    lda a:W_LOG_COUNT
    cmp #256
    bcs @nmi_done
    asl
    asl
    tax
    sep #$20
    .a8
    lda a:W_LAST_BEAT
    sta a:W_BEAT_LOG+0,x
    lda a:W_BAR_BEAT
    sta a:W_BEAT_LOG+1,x
    lda a:W_CELL_FLAGS
    sta a:W_BEAT_LOG+2,x
    lda a:W_NMI_CNT
    sta a:W_BEAT_LOG+3,x
    rep #$20
    .a16
    inc a:W_LOG_COUNT
@nmi_done:
    rep #$30
    .a16
    .i16
    plb
    plx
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
.ifdef WOODSHED_EXHIROM
    jml f:fast_entry
.else
    jml f:fast_entry + $800000
.endif
.endproc

marker_str:
    .byte "TOKENS4SNES-WOODSHED-TRIO",0

.ifdef WOODSHED_EXHIROM
.segment "FASTCODE"
.endif

; Upload SPC700 Woodshed driver + 2 KiB resident model + BRR pack from $C1:0000 -> ARAM $0200.
.proc upload_spc_bank
    .a8
    .i16
    ; Wait for IPL ready ($AA, $BB on $2140, $2141).
@wait_ipl:
    lda a:$2140
    cmp #$aa
    bne @wait_ipl
    lda a:$2141
    cmp #$bb
    bne @wait_ipl

    ; Target ARAM $0200, non-zero kick $CC.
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

    ; Read 16-bit payload length from $C1:0000.
    rep #$20
    .a16
    lda f:$c10000
    sta z:DP_TMP0
    ldx #0
    sep #$20
    .a8
    lda #0
    sta z:DP_TMP1           ; byte counter low (0..255)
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
    ; Launch SPC700 execution at $0200.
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

; Send mailbox command: A = cmd ($2141), X low = arg1 ($2142), X high = arg2 ($2143).
.proc send_spc_cmd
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
    beq @ack_out
    cmp a:$2140
    bne @wait_ack
@ack_out:
    rts
.endproc

; Wait for VBlank start (safe for BG3 tilemap DMA).
.proc wait_vbl_dma
    .a8
    .i16
@act:
    lda HVBJOY
    bmi @act
@blk:
    lda HVBJOY
    bpl @blk
    rts
.endproc

; Write ASCII string at ($80:X) into W_BG3_MAP starting at Y (byte offset = (row*32+col)*2).
.proc draw_str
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

; Convert ASCII byte in A to 2bpp font tile index (matching parlor.rs / measure lettering).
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
    beq @colon
    cmp #'-'
    beq @dash
    cmp #'|'
    beq @bar
    cmp #'*'
    beq @star
    cmp #'.'
    beq @dot
@sp:
    lda #0
    rts
@colon:
    lda #37
    rts
@dash:
    lda #38
    rts
@bar:
    lda #39
    rts
@star:
    lda #40
    rts
@dot:
    lda #41
    rts
.endproc

; Upload 2 KiB W_BG3_MAP to VRAM $4000 during VBlank.
.proc dma_bg3_map
    .a8
    .i16
    jsr wait_vbl_dma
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

; Redraw the 12-bar Blues in F chart, live playhead bar highlight, beat dots, and status.
.proc render_chart
    .a8
    .i16
    ; Clear BG3 map mirror to blank tile 0
    rep #$20
    .a16
    ldx #0
    lda #$2000
@clr_m:
    sta a:W_BG3_MAP,x
    inx
    inx
    cpx #2048
    bne @clr_m

    ; Header row 2 (amber highlight)
    lda #$2400
    sta z:DP_PAL_ATTR
    sep #$20
    .a8
    ldx #str_title & $ffff
    ldy #(2*32+4)*2
    jsr draw_str

    ; Subtitle row 4 (cream)
    rep #$20
    .a16
    lda #$2000
    sta z:DP_PAL_ATTR
    sep #$20
    .a8
    ldx #str_sub & $ffff
    ldy #(4*32+4)*2
    jsr draw_str

    ; Draw 12 bars across rows 8, 11, 14 (4 bars per row); highlight active bar in amber!
    lda a:W_BAR_BEAT
    lsr a
    lsr a
    sta z:DP_TMP0           ; active bar 0..11
    stz z:DP_TMP0+1
    ldx #0
@bar_lp:
    cpx #12
    bcs @bars_done
    rep #$20
    .a16
    txa
    cmp z:DP_TMP0
    beq @bar_hi
    lda #$2000
    bra @bar_pal
@bar_hi:
    lda #$2400
@bar_pal:
    sta z:DP_PAL_ATTR
    txa
    asl
    tay
    lda a:bar_map_offs,y
    sta z:DP_ROW_OFF
    lda a:bar_str_ptrs,y
    phx
    tax
    ldy z:DP_ROW_OFF
    sep #$20
    .a8
    jsr draw_str
    plx
    inx
    bra @bar_lp

@bars_done:
    .a8
    ; Row 18: Beat dots + Tempo + Model mode
    rep #$20
    .a16
    lda #$2000
    sta z:DP_PAL_ATTR
    sep #$20
    .a8
    ldx #str_beat_lbl & $ffff
    ldy #(18*32+4)*2
    jsr draw_str

    ; Draw 4 beat indicators (* for active beat, . for others) at col 10..16
    lda a:W_BAR_BEAT
    and #$03
    sta z:DP_TMP0
    ldx #0
@dot_lp:
    cpx #4
    bcs @dots_done
    rep #$20
    .a16
    txa
    asl
    asl
    clc
    adc #(18*32+10)*2
    tay
    sep #$20
    .a8
    txa
    cmp z:DP_TMP0
    beq @put_star
    rep #$20
    .a16
    lda #$2029              ; cream '.' (tile 41 = $29)
    bra @st_dot
@put_star:
    rep #$20
    .a16
    lda #$2428              ; amber '*' (tile 40 = $28)
@st_dot:
    sta a:W_BG3_MAP,y
    sep #$20
    .a8
    inx
    bra @dot_lp

@dots_done:
    ; Tempo label at row 18 col 20
    lda a:W_TEMPO_IDX
    and #$03
    rep #$20
    .a16
    and #$0003
    asl
    tax
    lda a:tempo_str_ptrs,x
    tax
    lda #$2400
    sta z:DP_PAL_ATTR
    sep #$20
    .a8
    ldy #(18*32+20)*2
    jsr draw_str

    ; Row 20: Mode label (MODEL ON vs AUTH LOOP) + Trade-4s / Fill cues
    rep #$20
    .a16
    lda #$2000
    sta z:DP_PAL_ATTR
    sep #$20
    .a8
    lda a:W_MODEL_ON
    beq @lbl_auth
    ldx #str_mode_gen & $ffff
    bra @draw_mode
@lbl_auth:
    ldx #str_mode_auth & $ffff
@draw_mode:
    ldy #(20*32+4)*2
    jsr draw_str

    ; Controls footer row 23-24
    ldx #str_ctrl1 & $ffff
    ldy #(23*32+4)*2
    jsr draw_str
    ldx #str_ctrl2 & $ffff
    ldy #(24*32+4)*2
    jsr draw_str
    rts
.endproc

; Heavy deterministic Mode-7-safe 65816 compute block (proving zero dropped SPC700 beats
; while the 5A22 is fully occupied with neural-style state mixing & CRC updates).
.proc heavy_compute_round
    .a8
    .i16
    ldy #24
@outer:
    lda a:W_STATE+63
    ldx #0
@inner:
    clc
    adc a:W_STATE,x
    asl a
    adc a:W_STATE,x
    eor #$3d
    sta a:W_STATE,x
    inx
    cpx #64
    bne @inner
    dey
    bne @outer

    ; Fold state[0] ^ state[21] ^ state[42] into rolling CRC-16
    lda a:W_STATE+0
    eor a:W_STATE+21
    eor a:W_STATE+42
    eor a:W_WORK_CRC+1
    sta a:W_WORK_CRC+1
    ldy #8
@crc_bit:
    rep #$20
    .a16
    lda a:W_WORK_CRC
    asl a
    bcc @no_xor
    eor #$1021
@no_xor:
    sta a:W_WORK_CRC
    sep #$20
    .a8
    dey
    bne @crc_bit

    rep #$20
    .a16
    inc a:W_WORK_CNT
    sep #$20
    .a8
    rts
.endproc

.proc fast_entry
    .a8
    .i16
    phk
    plb

    ; Zero WRAM $0200..$07ff and set stack canary
    rep #$20
    .a16
    lda #CANARY_VAL
    sta a:W_CANARY
    ldx #0
@clr_w:
    stz a:$0200,x
    inx
    inx
    cpx #$0600
    bne @clr_w
    lda #$ffff
    sta a:W_WORK_CRC
    sta z:DP_LAST_PAD

    ; Record board profile & verify cold-bank signature ($C3:0000 or upper SlowROM $41:0000)
.ifdef WOODSHED_EXHIROM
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

    ; Initialize 64-byte compute state
    ldx #0
@init_st:
    txa
    asl a
    eor #$5a
    sta a:W_STATE,x
    inx
    cpx #64
    bne @init_st

    ; Configure Mode 1 with BG3 2bpp chart (VRAM tiles $3000, map $4000)
    lda #$09                ; Mode 1, BG3 high priority
    sta BGMODE
    lda #$04                ; Enable BG3 on main screen
    sta TM
    lda #$40                ; BG3 map at VRAM $4000 (32x32)
    sta BG3SC
    lda #$03                ; BG3 tiles at VRAM $3000
    sta BG34NBA
    stz BG3HOFS
    stz BG3HOFS
    stz BG3VOFS
    stz BG3VOFS

    ; Upload 2bpp font from $C2:0000 (800 B -> VRAM $3000)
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

    ; Upload Woodshed period palette (warm wood brown, cream ink, amber valve glow)
    stz CGADD
    ldx #0
@pal_lp:
    lda a:woodshed_pal,x
    sta CGDATA
    inx
    cpx #16
    bne @pal_lp

    ; Upload and boot the SPC700 Woodshed generative trio!
    jsr upload_spc_bank

    ; Default settings: 120 BPM (preset 1), generative model ON
    lda #1
    sta a:W_MODEL_ON
    sta a:W_TEMPO_IDX
    sta a:W_READY

    ; Draw initial chart and enable display + VBlank NMI + auto-joypad
    jsr render_chart
    jsr dma_bg3_map
    lda #$0f
    sta INIDISP
    lda #$81
    sta NMITIMEN

    ; Start seeded 12-bar blues in F on SPC700 (cmd $01, seed $ACE1)
    lda #$01
    ldx #$ace1
    jsr send_spc_cmd
    lda #1
    sta a:W_PLAYING

@main_loop:
    ; Poll joypad rising edges safely after auto-joypad settles
@joy_b:
    lda HVBJOY
    and #$01
    bne @joy_b
    rep #$20
    .a16
    lda z:DP_LAST_PAD
    eor #$ffff
    and JOY1L
    sta z:DP_EDGE
    lda JOY1L
    sta z:DP_LAST_PAD

    ; UP ($0800): faster tempo preset (bar-line commit)
    lda z:DP_EDGE
    bit #$0800
    beq @chk_dn
    sep #$20
    .a8
    lda a:W_TEMPO_IDX
    cmp #3
    bcs @chk_dn16
    inc a
    sta a:W_TEMPO_IDX
    rep #$20
    .a16
    and #$0003
    tax
    sep #$20
    .a8
    lda #$02
    jsr send_spc_cmd
    lda #1
    sta a:W_HUD_DIRTY
@chk_dn16:
    rep #$20
    .a16

@chk_dn:
    ; DOWN ($0400): slower tempo preset
    lda z:DP_EDGE
    bit #$0400
    beq @chk_sel
    sep #$20
    .a8
    lda a:W_TEMPO_IDX
    beq @chk_sel16
    dec a
    sta a:W_TEMPO_IDX
    rep #$20
    .a16
    and #$0003
    tax
    sep #$20
    .a8
    lda #$02
    jsr send_spc_cmd
    lda #1
    sta a:W_HUD_DIRTY
@chk_sel16:
    rep #$20
    .a16

@chk_sel:
    ; SELECT ($2000): toggle generative model ON <-> authored fixed-loop control
    lda z:DP_EDGE
    bit #$2000
    beq @chk_l
    sep #$20
    .a8
    lda a:W_MODEL_ON
    eor #$01
    sta a:W_MODEL_ON
    rep #$20
    .a16
    and #$0001
    tax
    sep #$20
    .a8
    lda #$04
    jsr send_spc_cmd
    lda #1
    sta a:W_HUD_DIRTY
    rep #$20
    .a16

@chk_l:
    ; L ($0020): cue drum fill on next bar
    lda z:DP_EDGE
    bit #$0020
    beq @chk_r
    sep #$20
    .a8
    lda #$03
    ldx #$0001
    jsr send_spc_cmd
    inc a:W_FILL_SENT
    rep #$20
    .a16

@chk_r:
    ; R ($0010): cue stop-time break on next bar
    lda z:DP_EDGE
    bit #$0010
    beq @chk_solo
    sep #$20
    .a8
    lda #$03
    ldx #$0002
    jsr send_spc_cmd
    inc a:W_FILL_SENT
    rep #$20
    .a16

@chk_solo:
    ; A ($0080), X ($0040), Y ($4000), B ($8000): F-blues vibraphone solo notes
    lda z:DP_EDGE
    bit #$0080
    beq @chk_solo_x
    ldx #$5824              ; vel=$58, pitch_idx=36 (F4)
    bra @emit_solo
@chk_solo_x:
    bit #$0040
    beq @chk_solo_y
    ldx #$5827              ; vel=$58, pitch_idx=39 (Ab4)
    bra @emit_solo
@chk_solo_y:
    bit #$4000
    beq @chk_solo_b
    ldx #$5829              ; vel=$58, pitch_idx=41 (Bb4)
    bra @emit_solo
@chk_solo_b:
    bit #$8000
    beq @chk_start
    ldx #$582b              ; vel=$58, pitch_idx=43 (C5)
@emit_solo:
    sep #$20
    .a8
    lda #$05
    jsr send_spc_cmd
    inc a:W_SOLO_SENT
    rep #$20
    .a16

@chk_start:
    ; START ($1000): clean seeded restart
    lda z:DP_EDGE
    bit #$1000
    beq @do_hud
    sep #$20
    .a8
    lda #$01
    ldx #$ace1
    jsr send_spc_cmd
    rep #$20
    .a16

@do_hud:
    sep #$20
    .a8
    lda a:W_HUD_DIRTY
    beq @do_work
    jsr render_chart
    jsr dma_bg3_map

@do_work:
    ; Continuously load the 65816 with heavy Mode-7-safe compute while SPC700 plays!
    jsr heavy_compute_round
    jmp @main_loop
.endproc

; Warm wood brown ($0CA8), cream ink ($5B9E), walnut ($0865), amber valve glow ($1ADF)
woodshed_pal:
    .word $0ca8, $5b9e, $0865, $5b9e
    .word $0ca8, $1adf, $0865, $1adf

str_title:     .asciiz "WOODSHED  BLUES IN F"
str_sub:       .asciiz "SPC700 RESIDENT TRIO 2K"
str_beat_lbl:  .asciiz "BEAT"
str_mode_gen:  .asciiz "MODE: MODEL ON"
str_mode_auth: .asciiz "MODE: AUTH LOOP"
str_ctrl1:     .asciiz "UP DN TEMPO  SEL MODEL"
str_ctrl2:     .asciiz "L FILL R STOP A SOLO"

str_bpm0: .asciiz " 96 BPM"
str_bpm1: .asciiz "120 BPM"
str_bpm2: .asciiz "144 BPM"
str_bpm3: .asciiz "160 BPM"

tempo_str_ptrs:
    .word str_bpm0 & $ffff, str_bpm1 & $ffff, str_bpm2 & $ffff, str_bpm3 & $ffff

str_b0:  .asciiz "| F7  |"
str_b1:  .asciiz "| BB7 |"
str_b2:  .asciiz "| F7  |"
str_b3:  .asciiz "| F7  |"
str_b4:  .asciiz "| BB7 |"
str_b5:  .asciiz "| BB7 |"
str_b6:  .asciiz "| F7  |"
str_b7:  .asciiz "| D7  |"
str_b8:  .asciiz "| GM7 |"
str_b9:  .asciiz "| C7  |"
str_b10: .asciiz "| F7  |"
str_b11: .asciiz "| C7  |"

bar_str_ptrs:
    .word str_b0 & $ffff, str_b1 & $ffff, str_b2 & $ffff, str_b3 & $ffff
    .word str_b4 & $ffff, str_b5 & $ffff, str_b6 & $ffff, str_b7 & $ffff
    .word str_b8 & $ffff, str_b9 & $ffff, str_b10 & $ffff, str_b11 & $ffff

bar_map_offs:
    .word (8*32+2)*2,  (8*32+9)*2,  (8*32+16)*2,  (8*32+23)*2
    .word (11*32+2)*2, (11*32+9)*2, (11*32+16)*2, (11*32+23)*2
    .word (14*32+2)*2, (14*32+9)*2, (14*32+16)*2, (14*32+23)*2

.segment "HEADER"
.ifdef WOODSHED_EXHIROM
    .byte "WOODSHED TRIO 6M     "
    .byte $35, $02, $0d, $05, $01, $00, $00
.else
    .byte "WOODSHED TRIO 4M     "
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

.ifdef WOODSHED_EXHIROM
.segment "FASTHEADER"
    .byte "WOODSHED TRIO 6M     "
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
