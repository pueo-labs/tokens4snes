; Signal Watch (#20, #15, #97): second standalone Game Maker genre.
; Coastal lighthouse watch-post mystery consuming BOTH story_runtime.inc AND
; wait_companion.inc on relocated direct page D=$1200, with 8 KiB battery SRAM.
;
; Aesthetic: period 1991-1995 coastal night watch (Mode 1 BG3 + OBJ):
;   Field = deep sea ($20A3), Ink = lantern cream ($6B9B), Highlight = signal amber ($1EFE).
; Controls (pad only):
;   LEFT/RIGHT : Select watch station (0=Foghorn Log, 1=Barometer, 2=Harbor Beacon)
;   A          : Inspect station via story_runtime.inc (or file ending at Beacon!)
;   X          : Run live 5-step watch forecast (wait_companion poses, B-cancellable!)
;   B          : Cancel active forecast immediately (preserves clues & ending!)
;   START      : Commit watch ledger to battery SRAM ($70:0000)
; Mode-7 safe: zero writes to $211B-$2120 or $4202/$4203.

.p816
.smart
.include "hw.inc"
.include "ppu_init.inc"

RDNMI        = $4210
HVBJOY       = $4212
JOY1L        = $4218
SRAM_WATCH   = $700000

KIT_DP       = $1200
RT_FRAGMENT_CAP = 32

WC_OAM_BUF   = $1400
WC_BG3_ROW   = $1640
WC_TRACE_BUF = $1700
WC_BG3_VRAM  = $4360
WC_BASE_X    = 216
WC_BASE_Y    = 144

; WRAM state ($0200..$027F, verified by signal-watch / game-maker verify)
W_CANARY     = $01b0        ; u16 = $AC35
W_READY      = $0200        ; u8  = 1 when booted
W_STATION    = $0201        ; u8  = 0..2
W_CLUES      = $0202        ; u8  = bitmask (bit 0 = Log, bit 1 = Barometer) -> 0..3
W_ENDING     = $0203        ; u8  = 0=open, 1=SOUND WARNING (clues==3), 2=HOLD CLEAR (clues<3)
W_VISITS     = $0204        ; u8  = persisted visit counter
W_FORECAST   = $0205        ; u8  = 1 when live forecast completed
W_CANCELS    = $0206        ; u8  = count of live B cancellations
W_IN_LIVE    = $0207        ; u8  = 1 during live forecast (enables NMI B-cancel)
W_SRAM_OK    = $0208        ; u8  = 1 if cold boot restored valid SRAM watch ledger
W_STALE_FRAG = $0209        ; u8  = bytes read after cancel (MUST be 0)
W_NMI_CNT    = $020a        ; u16 = hardware VBlank NMI count
W_LAST_PAD   = $020c        ; u16
W_EDGE       = $020e        ; u16
W_TEXT_CRC   = $0210        ; u16 = CRC-16 of active W_TEXT_BUF (32 B)
W_CRC_TMP    = $0212        ; u16
W_REQ_MODE   = $0214        ; u8  = 0=station lookup, 1=live 5-step forecast
W_SRAM_BUF   = $0220        ; 16 B SRAM staging record
W_TEXT_BUF   = $0240        ; 32 B active station/forecast fragment text

CANARY_VAL   = $ac35

.segment "CODE"

.include "story_runtime.inc"
.include "wait_companion.inc"

.proc rti_stub
    rti
.endproc

.proc nmi_handler
    php
    rep #$30
    .a16
    .i16
    pha
    phx
    phy
    phb
    phd
    lda #KIT_DP
    tcd
    sep #$20
    .a8
    lda #$00
    pha
    plb
    lda a:RDNMI
    rep #$20
    .a16
    inc a:W_NMI_CNT
    sep #$20
    .a8
    wc_vblank_dma
    rep #$30
    .a16
    .i16
    pld
    plb
    ply
    plx
    pla
    plp
    rti
.endproc

.proc poll_frame
    .a8
    .i16
    rep #$20
    .a16
    lda a:W_NMI_CNT
@w:
    cmp a:W_NMI_CNT
    beq @w
    sep #$20
    .a8
@jb:
    lda a:HVBJOY
    and #$01
    bne @jb
    lda a:W_IN_LIVE
    beq @no_c
    lda a:JOY1L+1
    bit #$80
    beq @no_c
    rep #$20
    .a16
    lda #1
    sta z:RT_CANCEL_REQ
    sep #$20
    .a8
@no_c:
    rep #$20
    .a16
    lda a:W_LAST_PAD
    eor #$ffff
    and a:JOY1L
    sta a:W_EDGE
    lda a:JOY1L
    sta a:W_LAST_PAD
    sep #$20
    .a8
    rts
.endproc

; Editable station facts (edited directly by authors in game-maker verify tests!)
station_tbl:
    .word fact_log, fact_baro, fact_beacon, fact_live
fact_log:    .asciiz "FOGHORN HEARD AT THREE BELLS"
fact_baro:   .asciiz "BAROMETER DROPPED FAST"
fact_beacon: .asciiz "HARBOR BEACON READY TO FILE"
fact_live:   .asciiz "WATCH FORECAST: SQUALL NEAR"

; Story runtime backend hook (A16/I16, D=$1200).
.proc rt_advance
    .a16
    .i16
    sep #$20
    .a8
    lda a:W_REQ_MODE
    beq @lookup

    ; Live 5-step forecast: steps through L1..L5 via wait_companion.inc, checking RT_CANCEL_REQ!
    ldy #1
@l_lp:
    cpy #6
    bcs @live_done
    rep #$20
    .a16
    lda z:RT_CANCEL_REQ
    beq @step_ok
    lda #0
    clc
    rts
@step_ok:
    sep #$20
    .a8
    tya
    phy
    jsr wc_react_step
    jsr poll_frame
    ply
    iny
    bra @l_lp

@live_done:
    rep #$20
    .a16
    lda z:RT_CANCEL_REQ
    beq @do_sample
    lda #0
    clc
    rts
@do_sample:
    sep #$20
    .a8
    lda #WC_POSE_SAMPLE
    jsr wc_react_step
    jsr poll_frame
    rep #$20
    .a16
    lda z:RT_CANCEL_REQ
    beq @sample_ok
    lda #0
    clc
    rts
@sample_ok:
    sep #$20
    .a8
    lda #3                  ; fact_live
    bra @copy_idx

@lookup:
    lda a:W_STATION
    cmp #3
    bcc @copy_idx
    lda #0

@copy_idx:
    rep #$20
    .a16
    and #$0003
    asl a
    tax
    lda f:station_tbl,x
    tay
    sep #$20
    .a8
    ldx #0
@clr:
    stz a:W_TEXT_BUF,x
    inx
    cpx #32
    bne @clr
    ldx #0
@cp:
    lda a:0,y
    beq @cp_done
    sta a:W_TEXT_BUF,x
    iny
    inx
    cpx #31
    bcc @cp
@cp_done:
    rep #$20
    .a16
    txa
    sec
    rts
.endproc

; CRC-16 CCITT over [X .. X+Y). Result in W_CRC_TMP.
.proc crc16_wram
    .a8
    .i16
    rep #$20
    .a16
    lda #$ffff
    sta a:W_CRC_TMP
    sep #$20
    .a8
@b:
    cpy #0
    beq @dn
    lda a:0,x
    eor a:W_CRC_TMP+1
    sta a:W_CRC_TMP+1
    phx
    ldx #8
@bit:
    rep #$20
    .a16
    lda a:W_CRC_TMP
    asl a
    bcc @nx
    eor #$1021
@nx:
    sta a:W_CRC_TMP
    sep #$20
    .a8
    dex
    bne @bit
    plx
    inx
    dey
    bra @b
@dn:
    rts
.endproc

.proc save_sram_watch
    .a8
    .i16
    lda #'S'
    sta a:W_SRAM_BUF+0
    lda #'W'
    sta a:W_SRAM_BUF+1
    lda #'0'
    sta a:W_SRAM_BUF+2
    lda #'1'
    sta a:W_SRAM_BUF+3
    lda a:W_STATION
    sta a:W_SRAM_BUF+4
    lda a:W_CLUES
    sta a:W_SRAM_BUF+5
    lda a:W_ENDING
    sta a:W_SRAM_BUF+6
    lda a:W_VISITS
    sta a:W_SRAM_BUF+7
    lda a:W_FORECAST
    sta a:W_SRAM_BUF+8
    lda a:W_TEXT_CRC+0
    sta a:W_SRAM_BUF+9
    lda a:W_TEXT_CRC+1
    sta a:W_SRAM_BUF+10
    stz a:W_SRAM_BUF+11
    stz a:W_SRAM_BUF+12
    stz a:W_SRAM_BUF+13

    ldx #W_SRAM_BUF
    ldy #14
    jsr crc16_wram
    rep #$20
    .a16
    lda a:W_CRC_TMP
    sta a:W_SRAM_BUF+14
    sep #$20
    .a8

    ldx #0
@wr:
    lda a:W_SRAM_BUF,x
    sta f:SRAM_WATCH,x
    inx
    cpx #16
    bne @wr
    rts
.endproc

.proc load_sram_watch
    .a8
    .i16
    ldx #0
@rd:
    lda f:SRAM_WATCH,x
    sta a:W_SRAM_BUF,x
    inx
    cpx #16
    bne @rd
    lda a:W_SRAM_BUF+0
    cmp #'S'
    bne @no
    lda a:W_SRAM_BUF+1
    cmp #'W'
    bne @no
    lda a:W_SRAM_BUF+2
    cmp #'0'
    bne @no
    lda a:W_SRAM_BUF+3
    cmp #'1'
    bne @no
    ldx #W_SRAM_BUF
    ldy #14
    jsr crc16_wram
    rep #$20
    .a16
    lda a:W_CRC_TMP
    cmp a:W_SRAM_BUF+14
    sep #$20
    .a8
    bne @no
    lda a:W_SRAM_BUF+4
    sta a:W_STATION
    lda a:W_SRAM_BUF+5
    sta a:W_CLUES
    lda a:W_SRAM_BUF+6
    sta a:W_ENDING
    lda a:W_SRAM_BUF+7
    inc a
    sta a:W_VISITS
    lda a:W_SRAM_BUF+8
    sta a:W_FORECAST
    lda #1
    sta a:W_SRAM_OK
    rts
@no:
    lda #1
    sta a:W_VISITS
    stz a:W_SRAM_OK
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
    lda #KIT_DP
    tcd
    sep #$20
    .a8
    lda #$00
    pha
    plb
    lda #$80
    sta a:INIDISP
    ppu_quiet
    stz a:NMITIMEN
    stz a:HDMAEN

    rep #$20
    .a16
    lda #CANARY_VAL
    sta a:W_CANARY
    ldx #0
@clr:
    stz a:$0200,x
    inx
    inx
    cpx #$0080
    bne @clr
    lda #$ffff
    sta a:W_LAST_PAD
    sep #$20
    .a8

    lda #$09
    sta a:BGMODE
    lda #$14
    sta a:TM
    lda #$00                ; 8x8 and 16x16 sprites, OBJ base $0000 (non-overlapping with BG3 $4000)
    sta a:OBJSEL
    lda #$40
    sta a:BG3SC
    lda #$03
    sta a:BG34NBA
    stz a:BG3HOFS
    stz a:BG3HOFS
    stz a:BG3VOFS
    stz a:BG3VOFS

    stz a:CGADD
    ldx #0
@pal:
    lda f:watch_pal,x
    sta a:CGDATA
    inx
    cpx #16
    bne @pal

    jsr wc_init
    rep #$20
    .a16
    lda #1
    jsr rt_init
    sep #$20
    .a8
    jsr load_sram_watch

    lda #1
    sta a:W_READY
    lda #$0f
    sta a:INIDISP
    lda #$81
    sta a:NMITIMEN

    jsr poll_frame
    rep #$20
    .a16
    stz a:W_LAST_PAD
    sep #$20
    .a8

@main_loop:
    jsr poll_frame
    rep #$20
    .a16
    lda a:W_EDGE
    bne @has_btn
    sep #$20
    .a8
    bra @main_loop

@has_btn:
    .a16
    bit #$0100              ; RIGHT: next station (0..2)
    beq @chk_left
    sep #$20
    .a8
    lda a:W_STATION
    inc a
    cmp #3
    bcc @st_r
    lda #0
@st_r:
    sta a:W_STATION
    jmp @main_loop

@chk_left:
    .a16
    bit #$0200              ; LEFT: prev station (0..2)
    beq @chk_a
    sep #$20
    .a8
    lda a:W_STATION
    bne @dec_l
    lda #3
@dec_l:
    dec a
    sta a:W_STATION
    jmp @main_loop

@chk_a:
    .a16
    bit #$0080              ; A: inspect station via story_runtime.inc / file ending at Beacon!
    bne :+
    jmp @chk_x
:
    sep #$20
    .a8
    stz a:W_REQ_MODE
    rep #$20
    .a16
    lda #1
    sta z:RT_PROMPT_LEN
    sta z:RT_OUTPUT_LIMIT
    lda #W_STATION
    sta z:RT_PROMPT_ADDR
    stz z:RT_PROMPT_BANK
    jsr rt_begin_job
    jsr rt_step
    lda z:RT_EPOCH
    jsr rt_get_fragment
    sep #$20
    .a8
    ldx #W_TEXT_BUF
    ldy #32
    jsr crc16_wram
    rep #$20
    .a16
    lda a:W_CRC_TMP
    sta a:W_TEXT_CRC
    sep #$20
    .a8
    lda a:W_STATION
    beq @clue0
    cmp #1
    beq @clue1
    ; Station 2 (Harbor Beacon): deterministic ending authority!
    lda a:W_CLUES
    cmp #3
    beq @end_warn
    lda #2                  ; HOLD CLEAR (clues < 3)
    sta a:W_ENDING
    bra @a_done
@end_warn:
    lda #1                  ; SOUND WARNING (both clues == 3!)
    sta a:W_ENDING
    bra @a_done
@clue0:
    lda a:W_CLUES
    ora #$01
    sta a:W_CLUES
    bra @a_done
@clue1:
    lda a:W_CLUES
    ora #$02
    sta a:W_CLUES
@a_done:
    lda #WC_POSE_COMMIT
    jsr wc_react_step
    jmp @main_loop

@chk_x:
    .a16
    bit #$0040              ; X: live 5-step watch forecast (interruptible by B!)
    bne :+
    jmp @chk_st
:
    sep #$20
    .a8
    lda #1
    sta a:W_REQ_MODE
    sta a:W_IN_LIVE
    rep #$20
    .a16
    lda #1
    sta z:RT_PROMPT_LEN
    sta z:RT_OUTPUT_LIMIT
    lda #W_STATION
    sta z:RT_PROMPT_ADDR
    stz z:RT_PROMPT_BANK
    jsr rt_begin_job
    jsr rt_step
    cmp #RT_CANCELLED
    beq @x_canc
    lda z:RT_EPOCH
    jsr rt_get_fragment
    sep #$20
    .a8
    stz a:W_IN_LIVE
    lda #1
    sta a:W_FORECAST
    lda #WC_POSE_COMMIT
    jsr wc_react_step
    jmp @main_loop
@x_canc:
    lda z:RT_EPOCH
    jsr rt_get_fragment
    sep #$20
    .a8
    sta a:W_STALE_FRAG
    stz a:W_IN_LIVE
    inc a:W_CANCELS
    lda #WC_POSE_CANCEL
    ldy #0
    jsr wc_set_pose
    jmp @main_loop

@chk_st:
    .a16
    bit #$1000              ; START: save watch ledger to battery SRAM
    beq @done_btn
    sep #$20
    .a8
    jsr save_sram_watch
@done_btn:
    sep #$20
    .a8
    jmp @main_loop
.endproc

marker_str:
    .byte "TOKENS4SNES-SIGNAL-WATCH",0

; Period coastal night-watch palette: deep sea ($20A3), cream ($6B9B), navy ($1041), amber ($1EFE)
watch_pal:
    .word $20a3, $6b9b, $1041, $6b9b
    .word $20a3, $1efe, $1041, $1efe

.segment "HEADER"
    .byte "SIGNAL WATCH GENRE 2 "
    .byte $20, $02, $05, $03, $01, $00, $00
    .word $0000, $0000

.segment "VECTORS"
    .word $0000, $0000
    .word rti_stub, rti_stub, rti_stub, nmi_handler
    .word $0000, rti_stub
    .word $0000, $0000
    .word rti_stub, $0000, rti_stub, rti_stub
    .word reset, rti_stub
