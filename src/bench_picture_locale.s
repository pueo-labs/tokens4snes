; Localized katakana controller-entry & SRAM recall qualification (#7, #39).
; 32 KiB SlowROM LoROM ($20) with 2 KiB battery SRAM ($02, $01 = two 1 KiB pages).
; Uses original 8x8 katakana tiles (from night_ja) so real kana captions are entered
; via normal SNES controller events, rendered without blanks or romanization,
; converted to exact UTF-8 conditioning bytes, saved to CRC-16 journaled SRAM,
; and recalled across cold boot. Refuses unsupported glyphs with a visible note.
; Mode-7 safe: zero writes to $211B-$2120 or $4202/$4203.

.p816
.smart
.include "hw.inc"
.include "ppu_init.inc"

RDNMI       = $4210
HVBJOY      = $4212
JOY1L       = $4218

KANA_COUNT  = 32        ; 32 selectable katakana glyphs (indices 0..31 -> VRAM tiles 27..58)
MAX_GLYPHS  = 4         ; 4-column bounded fixture so last column holds voiced GA (#39)
SRAM_BASE   = $700000
PAGE_BYTES  = 1024

; Direct page ($20..$5F)
LAST_PAD    = $20
EDGE        = $22
CURSOR      = $24       ; 0..31
GLEN        = $26       ; 0..MAX_GLYPHS
UTF8_LEN    = $28       ; bytes in W_UTF8
FEAT_N      = $2a       ; bytes in W_FEATURES
REJECTED    = $2c       ; 1 if unsupported glyph refused
SAVED_FLAG  = $2e       ; 1 if SRAM save succeeded
RECALLED    = $30       ; 1 if SRAM recall succeeded
CRC_ACC     = $32       ; u16
PAGE_OFF    = $34       ; u16 ($0000 or $0400)
GEN_CUR     = $36       ; u16
PREV_B      = $38       ; u8
TMP_B       = $3a       ; u8
ACTIVE_PG   = $3c       ; u16 ($0000, $0400, $FFFF)
SUBMITTED   = $3e       ; 1 after START submit

; WRAM buffers & status ($0200..$0FFF)
W_READY     = $0200     ; 1 once booted and display active
W_GLEN      = $0201     ; glyph count (0..4)
W_UTF8_LEN  = $0202     ; UTF-8 byte length (0..12)
W_REJECTED  = $0203     ; 1 if unsupported glyph was refused with visible note
W_SUBMITTED = $0204     ; 1 after submit
W_SAVED     = $0205     ; 1 after save
W_RECALLED  = $0206     ; 1 after SRAM recall
W_GEN       = $0208     ; u16 active SRAM generation
W_CURSOR    = $020a     ; u8 current wheel cursor
W_GLYPHS    = $0210     ; 16 bytes: entered kana glyph indices (0..31)
W_UTF8      = $0240     ; 64 bytes: exact UTF-8 byte sequence (NUL terminated)
W_FEATURES  = $0300     ; 64 bytes: byte-pair conditioning features
MAP         = $0800     ; 2048 bytes: 32x32 BG1 tilemap mirror
SRAM_WORK   = $0700     ; 32 bytes: SRAM page staging

.segment "CODE"

.proc rti_stub
    rti
.endproc

; Read fresh button edges after VBlank + auto-joypad finish. Returns 16-bit edges in A (A16, I16).
.proc pad_edge_loc
    sep #$20
    .a8
@vis:
    lda HVBJOY
    bmi @vis
@vbl:
    lda HVBJOY
    bpl @vbl
@st:
    lda HVBJOY
    bpl @vis
    and #1
    beq @st
@fin:
    lda HVBJOY
    and #1
    bne @fin
    rep #$20
    .a16
    lda z:LAST_PAD
    eor #$ffff
    and JOY1L
    ldx JOY1L
    stx z:LAST_PAD
    sta z:EDGE
    rts
.endproc

; CRC-16 CCITT (init $FFFF, poly $1021) over SRAM_WORK[1..23] (22 bytes). Entry/Exit: A8, I16.
.proc sram_crc
    .a8
    .i16
    rep #$20
    .a16
    lda #$ffff
    sta z:CRC_ACC
    ldx #1
@byte:
    lda a:SRAM_WORK,x
    and #$00ff
    xba
    eor z:CRC_ACC
    ldy #8
@bit:
    asl a
    bcc @no
    eor #$1021
@no:
    dey
    bne @bit
    sta z:CRC_ACC
    inx
    cpx #23
    bne @byte
    sep #$20
    .a8
    rts
.endproc

; Validate one 25-byte SRAM page at SRAM_BASE + PAGE_OFF. Carry=1 if valid.
; Page layout: +0=$K1($4b), +1=ver(1), +2..3=gen(u16), +4=glen(1..4), +5..20=glyphs[16],
;              +21..22=reserved(0), +23..24=crc16(bytes 1..23).
.proc sram_read_page
    .a8
    .i16
    ldx z:PAGE_OFF
    lda f:SRAM_BASE,x
    cmp #$4b
    bne @bad
    ldy #0
@cp:
    lda f:SRAM_BASE,x
    sta a:SRAM_WORK,y
    inx
    iny
    cpy #25
    bne @cp
    lda a:SRAM_WORK+1
    cmp #1
    bne @bad
    lda a:SRAM_WORK+4
    beq @bad
    cmp #(MAX_GLYPHS + 1)
    bcs @bad
    jsr sram_crc
    rep #$20
    .a16
    lda a:SRAM_WORK+23
    cmp z:CRC_ACC
    sep #$20
    .a8
    bne @bad
    sec
    rts
@bad:
    clc
    rts
.endproc

; Load latest valid SRAM page into W_GLYPHS / GLEN (asymmetric rollover tie-break).
.proc sram_load
    .a8
    .i16
    rep #$20
    .a16
    lda #$ffff
    sta z:ACTIVE_PG
    stz z:GEN_CUR
    sep #$20
    .a8
    stz z:RECALLED

    ldx #0
    stx z:PAGE_OFF
    jsr sram_read_page
    bcc @try1
    jsr @accept
@try1:
    ldx #PAGE_BYTES
    stx z:PAGE_OFF
    jsr sram_read_page
    bcc @done
    rep #$20
    .a16
    lda z:ACTIVE_PG
    cmp #$ffff
    beq @take1
    lda z:GEN_CUR
    inc a
    cmp a:SRAM_WORK+2
    bne @keep0
@take1:
    sep #$20
    .a8
    jsr @accept
    rts
@keep0:
    sep #$20
    .a8
@done:
    rts

@accept:
    .a8
    .i16
    rep #$20
    .a16
    lda z:PAGE_OFF
    sta z:ACTIVE_PG
    lda a:SRAM_WORK+2
    sta z:GEN_CUR
    sep #$20
    .a8
    lda a:SRAM_WORK+4
    sta z:GLEN
    ldx #0
@cpg:
    lda a:SRAM_WORK+5,x
    sta a:W_GLYPHS,x
    inx
    cpx #16
    bne @cpg
    lda #1
    sta z:RECALLED
    rts
.endproc

; Commit current W_GLYPHS[0..GLEN] to inactive SRAM page (magic zeroed first, written last).
.proc sram_save
    .a8
    .i16
    lda z:GLEN
    beq @fail
    lda #$4b
    sta a:SRAM_WORK
    lda #1
    sta a:SRAM_WORK+1
    rep #$20
    .a16
    lda z:GEN_CUR
    inc a
    sta a:SRAM_WORK+2
    sep #$20
    .a8
    lda z:GLEN
    sta a:SRAM_WORK+4
    ldx #0
@cp:
    lda a:W_GLYPHS,x
    sta a:SRAM_WORK+5,x
    inx
    cpx #16
    bne @cp
    stz a:SRAM_WORK+21
    stz a:SRAM_WORK+22
    jsr sram_crc
    rep #$20
    .a16
    lda z:CRC_ACC
    sta a:SRAM_WORK+23
    lda z:ACTIVE_PG
    bne @pg0
    lda #PAGE_BYTES
    bra @setpg
@pg0:
    lda #0
@setpg:
    sta z:PAGE_OFF
    sep #$20
    .a8

    ; Invalidate commit byte first.
    ldx z:PAGE_OFF
    lda #0
    sta f:SRAM_BASE,x
    ; Write bytes 1..25.
    ldy #1
    inx
@wr:
    lda a:SRAM_WORK,y
    sta f:SRAM_BASE,x
    inx
    iny
    cpy #25
    bne @wr
    ; Write commit magic byte last.
    ldx z:PAGE_OFF
    lda #$4b
    sta f:SRAM_BASE,x

    rep #$20
    .a16
    lda z:PAGE_OFF
    sta z:ACTIVE_PG
    lda a:SRAM_WORK+2
    sta z:GEN_CUR
    sep #$20
    .a8
    lda #1
    sta z:SAVED_FLAG
@fail:
    rts
.endproc

; Encode W_GLYPHS[0..GLEN] into exact UTF-8 bytes at W_UTF8 and byte-pair features at W_FEATURES.
.proc encode_utf8_and_features
    .a8
    .i16
    ldx #0              ; glyph index
    ldy #0              ; UTF-8 byte index
@g_loop:
    cpx z:GLEN
    bcs @utf8_done
    lda a:W_GLYPHS,x
    ; Each kana entry in kana_utf8 is 3 bytes (e.g. $E3,$82,$A2).
    sta z:TMP_B
    asl a
    clc
    adc z:TMP_B         ; A = glyph_idx * 3 (max 31*3 = 93)
    phx
    rep #$20
    .a16
    and #$00ff
    tax
    sep #$20
    .a8
    lda kana_utf8,x
    sta a:W_UTF8,y
    iny
    lda kana_utf8+1,x
    sta a:W_UTF8,y
    iny
    lda kana_utf8+2,x
    sta a:W_UTF8,y
    iny
    plx
    inx
    bra @g_loop

@utf8_done:
    lda #0
    sta a:W_UTF8,y
    sty z:UTF8_LEN

    ; Same conditioning hash as Picture Letters: feat[0]=0, feat[i+1]=(prev*3 ^ byte)&63.
    stz z:PREV_B
    stz a:W_FEATURES
    ldx #0
@f_loop:
    cpx z:UTF8_LEN
    bcs @f_done
    lda a:W_UTF8,x
    sta z:TMP_B
    lda z:PREV_B
    asl a
    clc
    adc z:PREV_B
    eor z:TMP_B
    and #63
    sta a:W_FEATURES+1,x
    lda z:TMP_B
    sta z:PREV_B
    inx
    bra @f_loop
@f_done:
    inx
    stx z:FEAT_N
    rts
.endproc

; Render BG1 tilemap: header, entered katakana glyphs at row 10 col 2, cursor at row 14 col 2,
; and optional refusal note "UNSUPPORTED GLYPH" at row 24 col 2.
.proc render_screen
    .a8
    .i16
    rep #$20
    .a16
    ldx #0
@clr:
    stz a:MAP,x
    inx
    inx
    cpx #2048
    bne @clr

    ; Row 4 col 2: "KANA CAPTION"
    ldx #0
    ldy #(4*64 + 4)
@hdr:
    lda title_str,x
    and #$00ff
    beq @draw_draft
    cmp #' '
    beq @hdr_sp
    sec
    sbc #('A' - 1)
    bra @hdr_put
@hdr_sp:
    lda #0
@hdr_put:
    sta a:MAP,y
    iny
    iny
    inx
    bra @hdr

@draw_draft:
    ; Row 10 col 2: entered katakana tiles (27 + glyph_idx).
    ldx #0
    ldy #(10*64 + 4)
@d_loop:
    cpx z:GLEN
    bcs @draw_cursor
    lda a:W_GLYPHS,x
    and #$00ff
    clc
    adc #27
    sta a:MAP,y
    iny
    iny
    inx
    bra @d_loop

@draw_cursor:
    ; Row 14 col 2: active wheel katakana glyph.
    lda z:CURSOR
    and #$00ff
    clc
    adc #27
    sta a:MAP+(14*64 + 4)

    ; Row 24 col 2: visible refusal note if unsupported glyph attempted.
    lda z:REJECTED
    and #$00ff
    beq @upload
    ldx #0
    ldy #(24*64 + 4)
@rej:
    lda reject_str,x
    and #$00ff
    beq @upload
    cmp #' '
    beq @rej_sp
    sec
    sbc #('A' - 1)
    bra @rej_put
@rej_sp:
    lda #0
@rej_put:
    sta a:MAP,y
    iny
    iny
    inx
    bra @rej

@upload:
    sep #$20
    .a8
    ; Wait for VBlank before DMA upload.
@vis:
    lda HVBJOY
    bmi @vis
@vbl:
    lda HVBJOY
    bpl @vbl
    lda #$80
    sta VMAIN
    ldx #0
    stx VMADD
    lda #1
    sta $4300
    lda #$18
    sta $4301
    ldx #MAP
    stx $4302
    stz $4304
    ldx #2048
    stx $4305
    lda #1
    sta $420b
    lda #$0f
    sta INIDISP
    rts
.endproc

.proc publish_status
    .a8
    .i16
    lda z:GLEN
    sta a:W_GLEN
    lda z:UTF8_LEN
    sta a:W_UTF8_LEN
    lda z:REJECTED
    sta a:W_REJECTED
    lda z:SUBMITTED
    sta a:W_SUBMITTED
    lda z:SAVED_FLAG
    sta a:W_SAVED
    lda z:RECALLED
    sta a:W_RECALLED
    lda z:CURSOR
    sta a:W_CURSOR
    rep #$20
    .a16
    lda z:GEN_CUR
    sta a:W_GEN
    sep #$20
    .a8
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
    sep #$20
    .a8

    lda #$80
    sta INIDISP
    ppu_quiet
    stz NMITIMEN
    stz HDMAEN

    ; Clear direct page ($20..$5F) and status block ($0200..$03FF) cleanly for dirty power-on.
    ldx #$20
@clr_dp:
    stz a:$0000,x
    inx
    cpx #$60
    bne @clr_dp
    ldx #0
@clr_w:
    stz a:W_READY,x
    inx
    cpx #$0200
    bne @clr_w
    ldx #$ffff
    stx z:LAST_PAD

    ; Load Mode 0 2bpp palette (paper + dark ink) and ASCII + katakana tiles.
    stz BGMODE
    stz BG1SC
    lda #1
    sta BG12NBA
    sta TM
    stz TS
    stz BG1HOFS
    stz BG1HOFS
    lda #$ff
    sta BG1VOFS
    stz BG1VOFS
    stz CGADD
    ldx #0
@pal:
    lda pal_data,x
    sta CGDATA
    inx
    cpx #8
    bne @pal

    lda #$80
    sta VMAIN
    ldx #$1000
    stx VMADD
    ldx #0
@chr:
    lda locale_font,x
    sta VMDATAL
    inx
    lda locale_font,x
    sta $2119
    inx
    cpx #(59 * 16)
    bne @chr

    ; Check SRAM at cold boot (keeps any previously saved kana caption ready for Y recall).
    jsr sram_load
    jsr encode_utf8_and_features
    jsr render_screen
    jsr publish_status
    lda #1
    sta a:W_READY
    sta NMITIMEN

@loop:
    jsr pad_edge_loc
    .a16
    ; RIGHT ($0100) advances cursor mod 32.
    bit #$0100
    beq @chk_left
    sep #$20
    .a8
    lda z:CURSOR
    inc a
    and #31
    sta z:CURSOR
    bra @redraw
@chk_left:
    .a16
    bit #$0200
    beq @chk_a
    sep #$20
    .a8
    lda z:CURSOR
    dec a
    and #31
    sta z:CURSOR
    bra @redraw
@chk_a:
    .a16
    bit #$0080
    beq @chk_b
    sep #$20
    .a8
    lda z:GLEN
    cmp #MAX_GLYPHS
    bcs @redraw
    ldx z:GLEN
    lda z:CURSOR
    sta a:W_GLYPHS,x
    inc z:GLEN
    stz z:REJECTED
    bra @redraw
@chk_b:
    .a16
    bit #$8000
    beq @chk_sel
    sep #$20
    .a8
    lda z:GLEN
    beq @redraw
    dec z:GLEN
    stz z:REJECTED
    bra @redraw
@chk_sel:
    .a16
    bit #$2000
    beq @chk_l
    sep #$20
    .a8
    stz z:GLEN
    stz z:REJECTED
    stz z:SUBMITTED
    bra @redraw
@chk_l:
    .a16
    ; L ($0020): attempt unsupported glyph outside locale pack -> refuse with visible note.
    bit #$0020
    beq @chk_start
    sep #$20
    .a8
    lda #1
    sta z:REJECTED
    bra @redraw
@chk_start:
    .a16
    bit #$1000
    beq @chk_x
    sep #$20
    .a8
    lda #1
    sta z:SUBMITTED
    bra @redraw
@chk_x:
    .a16
    bit #$0040
    beq @chk_y
    sep #$20
    .a8
    jsr sram_save
    bra @redraw
@chk_y:
    .a16
    bit #$4000
    beq @stay
    sep #$20
    .a8
    jsr sram_load
@redraw:
    .a8
    jsr encode_utf8_and_features
    jsr render_screen
    jsr publish_status
    jmp @loop
@stay:
    .a16
    jmp @loop
.endproc

pal_data:
    .word $571c, $3e5b, $35ac, $18c7

title_str:
    .asciiz "KANA CAPTION"
reject_str:
    .asciiz "UNSUPPORTED GLYPH"

; 32-entry katakana UTF-8 lookup table (3 bytes each = 96 bytes), stamped by picture_pad.rs.
marker_str:
    .byte "TOKENS4SNES-PIC-LOCALE",0
kana_utf8:
    .res 96
locale_font:
    .res 59 * 16

.segment "SAVE_LAYOUT"
    .byte "T4SR", 1, 10
    .faraddr SRAM_BASE
    .word PAGE_BYTES, 25
    .byte 2

.segment "HEADER"
    .byte "PICTURE LOCALE JA    "
    .byte $20, $02, $05, $01, $01, $00, $00
    .word 0, 0

.segment "VECTORS"
    .word 0, 0, rti_stub, rti_stub, rti_stub, rti_stub, 0, rti_stub
    .word 0, 0, rti_stub, 0, rti_stub, rti_stub, reset, rti_stub
