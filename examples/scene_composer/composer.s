; Scene Composer. A caption becomes a scene, built live on screen.
;
; Original 65816. A keyword planner turns the chosen caption into a plan,
; then the composer blocks out zones, fills the far and near layers with
; metatiles under edge constraints, places subjects, scatters details and
; runs a critic that revises its own work. Every loop stops on a work
; count, so both emulator cores reach the same state. The Rust reference
; in tools/tokens4snes-cli/src/composer_ref.rs is the specification.
;
; Mode 1. BG1 near layer and BG2 far layer are 4bpp, BG3 carries text.
; VRAM words: BG CHR $0000, BG3 CHR $4000, BG1 map $5000, BG2 map $5400,
; BG3 map $5800, OBJ CHR $6000. HDMA channel 7 paints the sky into
; colour 0. The NMI handler never touches the PPU multiplier, the mode 7
; registers or the scroll registers.
.p816
.smart
.include "hw.inc"
.include "ppu_init.inc"

; Fixed colours for the optional colour math experiment, five bits each.
; tools/tokens4snes-cli/src/color_math.rs holds the same values.
CM_GLOW_R = 5
CM_GLOW_G = 3
CM_GLOW_B = 0
CM_MIST_R = 2
CM_MIST_G = 3
CM_MIST_B = 4
CM_INK_R = 1
CM_INK_G = 2
CM_INK_B = 2
CM_SHEEN_R = 4
CM_SHEEN_G = 3
CM_SHEEN_B = 2
; The banded glow keeps colour math off the signature box and the panel.
; The box is the signature's text pixels and the pixels beside them.
CM_BAND_TOP = 143
CM_BAND_ROWS = 9
CM_BAND_LEFT = 207
CM_BAND_RIGHT = 237

; ---------------------------------------------------------------- memory
; Direct page. D is zero throughout.
T0 = $00
T1 = $02
T2 = $04
T3 = $06
T4 = $08
T5 = $0a
T6 = $0c
T7 = $0e
DONE = $10                    ; 1 once the final screen and readback are ready
PADE = $12                    ; fresh button edges
LAST_PAD = $14
MUL_LO = $16
MUL_HI = $18
REM = $1a
MX = $1c
PSTR = $20                    ; long pointer to text
PX = $24                      ; generic long pointers
PY = $28
PZ = $2c
P_DIR = $30                   ; thirteen kit pointers, four bytes apart
P_META0 = $30
P_META1 = $34
P_BUCK0 = $38
P_BUCK1 = $3c
P_BIDS0 = $40
P_BIDS1 = $44
P_ADJ0 = $48
P_ADJ1 = $4c
P_BLOCK = $50
P_SUBJ = $54
P_PAL = $58
P_BGCHR = $5c
P_OBJCHR = $60
PM = $64                      ; current layer: metas, buckets, ids, adjacency
PB = $68
PI = $6c
PA = $70
PT = $74                      ; current blockout target for the layer
U0 = $80
U1 = $82
U2 = $84
U3 = $86
U4 = $88
U5 = $8a
U6 = $8c
U7 = $8e
U8 = $90
U9 = $92
U10 = $94
U11 = $96
U12 = $98
U13 = $9a
U14 = $9c
U15 = $9e
V0 = $a0
V1 = $a2
V2 = $a4
V3 = $a6
V4 = $a8
V5 = $aa
V6 = $ac
V7 = $ae
V8 = $b0
V9 = $b2
V10 = $b4
V11 = $b6
W0 = $c0
W1 = $c2
W2 = $c4
W3 = $c6
W4 = $c8
W5 = $ca
W6 = $cc
W7 = $ce
W8 = $d0
W9 = $d2
W10 = $d4
W11 = $d6
X0 = $e0
X1 = $e2
X2 = $e4
X3 = $e6
X4 = $e8
X5 = $ea
X6 = $ec
X7 = $ee

; NMI shared bytes, read and written with absolute stores only.
NMI_COUNT = $0100
NMI_ON = $0102
TIMER_RUN = $0103
FRAMES = $0104                ; fields counted while the timer runs
ACC = $0106                   ; 16-bit fraction, 10905 per field
T_H = $0108                   ; timer digit tiles: hundreds, tens, units, tenths
T_T = $0109
T_U = $010a
T_F = $010b
PAINTER_ON = $010c
PAINT_X = $010d
PAINT_Y = $010e
MENU_SEL = $0110
PAINT_T = $0114               ; painter tile, low byte
PAINT_A = $0115               ; painter attribute: palette, priority, flip
PAINT_M = $0116               ; NMI_COUNT bit that swaps the two frames
NAR_OVF = $0118               ; nonzero once a narration row overflowed
SKY_PTR = $011a               ; channel 7 table address, written by the NMI
S_SP = $011c                  ; saved stack pointers of the two threads
P_SP = $011e
P_FIELD = $0120               ; field in which the show last ran
P_DONE = $0122                ; 1 once the show has signed
EV_HEAD = $0124               ; snapshot queue: next for the show
EV_TAIL = $0126               ; next for the solver
SN_ISSUE = $0128              ; snapshot fields the solver fills in
SN_KEPT = $012a
SN_T = $012c
FINISH_INDEX = $012e          ; one byte, only used after the signature
P_DP = $0d00                  ; the show's direct page
P_STACK = $0eff               ; the show's stack, $0E00 to $0EFF
EV_META = $7f0380             ; 32 snapshot slots of 1 KiB in bank $7F

; Composer globals.
NSTEP = $0200
PLACEMENTS = $0202
BACKTRACKS = $0204
CONTRA = $0206
EVALS = $0208
TRIED_TOTAL = $020a
SCORE = $020c
KEPT = $020e
ADDED = $0210
CAPTION = $0212
KIT = $0214
GALLERY = $0216
TIME = $0218
SEED = $021a
PRIMARY = $021c
LAND = $021e
NITEMS = $0220
NRELS = $0222
NSRELS = $0224
NPRELS = $0226
NPSRELS = $0228
FILL_PLACED = $022a
FILL_BT = $022c
LAYER = $022e
NWORDS = $0230
NTRIED = $0232
CRITICS = $0234
ISSUE_N = $0236
LAST_KIND = $0238
LAST_OBJ = $023a
LAST_ACT = $023c
LAST_P1 = $023e
LAST_P2 = $0240
NBLOCK = $0242
LAST_CELL = $0244
SHOW_OBJ = $0246              ; display only: subjects drawn once placed
ITEMS = $0250                 ; 8 x (key, count)
ITEM_OBJ = $0260              ; 8 bytes
RELS = $0270                  ; 16 x (a, r, b, 0)
SRELS = $02b0                 ; 8 x (a, r)
PRELS = $02c0                 ; plan relations before objects exist
PSRELS = $0300
WORDS = $0310                 ; up to 16 lexicon codes, $ff when unknown
TRIED = $0320                 ; 10 x (kind, obj, cell)
STEPLOG = $0400               ; 16 bytes per step
TEXT = $0800                  ; BG3 rows 20 to 27
OAMSH = $0a00
BG1SH = $1000
BG2SH = $1800
LABELS = $e000                ; BG3 rows 0 to 19: plan sketch labels
SOLVE = $c000                 ; solver scratch
TIE = $c000                   ; 160 words
INREG = $c140
ATTEMPTS = $c1e0
COUNTS = $c280
DBUILT = $c320
HIST = $c3c0                  ; 40 bytes
REGION = $c400                ; 160 bytes
REGLEN = $c4a0
CHOSEN = $c4b0                ; bucket indices
NCHOSEN = $c4ce
PEERS = $c4d0
STATE = $d000
G0 = $d000
G1 = $d140
OBJS = $d280
DETS = $d300
NOBJ = $d340
NDET = $d341
BLOCKOUT = $d342
MATS = $d400
SURF = $de00
STATE_LEN = $0ec0
HASH_LEN = $0344
SAVEA = $4000
SAVEB = $5000
DOMID = $6000                 ; [class][16] words
DOMCOST = $7400               ; [class][16] bytes
DOMLEN = $7e00
CANDID = $8000
CANDCOST = $8300
ISSUES = $8800                ; 128 x 8 bytes: kind, obj, cell, pen
SCAT = $9100                  ; 255 x (x, y)
READBACK = $a000

; Object record, 16 bytes.
O_KEY = 0
O_SUBJ = 1
O_VAR = 2
O_PAL = 3
O_X = 4
O_Y = 6
O_W = 8
O_H = 9
O_GROUND = 10
O_EMBED = 11
O_DEPTH = 12
O_FLAGS = 13
O_VOFF = 14
; Detail record, 8 bytes.
D_DET = 0
D_PAL = 1
D_X = 2
D_Y = 4
D_VOFF = 6

F_BG = 1
F_TILES = 2
F_PROP = 4
F_TC = 8
NONE = $ffff

R_ON = 1
R_BY = 2
R_IN = 3
R_UNDER = 4
R_NEARWATER = 5

G_LAND = 0
G_WATER = 1
G_FLOOR = 2
G_SKY = 3
G_WALL = 4
M_E = 0
M_WATER = 2
M_LAND = 3
M_WALL = 4
M_FLOOR = 5

K_LIGHTHOUSE = 0
K_PINE = 5
K_MOON = 6
K_KETTLE = 12
K_LAMP = 13
K_TABLE = 14
K_BELL = 15
K_LANTERN = 16
K_KEY = 17
K_CASE = 18
K_WINDOW = 19
K_WILLOW = 11
K_BOARD = 22

I_THIRDS = 1
I_HORIZON = 2
I_GROUND = 3
I_EDGE = 4
I_OVERLAP = 5
I_RELATION = 6
I_SEAM = 7
I_REPEAT = 8
I_BALANCE = 9

S_PLAN = 1
S_BLOCK = 2
S_FAR = 3
S_NEAR = 4
S_PLACE = 5
S_SCATTER = 6
S_CRITIC = 7
S_FINAL = 8

KIT_COAST = 0
KIT_POND = 1
KIT_INTERIOR = 2

; Text rows in the shadow.
ROW20 = TEXT
ROW21 = TEXT+64
ROW22 = TEXT+128
ROW23 = TEXT+192
ROW24 = TEXT+256
ROW25 = TEXT+320

; Signed branches after SEC / SBC: taken when the minuend was smaller,
; or at least as large, as the operand.
.macro BLTS target
    bvc *+5                    ; A is 16-bit: skip the three-byte EOR
    eor #$8000
    bmi target
.endmacro
.macro BGES target
    bvc *+5
    eor #$8000
    bpl target
.endmacro
; Long forms for targets out of branch range.
.macro JLTS target
    bvc *+5
    eor #$8000
    bpl *+5
    jmp target
.endmacro
.macro JGES target
    bvc *+5
    eor #$8000
    bmi *+5
    jmp target
.endmacro

.segment "CODE"
.byte "SCENE-COMPOSER", 0

; ---------------------------------------------------------------- reset
.proc reset
    sei
    clc
    xce
    cld
    rep #$30
    .a16
    .i16
    ldx #$1fff
    txs
    lda #0
    tcd
    phk
    plb
    sep #$20
    .a8
    lda #$80
    sta INIDISP
    stz NMITIMEN
    stz HDMAEN
    rep #$20
    .a16
    ; Clear DONE immediately so a dirty-WRAM boot never exposes stale $0010=1
    ; before the full low-RAM wipe completes past frame 1.
    stz DONE
    ; Clear low RAM below the stack.
    ldx #$1efe
@clear:
    stz a:$0000,x
    dex
    dex
    bpl @clear
    ; A button held through power-on is not a press until it is released.
    lda #$ffff
    sta LAST_PAD
    jsr init_ppu
    jmp menu
.endproc

; Forced blank PPU setup shared by the menu and the composer. DB is zero.
.proc init_ppu
    .a16
    .i16
    sep #$20
    .a8
    lda #$80
    sta INIDISP
    stz NMITIMEN
    stz HDMAEN
    stz a:NMI_ON
    stz a:TIMER_RUN
    stz a:PAINTER_ON
    ppu_quiet
    lda #$09                   ; mode 1, BG3 tiles with priority in front
    sta BGMODE
    lda #$50
    sta BG1SC
    lda #$54
    sta BG2SC
    lda #$58
    sta BG3SC
    stz BG12NBA
    lda #$04
    sta BG34NBA
    lda #$63
    sta OBJSEL
    ldx #0
@scroll:
    stz BG1HOFS,x
    stz BG1HOFS,x
    lda #$ff
    sta BG1VOFS,x
    stz BG1VOFS,x
    inx
    inx
    cpx #6
    bne @scroll
    stz TS
    lda #$04
    sta TM                     ; menu shows BG3 only
    ; Clear all VRAM, all CGRAM and hide every sprite.
    lda #$80
    sta VMAIN
    ldx #0
    stx VMADD
    lda #$09                   ; fixed source, two registers
    sta a:$4300
    lda #$18
    sta a:$4301
    ldx #zero_word
    stx a:$4302
    stz a:$4304
    stz a:$4305
    stz a:$4306                ; 65536 bytes
    lda #1
    sta a:$420b
    stz CGADD
    lda #$08
    sta a:$4300
    lda #$22
    sta a:$4301
    ldx #zero_word
    stx a:$4302
    ldx #512
    stx a:$4305
    lda #1
    sta a:$420b
    ; Font to BG3 CHR.
    ldx #$4000
    stx VMADD
    lda #$01
    sta a:$4300
    lda #$18
    sta a:$4301
    ldx #font_chr
    stx a:$4302
    ldx #FONT_BYTES
    stx a:$4305
    lda #1
    sta a:$420b
    ; Text colours, blockout colours and the painter palette.
    stz CGADD
    ldx #0
@ink:
    lda f:fixed_colors,x
    sta CGDATA
    inx
    cpx #8
    bne @ink
    lda #64
    sta CGADD
@block:
    lda f:fixed_colors,x
    sta CGDATA
    inx
    cpx #40
    bne @block
    lda #240
    sta CGADD
@painter:
    lda f:fixed_colors,x
    sta CGDATA
    inx
    cpx #72
    bne @painter
    lda #5                     ; pencil for the plan notes, skipping colour 4
    sta CGADD
    ldx #74
@pencil:
    lda f:fixed_colors,x
    sta CGDATA
    inx
    cpx #80
    bne @pencil
    rep #$20
    .a16
    ; Empty shadows: text, OAM and both scene maps.
    ldx #0
@shadow:
    stz a:TEXT,x
    inx
    inx
    cpx #$1500                 ; up to $1d00, below the stack
    bne @shadow
    ldx #0
    lda #$f000                 ; y 240 hides a sprite
@hide:
    sta a:OAMSH,x
    inx
    inx
    inx
    inx
    cpx #512
    bne @hide
    ldx #0
@high:
    stz a:OAMSH+512,x
    inx
    inx
    cpx #32
    bne @high
    rts
.endproc

zero_word: .word 0

; ---------------------------------------------------------------- frames
; Wait for the next NMI, then for the joypad auto-read, and return edges.
.proc next_frame
    .a16
    .i16
    lda a:NMI_COUNT
@wait:
    cmp a:NMI_COUNT
    beq @wait
    sep #$20
    .a8
@read:
    lda f:$004212
    and #1
    bne @read
    rep #$20
    .a16
    lda f:$004218
    tax
    eor LAST_PAD
    and f:$004218
    stx LAST_PAD
    sta PADE
    rts
.endproc

; ---------------------------------------------------------------- menu
.proc menu
    .a16
    .i16
    phk
    plb
    ; Menu map into BG3.
    sep #$20
    .a8
    lda #$80
    sta INIDISP
    sta VMAIN
    ldx #$5800
    stx VMADD
    lda #$01
    sta a:$4300
    lda #$18
    sta a:$4301
    ldx #menu_map
    stx a:$4302
    stz a:$4304
    ldx #2048
    stx a:$4305
    lda #1
    sta a:$420b
    ; Colour 0 is the panel during the menu.
    stz CGADD
    lda f:fixed_colors
    sta CGDATA
    lda f:fixed_colors+1
    sta CGDATA
    lda #$04
    sta TM
    lda #$0f
    sta INIDISP
    lda #$81
    sta NMITIMEN
    rep #$20
    .a16
    lda #$7e7e
    pha
    plb
    plb
    stz MENU_SEL
    jsr draw_cursor
@loop:
    jsr next_frame
    lda PADE
    bit #$0400                 ; down
    beq @up
    lda MENU_SEL
    cmp #7
    bcs @loop
    inc MENU_SEL
    jsr draw_cursor
    bra @loop
@up:
    bit #$0800
    beq @go
    lda MENU_SEL
    beq @loop
    dec MENU_SEL
    jsr draw_cursor
    bra @loop
@go:
    bit #$0080                 ; A
    bne @start
    bit #$1000                 ; START
    beq @loop
@start:
    lda MENU_SEL
    jmp compose
.endproc

; The cursor sits in column 2 of the chosen caption's first row. The menu
; is outside the text shadow, so this writes VRAM in the next vblank.
.proc draw_cursor
    .a16
    .i16
    lda a:NMI_COUNT
@wait:
    cmp a:NMI_COUNT
    beq @wait
    ldx #0
@rows:
    phx
    lda f:menu_rows,x
    and #$00ff
    asl a
    asl a
    asl a
    asl a
    asl a
    clc
    adc #$5802
    sta f:VMADD
    plx
    txa
    cmp MENU_SEL
    bne @blank
    lda #39
    bra @put
@blank:
    lda #0
@put:
    sta f:$002118
    inx
    cpx #8
    bne @rows
    rts
.endproc

; ---------------------------------------------------------------- NMI
.proc nmi
    rep #$30
    .a16
    .i16
    pha
    phx
    phy
    phb
    phk
    plb
    sep #$20
    .a8
    lda a:$4210
    lda a:NMI_ON
    beq @counters
    lda #$80
    sta a:$2115
    rep #$20
    .a16
    stz a:$2102
    lda a:SKY_PTR              ; the sky table for the next frame
    sta a:$4372
    ldx #0
    lda a:NMI_COUNT            ; even fields send BG1, odd fields BG2 and labels
    lsr a
    bcc @dma
    ldx #32
@dma:
    lda f:nmi_dma+4,x
    beq @sent
    sta a:$4305
    lda f:nmi_dma,x
    sta a:$2116
    lda f:nmi_dma+2,x
    sta a:$4302
    lda f:nmi_dma+6,x
    sta a:$4300
    sep #$20
    .a8
    lda #$7e
    sta a:$4304
    lda #1
    sta a:$420b
    rep #$21
    .a16
    txa
    adc #8
    tax
    bra @dma
@sent:
    sep #$20
    .a8
@counters:
    lda a:PAINTER_ON
    beq @count
    lda a:PAINT_X
    sta a:OAMSH
    lda a:PAINT_Y
    sta a:OAMSH+1
    lda a:NMI_COUNT            ; two frames: brush or step
    and a:PAINT_M
    beq :+
    lda #2
:   ora a:PAINT_T
    sta a:OAMSH+2
    lda a:PAINT_A
    sta a:OAMSH+3
@count:
    rep #$20
    .a16
    inc a:NMI_COUNT
    sep #$20
    .a8
    lda a:TIMER_RUN
    beq @out
    rep #$21
    .a16
    inc a:FRAMES
    lda a:ACC
    adc #10905
    sta a:ACC
    sep #$20
    .a8
    bcc @digits
    ldx #3
@carry:
    lda a:T_H,x
    inc a
    cmp #37
    bne @store
    lda #27
    sta a:T_H,x
    dex
    bpl @carry
    bra @digits
@store:
    sta a:T_H,x
@digits:
    lda a:T_T
    sta a:ROW25+18
    lda a:T_H
    cmp #27
    bne @hundreds
    stz a:ROW25+16
    lda a:T_T
    cmp #27
    bne @units
    stz a:ROW25+18
    bra @units
@hundreds:
    sta a:ROW25+16
@units:
    lda a:T_U
    sta a:ROW25+20
    lda a:T_F
    sta a:ROW25+24
@out:
    rep #$30
    .a16
    .i16
    plb
    ply
    plx
    pla
    rti
.endproc

; VRAM word address, WRAM source, byte count and DMA control for each
; NMI upload. Even fields: text rows, BG1 rows 0 to 19 and OAM. Odd
; fields: text rows, BG2 rows 0 to 19, the BG3 plan labels and OAM. A
; zero count ends a list. Either list fits in one vertical blank.
nmi_dma:
    .word $5a80, TEXT, 512, $1801
    .word $5000, BG1SH, 1280, $1801
    .word $5400, OAMSH, 544, $0400
    .word 0, 0, 0, 0
    .word $5a80, TEXT, 512, $1801
    .word $5400, BG2SH, 1280, $1801
    .word $5800, LABELS, 1280, $1801
    .word $5400, OAMSH, 544, $0400
    .word 0, 0, 0, 0

.proc rti_stub
    rti
.endproc

.include "composer_data.inc"
.include "compose_util.inc"
.include "compose_plan.inc"
.include "compose_fill.inc"
.include "compose_place.inc"
.include "compose_critic.inc"
.include "compose_show.inc"
.include "compose_paint.inc"
.ifdef COLOR_MATH_STUDY
.include "compose_finishes.inc"
.endif

.segment "HEADER"
.byte "SCENE COMPOSER       "
.byte $20,0,8,0,1,0,0             ; 256 KiB, checked by the CLI
.word 0,0
.segment "VECTORS"
.word 0,0,rti_stub,rti_stub,rti_stub,nmi,0,rti_stub
.word 0,0,rti_stub,0,rti_stub,rti_stub,reset,rti_stub
