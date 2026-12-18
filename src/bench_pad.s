; Scripted pad screen with optional live JOY1 polling and prompt composition.
;
; Direct page stays at $0000. That is not a decision on optimization rule 8
; and not a decision on the ROM bank map. The bytes after the marker are the
; only copy of the glyphs, the keys, and the button script. The host parses
; those same bytes and composes the same nametable.
;
; The nametable lives at WRAM $0800. The core does not draw the PPU, so the
; work RAM copy is the picture this run checks. The cartridge still writes
; the VRAM ports while the screen is blank. BG mode is 0, 2bpp, the same
; arrangement as the blank title. It writes the BG1 scroll pair once. It
; does not write $211B-$2120. Around that upload it reads $2137, then
; $213C and $213D twice each, and stores the eight bytes at WRAM $0600.
; The host core returns 0 for those registers. Those zeros are not a latch
; and not a console time. $000E and $000F stay untouched. $0010 = 1 means done.
;
; Buttons are the script: 0 right, 1 left, 2 down, 3 up, 4 commit. The core's
; joypad read is not the controller. A commit past three letters is ignored.
; The cursor clamps at the edge of a row.

.p816
.smart
.include "hw.inc"
.include "ppu_init.inc"
.ifdef STATION_PLAY
.include "station_play_layout.inc"
.endif

PTR_A    = $0008
COUNT    = $000C
SCRIPT   = $0012
CUR_R    = $0020
CUR_C    = $0022
PLEN     = $0024
ROW      = $0040
COL      = $0042
TILE     = $0044
PAL      = $0046
OFF      = $0048
EI       = $0058
EC       = $005A
GI       = $0062
BC       = $0064
TMP      = $0066
WID      = $0068
CI       = $006A
REC      = $0400
PROMPT   = $0440
PALETTE  = $0480
MAP      = $0800
TILES    = $1000
KEYS     = $1200
WIDTHS   = $1220
STARTS   = $1230
EVENTS   = $1240
HV_OPEN  = $0600
HV_CLOSE = $0604
.if .defined(WIDE_DRAFT) .or .defined(TERMINAL_SETTINGS)
.include "terminal_layout.inc"
.endif
CAP      = 3
GLYPHS   = 28
KEY_MARK = 27
CHAT_LOWER_TILE = 97
CHAT_PIECE_BYTES = 4864
KEY_N    = 26
ROW_N    = 3

.segment "CODE"
.ifdef TERMINAL_INPUT
    jmp reset
 .ifdef ACTION_PANEL
 .ifdef STATION_PLAY
    jmp station_panel
 .else
    jmp show_action
 .endif
 .else
    jmp show_result
    jmp inspect_controls
 .endif
    ; Layer code reaches the progress mark after the fixed entries above.
    jmp show_progress
.ifdef CHAT_V1
    jmp chat_piece_check
.ifdef CHAT_QUICK
    jmp quick_restore
.endif
.endif
.endif

.proc rti_stub
    rti
.endproc

.proc read_byte
    sep #$20
    .a8
    lda ($12)
    sta a:$0006
    rep #$20
    .a16
    inc a:SCRIPT
    sep #$20
    .a8
    lda a:$0006
    rts
.endproc

.proc crc_init
    .a8
    .i8
    rep #$20
    .a16
    lda #$ffff
    sta a:$0000
    sep #$20
    .a8
    rts
.endproc

; Byte is in the low half of A. Enter with the index registers at 8 bits.
.proc crc_byte
    .a8
    .i8
    rep #$20
    .a16
    and #$00ff
    xba
    eor a:$0000
    ldy #8
@bit:
    asl a
    bcc @noxor
    eor #$1021
@noxor:
    dey
    bne @bit
    sta a:$0000
    sep #$20
    .a8
    rts
.endproc

; PTR_A is the address. COUNT is the word count.
.proc zero_words
    rep #$30
    .a16
    .i16
    ldx a:PTR_A
@z:
    lda a:COUNT
    beq @done
    lda #0
    sta a:$0000, x
    inx
    inx
    dec a:COUNT
    bra @z
@done:
    rts
.endproc

.proc clear_work
    rep #$20
    .a16
    lda #REC
    sta a:PTR_A
    lda #256
    sta a:COUNT
    jsr zero_words
    rep #$20
    .a16
    lda #MAP
    sta a:PTR_A
    lda #1024
    sta a:COUNT
    jsr zero_words
    rep #$20
    .a16
    lda #TILES
    sta a:PTR_A
    lda #384
    sta a:COUNT
    jsr zero_words
    sep #$30
    .a8
    .i8
    rts
.endproc

.proc make_palette
    sep #$30
    .a8
    .i8
    ; CGRAM is 0bbbbbgggggrrrrr, the same colors as the blank title.
    ; $38C2 is the field: R=2 G=6 B=14. $433D is the ink: R=29 G=25 B=16.
    ; $129F is the cursor: R=31 G=20 B=4.
    lda #$c2
    sta PALETTE
    lda #$38
    sta PALETTE+1
    lda #$3d
    sta PALETTE+2
    lda #$43
    sta PALETTE+3
    stz PALETTE+4
    stz PALETTE+5
    stz PALETTE+6
    stz PALETTE+7
    stz PALETTE+8
    stz PALETTE+9
    lda #$9f
    sta PALETTE+10
    lda #$12
    sta PALETTE+11
    stz PALETTE+12
    stz PALETTE+13
    stz PALETTE+14
    stz PALETTE+15
    rts
.endproc

.proc load_glyphs
    sep #$30
    .a8
    .i8
    jsr read_byte
    sep #$20
    .a8
    cmp #GLYPHS
    beq @count_ok
    jmp pad_fault
@count_ok:
    rep #$20
    .a16
    stz a:GI
    sep #$20
    .a8
@next:
    lda a:GI
    cmp #GLYPHS
    beq @done
    jsr read_byte
    sep #$20
    .a8
    cmp #$00
    beq @tag_ok
    jmp pad_fault
@tag_ok:
    jsr read_byte
    sep #$20
    .a8
    cmp #16
    beq @len_ok
    jmp pad_fault
@len_ok:
    rep #$20
    .a16
    lda a:GI
    and #$00ff
    asl a
    asl a
    asl a
    asl a
    clc
    adc #TILES
    sta a:PTR_A
    sep #$20
    .a8
    lda #16
    sta a:BC
@bytes:
    jsr read_byte
    sep #$20
    .a8
    rep #$10
    .i16
    ldx a:PTR_A
    sta a:$0000, x
    inx
    stx a:PTR_A
    sep #$10
    .i8
    dec a:BC
    bne @bytes
    inc a:GI
    jmp @next
@done:
    rts
.endproc

.proc load_keys
    sep #$30
    .a8
    .i8
    jsr read_byte
    sep #$20
    .a8
    cmp #$00
    beq @tag_ok
    jmp pad_fault
@tag_ok:
    jsr read_byte
    sep #$20
    .a8
    cmp #KEY_N
    beq @len_ok
    jmp pad_fault
@len_ok:
    stz a:GI
@copy:
    lda a:GI
    cmp #KEY_N
    beq @done
    jsr read_byte
    sep #$20
    .a8
    ldx a:GI
    sta KEYS, x
    inc a:GI
    bra @copy
@done:
    rts
.endproc

.proc load_widths
    sep #$30
    .a8
    .i8
    jsr read_byte
    sep #$20
    .a8
    cmp #$00
    beq @tag_ok
    jmp pad_fault
@tag_ok:
    jsr read_byte
    sep #$20
    .a8
    cmp #ROW_N
    beq @len_ok
    jmp pad_fault
@len_ok:
    stz a:GI
@copy:
    lda a:GI
    cmp #ROW_N
    beq @starts
    jsr read_byte
    sep #$20
    .a8
    ldx a:GI
    sta WIDTHS, x
    inc a:GI
    bra @copy
@starts:
    lda #$00
    sta STARTS
    lda WIDTHS
    sta STARTS+1
    clc
    adc WIDTHS+1
    sta STARTS+2
    rts
.endproc

.proc load_events
    sep #$30
    .a8
    .i8
    jsr read_byte
    sep #$20
    .a8
    cmp #$00
    beq @tag_ok
    jmp pad_fault
@tag_ok:
    jsr read_byte
    sep #$20
    .a8
    cmp #65
    bcc @len_ok
    jmp pad_fault
@len_ok:
    sta a:EC
    stz a:GI
@copy:
    lda a:GI
    cmp a:EC
    beq @done
    jsr read_byte
    sep #$20
    .a8
    ldx a:GI
    sta EVENTS, x
    inc a:GI
    bra @copy
@done:
    rts
.endproc

.proc width_now
    sep #$30
    .a8
    .i8
    ldx a:CUR_R
    lda WIDTHS, x
    rts
.endproc

.proc clamp_col
    sep #$30
    .a8
    .i8
    jsr width_now
    sep #$20
    .a8
    sta a:WID
    lda a:CUR_C
    cmp a:WID
    bcc @ok
    lda a:WID
    beq @ok
    dec a
    sta a:CUR_C
@ok:
    rts
.endproc

.proc apply
    sep #$30
    .a8
    .i8
    stz a:CUR_R
    stz a:CUR_C
    stz a:PLEN
    stz a:EI
@loop:
    lda a:EI
    cmp a:EC
    bne @open
    jmp @done
@open:
    ldx a:EI
    lda EVENTS, x
    jsr apply_event
    inc a:EI
    jmp @loop
@done:
    rts
.endproc

.proc apply_event
    .a8
    .i8
    cmp #0
    bne @not_right
    jmp @right
@not_right:
    cmp #1
    bne @not_left
    jmp @left
@not_left:
    cmp #2
    bne @not_down
    jmp @down
@not_down:
    cmp #3
    bne @not_up
    jmp @up
@not_up:
    cmp #4
    bne @bad
    jmp @commit
@bad:
    jmp pad_fault
@right:
    jsr width_now
    sep #$20
    .a8
    sta a:WID
    lda a:CUR_C
    clc
    adc #1
    cmp a:WID
    bcc @right_ok
    jmp @step
@right_ok:
    sta a:CUR_C
    jmp @step
@left:
    lda a:CUR_C
    bne @left_ok
    jmp @step
@left_ok:
    dec a:CUR_C
    jmp @step
@down:
    lda a:CUR_R
    cmp #2
    bcc @down_ok
    jmp @step
@down_ok:
    inc a:CUR_R
    jsr clamp_col
    jmp @step
@up:
    lda a:CUR_R
    bne @up_ok
    jmp @step
@up_ok:
    dec a:CUR_R
    jsr clamp_col
    jmp @step
@commit:
    lda a:PLEN
.ifdef WIDE_DRAFT
    cmp #DRAFT_CAP
.else
    cmp #CAP
.endif
    bcc @commit_ok
    jmp @step
@commit_ok:
    ldx a:CUR_R
    lda STARTS, x
    clc
    adc a:CUR_C
    tax
    lda KEYS, x
    ldx a:PLEN
    sta PROMPT, x
    inc a:PLEN
@step:
    rts
.endproc

.proc plot
    rep #$30
    .a16
    .i16
    lda a:ROW
    and #$00ff
    asl a
    asl a
    asl a
    asl a
    asl a
    sta a:OFF
    lda a:COL
    and #$00ff
    clc
    adc a:OFF
    asl a
    tax
    sep #$20
    .a8
    lda a:TILE
    sta MAP, x
    lda a:PAL
    bne @mark
    lda #$00
    bra @store
@mark:
    lda #$04
@store:
    sta MAP+1, x
    sep #$30
    .a8
    .i8
    rts
.endproc

.proc put_tile
    sep #$30
    .a8
    .i8
    sta a:TILE
    lda #$00
    sta a:PAL
    jsr plot
    sep #$30
    .a8
    .i8
    inc a:COL
    rts
.endproc

.proc draw_fixed
    sep #$30
    .a8
    .i8
    lda #1
    sta a:ROW
    lda #1
    sta a:COL
    lda #1
    jsr put_tile
    lda #7
    jsr put_tile
    lda #5
    jsr put_tile
    lda #14
    jsr put_tile
    lda #20
    jsr put_tile
    lda #13
    sta a:ROW
    lda #1
    sta a:COL
    lda #19
    jsr put_tile
    lda #3
    jsr put_tile
    lda #18
    jsr put_tile
    lda #9
    jsr put_tile
    lda #16
    jsr put_tile
    lda #20
    jsr put_tile
    lda #15
    sta a:ROW
    lda #1
    sta a:COL
    lda #14
    jsr put_tile
    lda #15
    jsr put_tile
    lda #0
    jsr put_tile
    lda #13
    jsr put_tile
    lda #15
    jsr put_tile
    lda #4
    jsr put_tile
    lda #5
    jsr put_tile
    lda #12
    jsr put_tile
    lda #17
    sta a:ROW
    lda #1
    sta a:COL
    lda #14
    jsr put_tile
    lda #15
    jsr put_tile
    lda #0
    jsr put_tile
    lda #20
    jsr put_tile
    lda #9
    jsr put_tile
    lda #13
    jsr put_tile
    lda #5
    jsr put_tile
    rts
.endproc

.proc draw_prompt
    sep #$30
    .a8
    .i8
    lda #3
    sta a:ROW
    lda #1
    sta a:COL
    stz a:TMP
@next:
    lda a:TMP
    cmp a:PLEN
    beq @done
    ldx a:TMP
    lda PROMPT, x
    jsr put_tile
    sep #$30
    .a8
    .i8
    inc a:TMP
    bra @next
@done:
    rts
.endproc

.proc draw_keys
    sep #$30
    .a8
    .i8
    stz a:GI
@row:
    lda a:GI
    cmp #ROW_N
    beq @done
    ldx a:GI
    lda WIDTHS, x
    sta a:WID
    lda a:GI
    asl a
    clc
    adc #6
    sta a:ROW
    lda #2
    sta a:COL
    stz a:CI
@col:
    lda a:CI
    cmp a:WID
    beq @next_row
    ldx a:GI
    lda STARTS, x
    clc
    adc a:CI
    tax
    lda KEYS, x
.ifdef TERMINAL_SETTINGS
.if ::TERMINAL_CAPACITY >= 32
    ora #64
.endif
.endif
    sta a:TILE
    lda #$00
    sta a:PAL
    lda a:GI
    cmp a:CUR_R
    bne @paint
    lda a:CI
    cmp a:CUR_C
    bne @paint
    lda #1
    sta a:PAL
@paint:
    jsr plot
    sep #$30
    .a8
    .i8
    ; The cell left of each key holds the gold cursor mark or a blank.
    dec a:COL
    lda a:PAL
    beq :+
.ifdef CHAT_QUICK
    lda #28
.else
    lda #KEY_MARK
.endif
:
    sta a:TILE
    jsr plot
    sep #$30
    .a8
    .i8
    inc a:CI
    lda a:CI
    asl a
    clc
    adc #2
    sta a:COL
    bra @col
@next_row:
    inc a:GI
.ifdef TERMINAL_SETTINGS
    jmp @row
.else
    bra @row
.endif
@done:
    rts
.endproc

; Forced blank does not stop the counters. Direct page is $0000, so the
; registers are absolute. The first read strobes the latch and is discarded.
.proc latch_open
    sep #$20
    .a8
    lda a:SLHV
    lda a:OPHCT
    sta a:HV_OPEN
    lda a:OPHCT
    sta a:HV_OPEN+1
    lda a:OPVCT
    sta a:HV_OPEN+2
    lda a:OPVCT
    sta a:HV_OPEN+3
    rts
.endproc

.proc latch_close
    sep #$20
    .a8
    lda a:SLHV
    lda a:OPHCT
    sta a:HV_CLOSE
    lda a:OPHCT
    sta a:HV_CLOSE+1
    lda a:OPVCT
    sta a:HV_CLOSE+2
    lda a:OPVCT
    sta a:HV_CLOSE+3
    rts
.endproc

.proc upload_map
    rep #$10
    .i16
    sep #$20
    .a8
    ldx #$0000
@word:
    cpx #$0800
    beq @done
    lda MAP, x
    sta VMDATAL
    inx
    lda MAP, x
    sta VMDATAL+1
    inx
    bra @word
@done:
    sep #$30
    .a8
    .i8
    rts
.endproc

.proc upload_tiles
    rep #$10
    .i16
    sep #$20
    .a8
    ldx #$0000
@word:
    cpx #(GLYPHS * 16)
    beq @done
    lda TILES, x
    sta VMDATAL
    inx
    lda TILES, x
    sta VMDATAL+1
    inx
    bra @word
@done:
    sep #$30
    .a8
    .i8
    rts
.endproc

; Comma, period and apostrophe for generated text, after the inspector's
; digits at tiles 45 to 54. The editor uploads them in forced blank.
.if .defined(TERMINAL_INPUT) .and (.not .defined(ACTION_PANEL))
PUNCTUATION_TILE = 55
.proc upload_punctuation
    sep #$30
    .a8
    .i8
    lda #<($1000 + PUNCTUATION_TILE * 8)
    sta VMADD
    lda #>($1000 + PUNCTUATION_TILE * 8)
    sta VMADD+1
    ldx #0
@row:
    lda punctuation_glyphs,x
    sta VMDATAL
    stz VMDATAL+1
    inx
    cpx #24
    bne @row
    rts
punctuation_glyphs:
    .byte 0,0,0,0,$40,$80,0,0
    .byte 0,0,0,0,$40,0,0,0
    .byte $40,$40,0,0,0,0,0,0
.endproc
.endif

.proc upload_palette
    rep #$10
    .i16
    sep #$20
    .a8
    ldx #$0000
@byte:
    cpx #16
    beq @done
    lda PALETTE, x
    sta CGDATA
    inx
    bra @byte
@done:
    sep #$30
    .a8
    .i8
    rts
.endproc

.proc program_ppu
    sep #$30
    .a8
    .i8
    lda #$8f
    sta INIDISP
    ppu_quiet
    sta a:$0417
    stz NMITIMEN
    stz HDMAEN
    stz MEMSEL
    stz BGMODE
    lda #$00
    sta a:$0412
    lda #$00
    sta BG1SC
    sta a:$0414
    lda #$01
    sta BG12NBA
    sta a:$0415
    stz BG1HOFS
    stz BG1HOFS
    lda #$ff
    sta BG1VOFS
    sta BG1VOFS
    lda #$80
    sta VMAIN
    sta a:$0416
    stz VMADD
    stz VMADD+1
    jsr latch_open
    jsr upload_map
    sep #$30
    .a8
    .i8
    lda #$00
    sta VMADD
    lda #$10
    sta VMADD+1
    jsr upload_tiles
.ifdef CHAT_V1
    ; Replace letter and fallback tiles. Tile zero stays blank.
    lda #$08
    sta VMADD
    lda #$10
    sta VMADD+1
    ldx #0
@chat_letters:
    lda chat_font_letters,x
    sta VMDATAL
    stz VMDATAL+1
    inx
    cpx #27*8
    bne @chat_letters
.ifdef CHAT_QUICK
    ; Tile 27 is the chat font fallback, so give the cursor its own tile.
    ldx #0
@cursor:
    lda quick_cursor,x
    sta VMDATAL
    stz VMDATAL+1
    inx
    cpx #8
    bne @cursor
.endif
    ; Keep digits and punctuation at their established tile numbers.
    lda #$68
    sta VMADD
    lda #$11
    sta VMADD+1
    ldx #0
@chat_symbols:
    lda chat_font_symbols,x
    sta VMDATAL
    stz VMDATAL+1
    inx
    cpx #15*8
    bne @chat_symbols
    ; Lowercase letters use their ASCII codes as tile numbers, 97 to 122.
    lda #<($1000 + CHAT_LOWER_TILE * 8)
    sta VMADD
    lda #>($1000 + CHAT_LOWER_TILE * 8)
    sta VMADD+1
    ldx #0
@chat_lower:
    lda chat_font_lower,x
    sta VMDATAL
    stz VMDATAL+1
    inx
    cpx #26*8
    bne @chat_lower
.else
.if .defined(TERMINAL_INPUT) .and (.not .defined(ACTION_PANEL))
    jsr upload_punctuation
.endif
.endif
    sep #$30
    .a8
    .i8
    stz CGADD
    jsr upload_palette
.ifdef CHAT_V1
    rep #$10
    .i16
    jsr chat_load
.ifdef CHAT_CAST
    jsl f:$0cb009
.endif
    sep #$10
    .i8
.endif
.ifdef TERMINAL_SETTINGS
    rep #$10
    .i16
    jsr rune_load
    jsr reading_load
    sep #$10
    .i8
.endif
    jsr latch_close
    sep #$30
    .a8
    .i8
    lda #$01
.ifdef TERMINAL_SETTINGS
.if ::TERMINAL_CAPACITY >= 32
    lda #3
.endif
.endif
.ifdef CHAT_V1
    lda #$13
.endif
    sta TM
    sta a:$0413
    stz TS
    lda #$0f
    sta INIDISP
    sta a:$0411
    lda MPYL
    sta a:$040e
    lda MPYM
    sta a:$040f
    lda MPYH
    sta a:$0410
    rts
.endproc

.proc crc_prompt
    sep #$30
    .a8
    .i8
    jsr crc_init
    sep #$30
    .a8
    .i8
    stz a:TMP
@next:
    lda a:TMP
    cmp a:PLEN
    beq @store
    ldx a:TMP
    lda PROMPT, x
    jsr crc_byte
    sep #$30
    .a8
    .i8
    lda #$00
    jsr crc_byte
    sep #$30
    .a8
    .i8
    inc a:TMP
    bra @next
@store:
    rep #$20
    .a16
    lda a:$0000
    sta a:$040c
    sep #$20
    .a8
    rts
.endproc

.proc save_meta
    sep #$30
    .a8
    .i8
    lda #$00
    sta a:$0400
    lda a:CUR_R
    sta a:$0401
    lda a:CUR_C
    sta a:$0402
    lda a:PLEN
    sta a:$0403
    ldx #$00
@copy:
    cpx #8
    beq @done
    lda PROMPT, x
    sta $0404, x
    inx
    bra @copy
@done:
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
.ifndef TERMINAL_INPUT
    ldx #$01ff
    txs
.endif
    ldx #$00ff
    lda #0
    tcd
    sep #$30
    .a8
    .i8
    phk
    plb
    rep #$20
    .a16
.ifdef CHAT_DISPLAY_REPLAY
    stz a:$1f70
    stz a:$1f42
    sta f:$7e3204
.endif
    lda #script
    sta a:SCRIPT
    jmp bench_main
.endproc

bench_main:
    jsr clear_work
    jsr make_palette
    jsr load_glyphs
    jsr load_keys
    jsr load_widths
    jsr load_events
.ifdef TERMINAL_INPUT
    jsr edit_prompt
    rep #$30
    .a16
    .i16
    ; Hand actual keyboard bytes to the tokenizer in the next cartridge bank.
    rep #$30
    .a16
    .i16
    lda a:PLEN
    and #$ff
    sta a:$1f70
    tax
    sep #$20
    .a8
.ifdef CHAT_V1
    lda #0
    sta f:CHAT_DRAFT,x
.endif
@ascii:
    cpx #0
    beq @encode
    dex
    lda a:PROMPT,x
.ifdef WIDE_DRAFT
    bne :+
    lda #32
    bra @store_ascii
:
.endif
    clc
    adc #64
@store_ascii:
.ifdef CHAT_V1
    sta f:CHAT_DRAFT,x
.else
    sta a:$1f72,x
.endif
    bra @ascii
@encode:
.ifdef STATION_PLAY
    jsr station_prepare
    bcc :+
    jmp station_panel
:
.endif
.if .defined(WIDE_DRAFT) .and (.not .defined(CHAT_V1))
    jsr compose_opening
.if ::TERMINAL_CAPACITY >= 32
    jsr show_opening
.endif
.endif
.ifdef CHAT_DISPLAY_REPLAY
    jmp chat_replay
.endif
    jml f:$0f8000
.else
    jsr apply
    jsr draw_fixed
    jsr draw_prompt
    jsr draw_keys
    jsr program_ppu
    jsr crc_prompt
    jsr save_meta
.ifdef LIVE_PAD
    jsr sample_pads
.ifdef LIVE_COMPOSE
    jsr compose_samples
.endif
.endif
.endif
    sep #$20
    .a8
    lda #$01
    sta a:$0010
bench_forever:
    bra bench_forever

pad_fault:
    rep #$30
    .a16
    .i16
    ldx #$01ff
    txs
    sep #$20
    .a8
    lda #2
    sta a:$0400
    rep #$10
    .i16
    ldx #$0401
    ldy #31
@clear:
    lda #$00
    sta a:$0000, x
    inx
    dey
    bne @clear
    sep #$30
    .a8
    .i8
    lda #$01
    sta a:$0010
    bra bench_forever

.ifdef LIVE_PAD
; The scene is visible. Observe a new auto-read in VBlank before accepting
; JOY1. A late entry misses the sample and tries again on the next frame.
.proc sample_pads
    sep #$20
    .a8
    rep #$10
    .i16
    lda #1
    sta a:$4200
    ldx #0
@display:
    lda a:$4212
    bmi @display
.ifdef EARLY_PAD
    rep #$20
    .a16
    lda a:$4218
    sta a:$0500,x
    sep #$20
    .a8
.endif
@blank:
    lda a:$4212
    bpl @blank
@start:
    lda a:$4212
    bpl @display
    and #1
    beq @start
    sta a:$0520,x
@complete:
    lda a:$4212
    bpl @display
    and #1
    bne @complete
.ifndef EARLY_PAD
    rep #$20
    .a16
    lda a:$4218
    sta a:$0500,x
    sep #$20
    .a8
.endif
    inx
    inx
    cpx #32
    bne @display
    sep #$10
    .i8
    rts
.endproc
.endif

.ifdef LIVE_COMPOSE
; Replay freshly polled JOY1 edges through the same composer as the script.
; The upper byte contains the d-pad and the lower byte contains A.
.proc compose_samples
    rep #$30
    .a16
    .i16
    ldx #0
    ldy #0
    stz a:$0540
@next:
    lda a:$0540
    eor #$ffff
    and a:$0500,x
    pha
    lda a:$0500,x
    sta a:$0540
    pla
    bit #$0080
    bne @commit
    bit #$0100
    bne @right
    bit #$0200
    bne @left
    bit #$0400
    bne @down
    bit #$0800
    beq @skip
    lda #3
    bra @store
@commit:
    lda #4
    bra @store
@right:
    lda #0
    bra @store
@left:
    lda #1
    bra @store
@down:
    lda #2
@store:
    sep #$20
    .a8
    sta EVENTS,y
    iny
    rep #$20
    .a16
@skip:
    inx
    inx
    cpx #32
    bne @next
    sty a:EC
    stz a:PROMPT
    stz a:PROMPT+2
    ; Clear the old prompt row before painting a possibly shorter one.
    stz a:MAP+194
    stz a:MAP+196
    stz a:MAP+198
    jsr apply
    jsr draw_prompt
    jsr draw_keys
    jsr program_ppu
    jsr crc_prompt
    jsr save_meta
    rts
.endproc
.endif

.ifdef TERMINAL_INPUT
.ifdef ACTION_PANEL
.include "action_panel.inc"
.ifdef STATION_PLAY
.include "station_play_panel.inc"
.endif
.endif
.include "terminal_editor.inc"
.if .defined(WIDE_DRAFT) .and (.not .defined(CHAT_V1))
.include "terminal_opening.inc"
.endif
.ifdef TERMINAL_SETTINGS
.include "rune.inc"
.include "reading_room.inc"
.endif
.ifdef CHAT_V1
.include "rune.inc"
.include "transcript.inc"
.include "transcript_spacing.inc"
.include "chat_desk.inc"
.endif
.include "terminal_output.inc"
.ifndef ACTION_PANEL
.include "terminal_inspector.inc"
.endif
.endif

.ifdef CHAT_V1
.byte "TOKENS4SNES-CHAT-FONT",0
chat_font_letters: .res 27*8,0
chat_font_symbols: .res 15*8,0
chat_font_lower: .res 26*8,0
.endif
.ifdef CHAT_QUICK
.include "quick_math.inc"
.include "quick_search.inc"
.include "quick_prefix.inc"
.endif

; The marker and each table are one data line. The auditor judges the first
; instruction on a data line and does not read a later instruction in those
; bytes. Keep each glyph and each table on one line.
marker:
    .byte "TOKENS4SNES-PADSCREEN", 0
script:
    .byte 28
    ; Tile 0 is blank. Tiles 1..26 are A..Z and tile 27 marks the key cursor.
    ; Plane 0 holds each glyph. Most are 3x5. M and W are 5x5 and N is 4x5
    ; so that they stay distinct from H, U and V.
    .byte $00, $10, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00, $00
    .byte $00, $10, $40, $00, $a0, $00, $e0, $00, $a0, $00, $a0, $00, $00, $00, $00, $00, $00, $00
    .byte $00, $10, $c0, $00, $a0, $00, $c0, $00, $a0, $00, $c0, $00, $00, $00, $00, $00, $00, $00
    .byte $00, $10, $60, $00, $80, $00, $80, $00, $80, $00, $60, $00, $00, $00, $00, $00, $00, $00
    .byte $00, $10, $c0, $00, $a0, $00, $a0, $00, $a0, $00, $c0, $00, $00, $00, $00, $00, $00, $00
    .byte $00, $10, $e0, $00, $80, $00, $c0, $00, $80, $00, $e0, $00, $00, $00, $00, $00, $00, $00
    .byte $00, $10, $e0, $00, $80, $00, $c0, $00, $80, $00, $80, $00, $00, $00, $00, $00, $00, $00
    .byte $00, $10, $60, $00, $80, $00, $a0, $00, $a0, $00, $60, $00, $00, $00, $00, $00, $00, $00
    .byte $00, $10, $a0, $00, $a0, $00, $e0, $00, $a0, $00, $a0, $00, $00, $00, $00, $00, $00, $00
    .byte $00, $10, $e0, $00, $40, $00, $40, $00, $40, $00, $e0, $00, $00, $00, $00, $00, $00, $00
    .byte $00, $10, $20, $00, $20, $00, $20, $00, $a0, $00, $40, $00, $00, $00, $00, $00, $00, $00
    .byte $00, $10, $a0, $00, $a0, $00, $c0, $00, $a0, $00, $a0, $00, $00, $00, $00, $00, $00, $00
    .byte $00, $10, $80, $00, $80, $00, $80, $00, $80, $00, $e0, $00, $00, $00, $00, $00, $00, $00
    .byte $00, $10, $88, $00, $d8, $00, $a8, $00, $88, $00, $88, $00, $00, $00, $00, $00, $00, $00
    .byte $00, $10, $90, $00, $d0, $00, $b0, $00, $90, $00, $90, $00, $00, $00, $00, $00, $00, $00
    .byte $00, $10, $40, $00, $a0, $00, $a0, $00, $a0, $00, $40, $00, $00, $00, $00, $00, $00, $00
    .byte $00, $10, $c0, $00, $a0, $00, $c0, $00, $80, $00, $80, $00, $00, $00, $00, $00, $00, $00
    .byte $00, $10, $40, $00, $a0, $00, $a0, $00, $e0, $00, $60, $00, $00, $00, $00, $00, $00, $00
    .byte $00, $10, $c0, $00, $a0, $00, $c0, $00, $a0, $00, $a0, $00, $00, $00, $00, $00, $00, $00
    .byte $00, $10, $60, $00, $80, $00, $40, $00, $20, $00, $c0, $00, $00, $00, $00, $00, $00, $00
    .byte $00, $10, $e0, $00, $40, $00, $40, $00, $40, $00, $40, $00, $00, $00, $00, $00, $00, $00
    .byte $00, $10, $a0, $00, $a0, $00, $a0, $00, $a0, $00, $e0, $00, $00, $00, $00, $00, $00, $00
    .byte $00, $10, $a0, $00, $a0, $00, $a0, $00, $40, $00, $40, $00, $00, $00, $00, $00, $00, $00
    .byte $00, $10, $88, $00, $88, $00, $a8, $00, $d8, $00, $88, $00, $00, $00, $00, $00, $00, $00
    .byte $00, $10, $a0, $00, $a0, $00, $40, $00, $a0, $00, $a0, $00, $00, $00, $00, $00, $00, $00
    .byte $00, $10, $a0, $00, $a0, $00, $40, $00, $40, $00, $40, $00, $00, $00, $00, $00, $00, $00
    .byte $00, $10, $e0, $00, $20, $00, $40, $00, $80, $00, $e0, $00, $00, $00, $00, $00, $00, $00
    .byte $00, $10, $20, $00, $30, $00, $38, $00, $30, $00, $20, $00, $00, $00, $00, $00, $00, $00
    ; QWERTY rows, then widths, then the button script.
    ; Left, up, nine rights, commit, down, eight lefts, commit,
    ; two rights, commit, two downs, ten rights, commit.
    .byte $00, $1a, 17, 23, 5, 18, 20, 25, 21, 9, 15, 16, 1, 19, 4, 6, 7, 8, 10, 11, 12, 26, 24, 3, 22, 2, 14, 13
    .byte $00, $03, 10, 9, 7
    .byte $00, $26, 1, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 4, 2, 1, 1, 1, 1, 1, 1, 1, 1, 4, 0, 0, 4, 2, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 4

.segment "HEADER"
title:
    .byte "PAD SCREEN"
    .res 21 - (* - title), $20
    .byte $20, $00, $05, $00, $01, $00, $00
    .word $0000
    .word $0000

.segment "VECTORS"
    .word $0000, $0000
    .word rti_stub, rti_stub, rti_stub, rti_stub
    .word $0000, rti_stub
    .word $0000, $0000
    .word rti_stub, $0000, rti_stub, rti_stub
    .word reset, rti_stub
