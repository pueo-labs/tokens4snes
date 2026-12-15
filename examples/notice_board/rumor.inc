; X asks about Mira and the selected posting. The two source checks happen
; before the model starts. Only reading a real notice can set a story bit.
OWNER_READ = $58
LIVE_FINISHED = $7e3520
LIVE_PAIR = $7e3522
LIVE_END = $7e3524
LIVE_STACK = $7e3528
LIVE_IDS = $7e352a
LIVE_PROMPT = $7e3540
LIVE_GAME = $7e3580

.proc rumor_clear
    .a16
    lda #0
    sta f:LIVE_FINISHED
    sta f:LIVE_IDS
    sta f:LIVE_IDS+2
    rts
.endproc

.proc rumor_request
    .a16
    .i16
    jsr rumor_clear
    stz z:CHOICE
    ; A rumor is about the kettle or the lamp. On Mira's posting, say so.
    ldx z:BOARD
    cpx #2
    bcs @pick
    lda z:OWNER_READ
    beq @need
    lda bits,x
    and #255
    and z:SEEN
    beq @need
    txa
    sta f:LIVE_PAIR
    beq :+
    ldx #34
:
    lda prompts,x
    sta z:RT_PROMPT_LEN
    txa
    clc
    adc #prompts+2
    sta z:RT_PROMPT_ADDR
    lda #$8f
    sta z:RT_PROMPT_BANK
    lda #1
    sta z:RT_OUTPUT_LIMIT
    jsr rt_begin_job
    bcs @need
    lda #1
    sta f:LIVE_FINISHED
    jsr paint
    rep #$20
    .a16
    jsr rt_step
    lda z:RT_EPOCH
    jsr rt_get_fragment
    cmp #4
    beq @done
    jsr rumor_clear
    lda #3
    bra @set
@pick:
    lda #5
    bra @set
@need:
    lda #4
    bra @set
@done:
    lda #2
@set:
    sta f:LIVE_FINISHED
    rts
.endproc

.proc rumor_forward
    .a16
    .i16
    lda z:RT_ACTIVE_LEN
    sta a:$1f4e
    inc a
    sta f:LIVE_END
    lda z:RT_ACTIVE_LEN
    asl
    tax
    ldy #0
@copy:
    lda [RT_ACTIVE_ADDR],y
    phx
    tyx
    sta f:LIVE_PROMPT,x
    plx
    iny
    iny
    dex
    dex
    bne @copy
    ; The kernel borrows low WRAM. Preserve the story ABI and board counters.
    ldx #0
@save:
    lda a:$1200,x
    sta f:LIVE_GAME,x
    inx
    inx
    cpx #OWNER_READ+2
    bne @save
    tsc
    sta f:LIVE_STACK
    stz a:$1f46
    stz a:$1f4a
    stz a:$0004
    lda #1
    sta a:$1f48
    lda #$ffff
    sta a:$1f4c
    lda #$0080
    sta f:$7e3204
    lda #$2100
    tcd
    phk
    plb
    sep #$20
    .a8
    lda #$81
    sta a:NMITIMEN
    jml f:$808000
.endproc

.include "scene_live_choose.inc"

rumor_cancel:
    rep #$30
    .a16
    .i16
    lda #1
    bra rumor_restore
rumor_done:
    rep #$30
    .a16
    .i16
    lda #0
rumor_restore:
    tax
    sep #$20
    .a8
    lda #1
    sta f:$004200
    cpx #0
    bne :+
    lda f:$7e3205
    beq :+
    ldx #1
:
    rep #$30
    .a16
    .i16
    phk
    plb
    lda f:LIVE_STACK
    tcs
    lda #$1200
    tcd
    ldy #0
@restore:
    phx
    tyx
    lda f:LIVE_GAME,x
    sta a:$1200,x
    plx
    iny
    iny
    cpy #OWNER_READ+2
    bne @restore
    stx z:RT_CANCEL_REQ
    lda #$ffff
    sta z:PREVIOUS
    stz z:MAP_READY
    ldx #0
@room:
    lda room_map,x
    sta a:DISPLAY,x
    inx
    inx
    cpx #1024
    bne @room
    lda z:RT_CANCEL_REQ
    beq :+
    lda #0
    sta f:LIVE_IDS
    sta f:LIVE_IDS+2
    stz a:TEXT
    stz a:TEXT+2
    lda #0
    clc
    rts
:
    lda f:LIVE_IDS
    sta a:TEXT
    lda f:LIVE_IDS+2
    sta a:TEXT+2
    lda #4
    sec
    rts

.proc rumor_caption
    .a16
    .i16
    ldx #21*64+4
    ldy #waiting
    cmp #1
    beq @write
    ldy #stopped
    cmp #3
    beq @write
    ldy #need
    cmp #4
    beq @write
    ldy #pick_posting
    cmp #5
    beq @write
    ldy #first
    lda f:LIVE_IDS
    cmp live_vocab
    beq :+
    ldy #second
:
    jsr write_line
    ldy #third
    lda f:LIVE_IDS+2
    cmp live_vocab+4
    beq :+
    ldy #fourth
:
    jsr write_line
    ldy #kettle
    lda f:LIVE_PAIR
    beq @write
    ldy #lamp
@write:
    jmp write_line
.endproc
waiting: .asciiz "LISTENING   B TO FOLD"
stopped: .asciiz "RUMOR FOLDED"
need: .asciiz "READ MIRA AND A CLUE FIRST"
pick_posting: .asciiz "PICK THE KETTLE OR LAMP"
first: .asciiz "I "
second: .asciiz "WE "
third: .asciiz "SAW "
fourth: .asciiz "HAD "
kettle: .asciiz "THE KETTLE BY MIRA"
lamp: .asciiz "THE LAMP BY MIRA"
.byte "NOTICE-LIVE-PROMPTS",0
prompts: .res 68
live_vocab: .res 8
