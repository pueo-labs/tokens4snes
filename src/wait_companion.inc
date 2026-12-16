; Reusable 65816 Wait Companion Kit (#97, #15).
; Relocatable direct-page component: uses caller's D page offsets $20..$2F
; (non-overlapping with story_runtime.inc $00..$1B).
;
; Caller defines before .include "wait_companion.inc":
;   WC_OAM_BUF   = 544-byte WRAM OAM staging table (512 B low + 32 B high)
;   WC_BG3_ROW   = 64-byte WRAM BG3 status line (32 tilemap words)
;   WC_TRACE_BUF = 256-byte WRAM trace ring (64 x 4 B: [pose, layer, nmi_lo, epoch])
;   WC_BG3_VRAM  = VRAM word address of BG3 status row (e.g. $4360 = row 27)
;   WC_BASE_X    = companion metasprite screen X (e.g. 216)
;   WC_BASE_Y    = companion metasprite screen Y (e.g. 144)
;
; Hooks (A8/I16 entry and exit; preserves caller's D register and DBR):
;   wc_init       : initialize companion state, 16x32 OAM sprites, and IDLE status
;   wc_set_pose   : A = pose (0..9), Y lo = layer/arg -> update OAM, BG3 text, & trace
;   wc_react_step : A = layer (1..5 -> L1..L5, 6=SAMPLE, 7=COMMIT) -> react to real model step
;   wc_poke       : respond to player poke (L button) without mutating model/token state
;   wc_oam_dma    : VBlank OAM + BG3 status row DMA (mode-7 safe, bounded scanlines)

WC_POSE       = $20         ; u8  current pose 0..9
WC_LAYER      = $21         ; u8  current layer 0..5
WC_DIRTY      = $22         ; u8  1 when OAM + BG3 row need VBlank DMA
WC_TRACE_POS  = $23         ; u8  0..63 next trace entry index
WC_POKE_CNT   = $24         ; u8  total player pokes recorded
WC_DMA_CNT    = $26         ; u16 total VBlank companion DMAs executed
WC_SEEN_MASK  = $28         ; u16 bitmask of poses visited (bits 0..9)
WC_TMP0       = $2a         ; u16 scratch

WC_POSE_IDLE   = 0
WC_POSE_L1     = 1
WC_POSE_L2     = 2
WC_POSE_L3     = 3
WC_POSE_L4     = 4
WC_POSE_L5     = 5
WC_POSE_SAMPLE = 6
WC_POSE_COMMIT = 7
WC_POSE_POKE   = 8
WC_POSE_CANCEL = 9

.proc wc_init
    .a8
    .i16
    stz z:WC_POSE
    stz z:WC_LAYER
    stz z:WC_TRACE_POS
    stz z:WC_POKE_CNT
    rep #$20
    .a16
    stz z:WC_DMA_CNT
    stz z:WC_SEEN_MASK
    ; Hide all 128 OAM sprites off-screen (Y = $E0)
    ldx #0
@clr_lo:
    lda #$e000
    sta a:WC_OAM_BUF,x
    lda #$0000
    sta a:WC_OAM_BUF+2,x
    inx
    inx
    inx
    inx
    cpx #512
    bne @clr_lo
    ldx #0
    lda #$0000
@clr_hi:
    sta a:WC_OAM_BUF+512,x
    inx
    inx
    cpx #32
    bne @clr_hi
    sep #$20
    .a8
    ; Enable 16x16 size bit on sprites 0 and 1 (stacked 16x32 metasprite!)
    ; High OAM byte 0: sprite 0 bits [1:0] = %10 (large), sprite 1 bits [3:2] = %10 (large) -> $0A
    lda #$0a
    sta a:WC_OAM_BUF+512
    lda #WC_POSE_IDLE
    ldy #0
    jsr wc_set_pose
    rts
.endproc

; Set companion pose (A = pose 0..9, Y lo = layer/arg), stage 16x32 metasprite OAM + BG3 row,
; and append a 4-byte runtime-hook trace record to WC_TRACE_BUF.
.proc wc_set_pose
    .a8
    .i16
    sta z:WC_POSE
    tya
    sta z:WC_LAYER

    ; Set bit (1 << pose) in WC_SEEN_MASK
    rep #$20
    .a16
    lda z:WC_POSE
    and #$000f
    asl a
    tax
    lda f:wc_pose_bits,x
    ora z:WC_SEEN_MASK
    sta z:WC_SEEN_MASK
    sep #$20
    .a8

    ; Append 4-byte trace entry: [pose, layer, W_NMI_CNT_lo, RT_EPOCH_lo]
    lda z:WC_TRACE_POS
    cmp #64
    bcs @trace_full
    rep #$20
    .a16
    and #$003f
    asl a
    asl a
    tax
    sep #$20
    .a8
    lda z:WC_POSE
    sta a:WC_TRACE_BUF+0,x
    lda z:WC_LAYER
    sta a:WC_TRACE_BUF+1,x
    lda a:W_NMI_CNT
    sta a:WC_TRACE_BUF+2,x
    lda z:RT_EPOCH
    sta a:WC_TRACE_BUF+3,x
    inc z:WC_TRACE_POS
@trace_full:

    ; Stage 16x32 metasprite (2 stacked 16x16 sprites: top = spr0, bottom = spr1).
    ; Slight vertical bob on odd poses for lively reading-lamp presence!
    lda z:WC_POSE
    and #$01
    eor #$ff
    inc a                   ; 0 or -1
    clc
    adc #WC_BASE_Y
    sta a:WC_OAM_BUF+1      ; spr0 Y
    clc
    adc #16
    sta a:WC_OAM_BUF+5      ; spr1 Y

    lda #WC_BASE_X
    sta a:WC_OAM_BUF+0      ; spr0 X
    sta a:WC_OAM_BUF+4      ; spr1 X

    ; Non-overlapping 16x16 OBJ VRAM 2D tile roots (2 tile rows per 4 poses)
    rep #$20
    .a16
    lda z:WC_POSE
    and #$000f
    tax
    sep #$20
    .a8
    lda f:wc_pose_tiles,x
    sta a:WC_OAM_BUF+2      ; spr0 tile
    clc
    adc #2
    sta a:WC_OAM_BUF+6      ; spr1 tile

    lda #$30                ; high priority, palette 0
    sta a:WC_OAM_BUF+3
    sta a:WC_OAM_BUF+7

    ; Stage BG3 status line into WC_BG3_ROW (32 words, 16-char fixed label + spaces)
    rep #$20
    .a16
    ldx #0
    lda #$2400              ; highlight palette space
@clr_row:
    sta a:WC_BG3_ROW,x
    inx
    inx
    cpx #64
    bne @clr_row

    lda z:WC_POSE
    and #$000f
    asl a
    asl a
    asl a
    asl a                   ; pose * 16
    tax
    ldy #4                  ; indent 2 tiles from left edge
    sep #$20
    .a8
    lda #16
    sta z:WC_TMP0
@cp_lbl:
    lda f:wc_status_tbl,x
    jsr wc_ascii_tile
    rep #$20
    .a16
    and #$00ff
    ora #$2400
    sta a:WC_BG3_ROW,y
    sep #$20
    .a8
    inx
    iny
    iny
    dec z:WC_TMP0
    bne @cp_lbl

    lda #1
    sta z:WC_DIRTY
    rts
.endproc

; React to a real model-step event (A = 1..5 layer, 6=SAMPLE, 7=COMMIT).
.proc wc_react_step
    .a8
    .i16
    pha
    rep #$20
    .a16
    and #$000f
    tay
    sep #$20
    .a8
    pla
    jmp wc_set_pose
.endproc

; Player poke hook (L button): records poke & shows POKE pose without mutating model state!
.proc wc_poke
    .a8
    .i16
    inc z:WC_POKE_CNT
    lda #WC_POSE_POKE
    ldy #0
    jmp wc_set_pose
.endproc

; Inline VBlank DMA macro (zero JSR so NMI preflight window scan stays 100% happy!).
; Entry: A8, I16, DBR = $00, D = caller's relocated kit direct page.
.macro wc_vblank_dma
    .a8
    .i16
    lda z:WC_DIRTY
    beq :+
    stz a:$2102
    stz a:$2103
    stz a:$4300
    lda #$04
    sta a:$4301
    ldx #WC_OAM_BUF
    stx a:$4302
    stz a:$4304
    ldx #544
    stx a:$4305
    lda #$01
    sta a:$420b

    lda #$80
    sta a:$2115
    ldx #WC_BG3_VRAM
    stx a:$2116
    lda #$01
    sta a:$4300
    lda #$18
    sta a:$4301
    ldx #WC_BG3_ROW
    stx a:$4302
    stz a:$4304
    ldx #64
    stx a:$4305
    lda #$01
    sta a:$420b

    stz z:WC_DIRTY
    rep #$20
    .a16
    inc z:WC_DMA_CNT
    sep #$20
    .a8
:
.endmacro

; VBlank DMA transfer of 544-byte OAM buffer + 64-byte BG3 status row.
; Uses absolute PPU/DMA addresses so relocated direct page D works seamlessly!
.proc wc_oam_dma
    wc_vblank_dma
    rts
.endproc

.proc wc_ascii_tile
    .a8
    .i16
    cmp #' '
    beq @sp
    cmp #'A'
    bcc @dig
    cmp #'Z'+1
    bcs @sp
    sec
    sbc #'A'-1
    rts
@dig:
    cmp #'0'
    bcc @sym
    cmp #'9'+1
    bcs @sym
    sec
    sbc #'0'-27
    rts
@sym:
    cmp #'/'
    beq @sl
    cmp #'!'
    beq @ex
@sp:
    lda #0
    rts
@sl:
    lda #39
    rts
@ex:
    lda #40
    rts
.endproc

wc_pose_bits:
    .word $0001, $0002, $0004, $0008, $0010, $0020, $0040, $0080
    .word $0100, $0200, $0400, $0800, $1000, $2000, $4000, $8000

; Non-overlapping 16x16 OBJ tile roots across the 16-tile-wide OBJ VRAM grid
wc_pose_tiles:
    .byte $00, $04, $08, $0c, $20, $24, $28, $2c
    .byte $40, $44, $48, $4c, $60, $64, $68, $6c

; 10 x 16-byte fixed status strings for BG3 status row
wc_status_tbl:
    .byte "IDLE            "
    .byte "THINKING L1/5   "
    .byte "THINKING L2/5   "
    .byte "THINKING L3/5   "
    .byte "THINKING L4/5   "
    .byte "THINKING L5/5   "
    .byte "SAMPLING        "
    .byte "COMMITTED       "
    .byte "POKE! STILL ON  "
    .byte "CANCELLED       "
