; The live build: step driver, step log, screen text, shadows and the
; final readback. DB is $7e here unless a routine sets it to zero.
LG_KIND = $07a0
LG_ISSUE = $07a2
LG_OBJ = $07a4
LG_KEPT = $07a6
LG_BEFORE = $07a8
LG_AFTER = $07aa
RS_I = $07ac
RS_IDX = $07ae
RS_X = $07b0
RS_Y = $07b2
RS_PAL = $07b4
RS_N = $07b6
RS_AT = $07b8
RS_T = $07ba
BGCHR_LEN = $07bc
CL_ITER = $07be
CL_BEST = $07c0
CL_SCORE = $07c2
CL_S2 = $07c4

; ---------------------------------------------------------------- driver
.proc compose
    .a16
    .i16
    pha
    ; Fresh composer memory: globals, log, locals and the state block.
    ldx #0
@wipe:
    stz a:$0200,x
    inx
    inx
    cpx #$0600
    bne @wipe
    pla
    sta CAPTION
    ldx #0
@state:
    stz a:STATE,x
    inx
    inx
    cpx #STATE_LEN
    bne @state
    lda #NONE
    ldx #0
@grid:
    sta a:G0,x
    inx
    inx
    cpx #640
    bne @grid
    ldx #0
    lda #$ffff
@surf:
    sta a:SURF,x
    inx
    inx
    cpx #192
    bne @surf
    stz DONE
    ; Timer from the press of A.
    sep #$20
    .a8
    lda #27
    sta a:T_H
    sta a:T_T
    sta a:T_U
    sta a:T_F
    rep #$20
    .a16
    stz a:ACC
    stz a:FRAMES
    sep #$20
    .a8
    lda #1
    sta a:TIMER_RUN
    rep #$20
    .a16
    lda CAPTION
    ldx #101
    jsr mul16
    clc
    adc #$5a22
    sta SEED
    lda CAPTION
    jsr tokenize
    jsr parse
    jsr load_kit
    lda T0
    sta BGCHR_LEN
    jsr build_objects
    jsr dress
    jsr upload_scene
    jsr panel_start
    jsr p_start                ; the show runs beside the solver from here
    ; PLAN
    lda #S_PLAN
    jsr plain_step
    ; BLOCK OUT
    lda KIT
    cmp #KIT_COAST
    bne :+
    lda LAND
    bra @block
:   cmp #KIT_POND
    bne :+
    lda #0
    bra @block
:   lda GALLERY
@block:
    sep #$20
    .a8
    sta BLOCKOUT
    rep #$20
    .a16
    lda #S_BLOCK
    jsr plain_step
    lda #EV_PLAN
    jsr snap
    ; FAR and NEAR layers
    stz FILL_PLACED
    stz FILL_BT
    lda #0
    jsr fill
    lda #S_FAR
    jsr plain_step
    stz FILL_PLACED
    stz FILL_BT
    lda #1
    jsr fill
    lda #S_NEAR
    jsr plain_step
    lda #EV_NEAR
    jsr snap
    ; PLACE
    jsr place_all
    jsr s_yield
    jsr critic
    sta SCORE
    sta LG_BEFORE
    sta LG_AFTER
    lda #S_PLACE
    jsr step_full
    lda #EV_PLACE
    jsr snap
    ; SCATTER
    lda #0
    ldx #0
    jsr scatter
    sta ADDED
    jsr s_yield
    jsr critic
    sta SCORE
    sta LG_BEFORE
    sta LG_AFTER
    lda ADDED
    sta LG_OBJ
    lda #S_SCATTER
    jsr step_full
    lda #EV_SCATTER
    jsr snap
    jsr critic_loop
    lda SCORE
    sta LG_BEFORE
    sta LG_AFTER
    stz LG_OBJ
    lda #S_FINAL
    jsr step_full
    lda #EV_FINAL
    jsr snap
@show:
    jsr s_yield                ; the show catches up and signs
    lda a:P_DONE
    beq @show
    jmp finish
.endproc

; Log a step with no issue and zero scores.
.proc plain_step
    .a16
    .i16
    stz LG_OBJ
    stz LG_BEFORE
    stz LG_AFTER
    jmp step_full
.endproc

; Log step A with LG_ISSUE, LG_OBJ, LG_KEPT, LG_BEFORE and LG_AFTER.
.proc step_full
    .a16
    .i16
    sta LG_KIND
    jsr hash_state
    pha
    lda NSTEP
    asl a
    asl a
    asl a
    asl a
    tax
    pla
    sta a:STEPLOG+6,x
    lda a:FRAMES
    sta a:STEPLOG+8,x
    lda PLACEMENTS
    sta a:STEPLOG+10,x
    lda BACKTRACKS
    sta a:STEPLOG+12,x
    lda EVALS
    sta a:STEPLOG+14,x
    sep #$20
    .a8
    lda LG_KIND
    sta a:STEPLOG,x
    lda LG_ISSUE
    sta a:STEPLOG+1,x
    lda LG_OBJ
    sta a:STEPLOG+2,x
    lda LG_KEPT
    sta a:STEPLOG+3,x
    lda LG_BEFORE
    sta a:STEPLOG+4,x
    lda LG_AFTER
    sta a:STEPLOG+5,x
    rep #$20
    .a16
    stz LG_ISSUE
    stz LG_KEPT
    inc NSTEP
    rts
.endproc

; Up to ten critic passes. Each picks the worst untried issue, saves,
; revises and keeps the result only when the score improves.
.proc critic_loop
    .a16
    .i16
    stz NTRIED
    stz CL_ITER
@pass:
    jsr s_yield
    lda CL_ITER
    cmp #10
    bcc :+
    rts
:   jsr critic
    sta CL_SCORE
    lda #$ffff
    sta CL_BEST
    ldx #0
    ldy #0
@scan:
    cpy ISSUE_N
    bcs @chosen
    lda a:ISSUES+4,x
    and #$00ff
    cmp #5
    bcc @nexti
    jsr untried
    bcs @nexti
    lda CL_BEST
    cmp #$ffff
    beq @take
    phy
    tay
    lda a:ISSUES+4,y
    ply
    and #$00ff
    sta MT
    lda a:ISSUES+4,x
    and #$00ff
    cmp MT
    beq @nexti
    bcc @nexti
@take:
    stx CL_BEST
@nexti:
    txa
    clc
    adc #8
    tax
    iny
    bra @scan
@chosen:
    lda CL_BEST
    cmp #$ffff
    bne :+
    rts
:   inc TRIED_TOTAL
    ldx CL_BEST
    lda a:ISSUES,x
    and #$00ff
    sta a:SN_ISSUE
    lda #EV_FIND
    jsr snap
    jsr save_a
    ldx CL_BEST
    jsr revise
    jsr critic
    sta CL_S2
    lda CL_S2
    cmp CL_SCORE
    beq @undo
    bcc @undo
    inc KEPT
    stz NTRIED
    lda CL_S2
    sta SCORE
    lda #1
    sta LG_KEPT
    bra @log
@undo:
    jsr restore_a
    lda NTRIED
    asl a
    asl a
    tax
    lda LAST_KIND
    sep #$20
    .a8
    sta a:TRIED,x
    lda LAST_OBJ
    sta a:TRIED+1,x
    rep #$20
    .a16
    lda LAST_CELL
    sta a:TRIED+2,x
    inc NTRIED
    lda CL_SCORE
    sta SCORE
    stz LG_KEPT
@log:
    lda LAST_KIND
    sta LG_ISSUE
    lda LAST_OBJ
    sta LG_OBJ
    lda CL_SCORE
    sta LG_BEFORE
    lda CL_S2
    sta LG_AFTER
    lda LG_KEPT
    pha
    lda #S_CRITIC
    jsr step_full
    inc CRITICS
    pla
    sta a:SN_KEPT
    lda #EV_VERDICT
    jsr snap
    inc CL_ITER
    jmp @pass
.endproc

; Carry set when the issue at ISSUES + X is already in the tried list.
.proc untried
    .a16
    .i16
    phy
    ldy #0
@loop:
    tya
    lsr a
    lsr a
    cmp NTRIED
    bcs @no
    lda a:ISSUES,x
    cmp a:TRIED,y
    bne @next
    lda a:ISSUES+2,x
    cmp a:TRIED+2,y
    bne @next
    ply
    sec
    rts
@next:
    iny
    iny
    iny
    iny
    bra @loop
@no:
    ply
    clc
    rts
.endproc

; ---------------------------------------------------------------- screen
; Forced blank: tiles, palettes, the sky HDMA and empty maps.
.proc upload_scene
    .a16
    .i16
    phb
    phk
    plb
    sep #$20
    .a8
    lda #$80
    sta INIDISP
    stz a:NMI_ON
    stz HDMAEN
    sta VMAIN
    ldx #0
    stx VMADD
    lda #$01
    sta a:$4300
    lda #$18
    sta a:$4301
    ldx P_BGCHR
    stx a:$4302
    lda P_BGCHR+2
    sta a:$4304
    ldx BGCHR_LEN
    stx a:$4305
    lda #1
    sta a:$420b
    ldx #$6000
    stx VMADD
    ldx P_OBJCHR
    stx a:$4302
    lda P_OBJCHR+2
    sta a:$4304
    ldx #$4000
    stx a:$4305
    lda #1
    sta a:$420b
    ldx #$5000
    stx VMADD
    lda #$09
    sta a:$4300
    ldx #zero_word
    stx a:$4302
    stz a:$4304
    ldx #$1800                 ; BG1, BG2 and BG3 maps
    stx a:$4305
    lda #1
    sta a:$420b
    ; Palettes for the time of day.
    rep #$20
    .a16
    lda TIME
    and #$00ff
    asl a
    asl a
    asl a
    asl a
    asl a
    asl a
    sta PX
    asl a
    clc
    adc PX                     ; time * 192
    clc
    adc P_PAL
    sta PX
    lda P_PAL+2
    sta PX+2
    sep #$20
    .a8
    lda #32
    sta CGADD
    ldy #0
@bg:
    lda [PX],y
    sta CGDATA
    iny
    cpy #64
    bne @bg
    lda #128
    sta CGADD
@obj:
    lda [PX],y
    sta CGDATA
    iny
    cpy #128
    bne @obj
    ; HDMA channel 7: count, two CGADD bytes, two colour bytes.
    lda #$03
    sta a:$4370
    lda #$21
    sta a:$4371
    rep #$20
    .a16
    ldy #128                   ; the sky table into WRAM, where the show rebuilds it
@sky:
    lda [PX],y
    tyx
    sta f:$7e0000+SKYBUF-128,x
    iny
    iny
    cpy #128+64
    bcc @sky
    lda #SKYBUF
    sta a:$4372
    sta f:$7e0000+SKY_PTR
    sep #$20
    .a8
    lda #$7e
    sta a:$4374
    ; Enable the channel inside a vertical blank so the first transfer
    ; follows the frame-start table load on every core.
    jsr wait_vblank
    lda #$80
    sta HDMAEN
    lda #$17
    sta TM
    ; Optional colour math experiment (#263). The registers are written
    ; once, inside this vertical blank. Only the banded glow adds an HDMA
    ; channel, and the default build assembles none of this.
.ifdef COLOR_MATH_GLOW
    ; Glow: add a fixed warm colour to the far layer and the backdrop.
    ; The near layer, sprites and text stay out of the blend.
  .ifdef COLOR_MATH_BAND
    ; Banded glow: the colour window switches the math off inside it.
    ; HDMA channel 6 moves window 1 by scanline: empty over the scene,
    ; the signature box for nine lines, then the full width of the panel.
    lda #$20                   ; no colour math inside the colour window
    sta CGWSEL
    sta WOBJSEL                ; window 1 feeds the colour window
    lda #$01                   ; two registers, one byte each
    sta a:$4360
    lda #<WH0
    sta a:$4361
    rep #$20
    .a16
    lda #cm_band
    sta a:$4362
    sep #$20
    .a8
    lda #^cm_band
    sta a:$4364
    lda #$c0
    sta HDMAEN
  .else
    stz CGWSEL
  .endif
  .ifdef COLOR_MATH_FAR_ONLY
    lda #$02                   ; add, BG2 only
  .else
    lda #$22                   ; add, BG2 and backdrop
  .endif
    sta CGADSUB
    lda #$20 | CM_GLOW_R
    sta COLDATA
    lda #$40 | CM_GLOW_G
    sta COLDATA
    lda #$80 | CM_GLOW_B
    sta COLDATA
.endif
.ifdef COLOR_MATH_MIST
    ; Mist: average the near layer with the far layer on the subscreen.
    ; Where the far layer is empty the fixed colour is added unhalved.
    lda #$02
    sta TS                     ; BG2 on the subscreen
    sta CGWSEL                 ; second input is the subscreen
    lda #$41                   ; add, half, BG1
    sta CGADSUB
    lda #$20 | CM_MIST_R
    sta COLDATA
    lda #$40 | CM_MIST_G
    sta COLDATA
    lda #$80 | CM_MIST_B
    sta COLDATA
.endif
    rep #$20
    .a16
    plb
    ; Empty shadows.
    ldx #BG1SH
    jsr clear_map
    ldx #BG2SH
    jsr clear_map
    ldx #TEXT
@text:
    stz a:0,x
    inx
    inx
    cpx #TEXT+512
    bne @text
    jsr render_oam
    rts
.endproc

; Clear rows 0 to 19 of the map shadow at X.
.proc clear_map
    .a16
    .i16
    ldy #640
@loop:
    stz a:0,x
    inx
    inx
    dey
    bne @loop
    rts
.endproc

; Caption, timer frame and the painter; then the display comes on.
.if .defined(COLOR_MATH_BAND) .or .defined(COLOR_MATH_STUDY)
; Window 1 by scanline for the banded glow: count, left, right. A left edge
; past the right edge is an empty window. The first two counts are
; CM_BAND_TOP split at the 127-line limit of one entry.
cm_band:
    .byte 127, 1, 0
    .byte 16, 1, 0
    .byte CM_BAND_ROWS, CM_BAND_LEFT, CM_BAND_RIGHT
    .byte 1, 0, 255
    .byte 0
.endif

.proc panel_start
    .a16
    .i16
    lda CAPTION
    asl a
    ldy #cap_line
    ldx #ROW20+4
    jsr put_table
    lda CAPTION
    asl a
    inc a
    ldy #cap_line
    ldx #ROW21+4
    jsr put_table
    ldx #ROW25+4
    lda #msg_time
    jsr put_rom
    lda #37
    sta a:ROW25+22             ; the point
    lda #27
    sta a:ROW25+20
    sta a:ROW25+24
    lda #19                    ; S
    sta a:ROW25+28
    sep #$20
    .a8
    lda #1
    sta a:PAINTER_ON
    sta a:NMI_ON
    lda #$0f
    sta f:INIDISP
    rep #$20
    .a16
    rts
.endproc




; Blockout tiles: each 8 by 8 quarter shows its target material.
.proc show_blockout
    .a16
    .i16
    lda #0
    jsr p_set_layer
    jsr blockout_layer
    lda #1
    jsr p_set_layer
    jmp blockout_layer
.endproc

.proc blockout_layer
    .a16
    .i16
    stz RS_I
@cell:
    lda RS_I
    and #$00f0
    asl a
    asl a
    asl a
    sta RS_T
    lda RS_I
    and #15
    asl a
    asl a
    clc
    adc RS_T
    adc SHBASE
    sta RS_AT
    stz RS_N                   ; quarter
@quarter:
    ; sample byte (q / 2) * 4 + (q & 1), low nibble
    lda RS_N
    lsr a
    asl a
    asl a
    sta RS_T
    lda RS_N
    and #1
    clc
    adc RS_T
    sta RS_T
    lda RS_I
    asl a
    asl a
    asl a
    clc
    adc #160
    adc RS_T
    tay
    lda [PT],y
    and #15
    beq @put
    dec a
    asl a
    asl a
    clc
    adc RS_N
    inc a
    ora #$1000
@put:
    pha
    lda RS_N
    lsr a
    beq :+
    lda #64
:   sta RS_T
    lda RS_N
    and #1
    asl a
    clc
    adc RS_T
    adc RS_AT
    tax
    pla
    sta a:0,x
    inc RS_N
    lda RS_N
    cmp #4
    bne @quarter
    inc RS_I
    lda RS_I
    cmp #160
    beq *+5
    jmp @cell
    rts
.endproc



.proc show_score
    .a16
    .i16
    ldx #ROW25+34
    ldy #15
@clear:
    stz a:0,x
    inx
    inx
    dey
    bne @clear
    ldx #ROW25+34
    lda #msg_score
    jsr put_rom
    lda SCORE
    jmp put_num
.endproc




; ---------------------------------------------------------------- shadows
; Both map shadows, the BG props and the sprite table from the show's
; copy of the state.
.proc render_scene
    .a16
    .i16
    lda #0
    jsr p_set_layer
    jsr render_layer
    lda #1
    jsr p_set_layer
    jsr render_layer
    ; BG props are BG1 tilemap entries.
    stz RS_I
@prop:
    lda VNOBJ
    and #$00ff
    cmp RS_I
    bne *+5
    jmp @oam
    lda RS_I
    cmp SHOW_OBJ
    bcc *+5
    jmp @nextp                 ; not set down yet
    OBJOFF
    lda a:VOBJS+O_FLAGS,x
    and #F_TILES
    bne *+5
    jmp @nextp
    lda a:VOBJS+O_X,x
    cmp #$8000
    ror a
    cmp #$8000
    ror a
    cmp #$8000
    ror a
    sta RS_X
    lda a:VOBJS+O_Y,x
    cmp #$8000
    ror a
    cmp #$8000
    ror a
    cmp #$8000
    ror a
    sta RS_Y
    lda a:VOBJS+O_VOFF,x
    sta RS_AT
    clc
    adc #4
    tay
    lda [P_SUBJ],y
    and #$00ff
    sta RS_N
    lda RS_AT
    clc
    adc #8
    sta RS_AT
@part:
    lda RS_N
    beq @nextp
    ldy RS_AT
    lda [P_SUBJ],y
    and #$00ff
    clc
    adc RS_X
    cmp #32
    bcs @skip
    sta RS_T
    iny
    lda [P_SUBJ],y
    and #$00ff
    clc
    adc RS_Y
    cmp #20
    bcs @skip
    asl a
    asl a
    asl a
    asl a
    asl a
    clc
    adc RS_T
    asl a
    tax
    iny
    lda [P_SUBJ],y
    sta a:BG1SH,x
@skip:
    lda RS_AT
    clc
    adc #4
    sta RS_AT
    dec RS_N
    bra @part
@nextp:
    inc RS_I
    jmp @prop
@oam:
    jmp render_oam
.endproc

; Write every cell of the current layer into its shadow.
.proc render_layer
    .a16
    .i16
    stz RS_I
@loop:
    lda RS_I
    jsr pgrid_at
    ldx RS_I
    jsr put_cell
    inc RS_I
    lda RS_I
    cmp #160
    bne @loop
    rts
.endproc

; Sprites: objects from last to first, then details. Slot 0 is the painter.
.proc render_oam
    .a16
    .i16
    ldx #4
@hide:
    lda #$f000
    sta a:OAMSH,x
    stz a:OAMSH+2,x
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
    lda #1
    sta RS_IDX
    lda VNOBJ
    and #$00ff
    cmp SHOW_OBJ
    bcc @count
    lda SHOW_OBJ               ; subjects appear as they are set down
@count:
    sta RS_I
@obj:
    lda RS_I
    beq @dets
    dec RS_I
    lda RS_I
    OBJOFF
    lda a:VOBJS+O_FLAGS,x
    and #F_TILES
    bne @obj
    lda a:VOBJS+O_X,x
    sta RS_X
    lda a:VOBJS+O_Y,x
    sta RS_Y
    lda RS_I
    cmp CARRY_I
    bne @placed
    lda RS_X                   ; travelling with the painter
    clc
    adc CARRY_DX
    sta RS_X
    lda RS_Y
    clc
    adc CARRY_DY
    sta RS_Y
@placed:
    lda a:VOBJS+O_PAL,x
    and #$00ff
    sta RS_PAL
    lda a:VOBJS+O_VOFF,x
    jsr sprite_parts
    bra @obj
@dets:
    stz RS_I
@det:
    lda VNDET
    and #$00ff
    cmp RS_I
    beq @done
    lda RS_I
    asl a
    asl a
    asl a
    tax
    lda a:VDETS+D_X,x
    sta RS_X
    sec
    sbc DET_LIM
    BGES @skip                 ; details left to right, as the brush passes
    lda a:VDETS+D_Y,x
    sta RS_Y
    lda a:VDETS+D_PAL,x
    and #$00ff
    sta RS_PAL
    lda a:VDETS+D_VOFF,x
    jsr sprite_parts
@skip:
    inc RS_I
    bra @det
@done:
    rts
.endproc

; Sprites for the variant at SUBJ offset A at (RS_X, RS_Y), palette RS_PAL.
.proc sprite_parts
    .a16
    .i16
    sta RS_AT
    clc
    adc #4
    tay
    lda [P_SUBJ],y
    and #$00ff
    sta RS_N
    lda RS_AT
    clc
    adc #8
    sta RS_AT
@part:
    lda RS_N
    bne :+
    rts
:   lda RS_IDX
    cmp #128
    bcc :+
    rts
:   ldy RS_AT
    lda [P_SUBJ],y
    and #$00ff
    clc
    adc RS_X
    sta T0                     ; x
    iny
    lda [P_SUBJ],y
    and #$00ff
    clc
    adc RS_Y
    sta T1                     ; y
    iny
    lda [P_SUBJ],y
    sta T2                     ; tile
    ; x in -15..255 and y in -15..159
    lda T0
    sec
    sbc #$fff1
    BLTS @next
    lda T0
    sec
    sbc #256
    BGES @next
    lda T1
    sec
    sbc #$fff1
    BLTS @next
    lda T1
    sec
    sbc #160
    BGES @next
    lda RS_IDX
    asl a
    asl a
    tax
    sep #$20
    .a8
    lda T0
    sta a:OAMSH,x
    lda T1
    sta a:OAMSH+1,x
    lda T2
    sta a:OAMSH+2,x
    lda RS_PAL
    asl a
    ora #$20
    sta MT
    lda T2+1
    and #1
    ora MT
    sta a:OAMSH+3,x
    rep #$20
    .a16
    lda T0
    bpl @count
    ; Ninth x bit for a sprite hanging off the left edge.
    lda RS_IDX
    and #3
    asl a
    tax
    lda f:x9_bits,x
    pha
    lda RS_IDX
    lsr a
    lsr a
    tax
    pla
    sep #$20
    .a8
    ora a:OAMSH+512,x
    sta a:OAMSH+512,x
    rep #$20
    .a16
@count:
    inc RS_IDX
@next:
    lda RS_AT
    clc
    adc #4
    sta RS_AT
    dec RS_N
    jmp @part
.endproc

x9_bits: .word 1, 4, 16, 64

; Meta A of cell X into the layer's shadow, painter unchanged.
.proc put_cell
    .a16
    .i16
    sta T0
    txa
    and #$00f0
    asl a
    asl a
    asl a
    sta T1
    txa
    and #15
    asl a
    asl a
    clc
    adc T1
    adc SHBASE
    tax
    lda T0
    cmp #NONE
    bne @meta
    stz a:0,x
    stz a:2,x
    stz a:64,x
    stz a:66,x
    rts
@meta:
    asl a
    asl a
    asl a
    asl a
    asl a
    tay
    lda [PM],y
    sta a:0,x
    iny
    iny
    lda [PM],y
    sta a:2,x
    iny
    iny
    lda [PM],y
    sta a:64,x
    iny
    iny
    lda [PM],y
    sta a:66,x
    rts
.endproc

; ---------------------------------------------------------------- finish
.proc finish
    .a16
    .i16
    sep #$20
    .a8
    stz a:TIMER_RUN
    stz a:PAINTER_ON
    rep #$20
    .a16
    lda #$f000
    sta a:OAMSH
    stz a:OAMSH+2
    ; Final text, matching the reference panel.
    ldx #ROW22
    jsr clear_row
    ldx #ROW23
    jsr clear_row
    ldx #ROW24
    jsr clear_row
    ldx #ROW22+4
    lda #msg_done_in
    jsr put_rom
    lda NSTEP
    dec a
    jsr put_num
    lda #msg_steps
    jsr put_rom
    ldx #ROW23+4
    lda #msg_kept_word
    jsr put_rom
    lda KEPT
    jsr put_num
    lda #msg_of
    jsr put_rom
    lda CRITICS
    jsr put_num
    lda #msg_fixes
    jsr put_rom
    ldx #ROW25+4
    lda #msg_total
    jsr put_rom
    jsr show_score
    ; Let the NMI upload everything, then stop it and read the PPU back.
    jsr next_frame
    jsr next_frame
    sep #$20
    .a8
    stz a:NMI_ON
    rep #$20
    .a16
    jsr next_frame
    jsr readback
    ; Buttons held during painting or readback must be released before leaving.
    lda #$ffff
    sta LAST_PAD
    lda #1
    sta DONE
.ifdef COLOR_MATH_STUDY
    stz a:FINISH_INDEX
.endif
@wait:
.ifdef COLOR_MATH_STUDY
    jsr compare_frame
.else
    jsr next_frame
.endif
    lda PADE
    and #$9000                 ; B or START
    beq @wait
    phk
    plb
    jsr init_ppu
    jmp menu
.endproc

; Copy the three maps, CGRAM and OAM into WRAM at READBACK, one block per
; vertical blank, with the NMI off.
.proc readback
    .a16
    .i16
    phb
    phk
    plb
    sep #$20
    .a8
    lda #$01
    sta NMITIMEN
    ldx #0
@map:
    phx
    jsr wait_vblank
    plx
    lda #$80
    sta VMAIN
    rep #$20
    .a16
    txa
    xba
    asl a
    asl a
    clc
    adc #$5000
    sta VMADD
    lda a:$2139                ; the first read after VMADD repeats the prefetch
    txa
    xba
    asl a
    asl a
    asl a
    clc
    adc #READBACK
    sta a:$4302
    lda #2048
    sta a:$4305
    lda #$3981
    sta a:$4300
    sep #$20
    .a8
    lda #$7e
    sta a:$4304
    lda #1
    sta a:$420b
    inx
    cpx #3
    bne @map
    jsr wait_vblank
    stz CGADD
    rep #$20
    .a16
    lda #$3b80
    sta a:$4300
    lda #READBACK+$1800
    sta a:$4302
    lda #512
    sta a:$4305
    sep #$20
    .a8
    lda #1
    sta a:$420b
    jsr wait_vblank
    stz OAMADDL
    stz OAMADDH
    rep #$20
    .a16
    lda #$3880
    sta a:$4300
    lda #READBACK+$1a00
    sta a:$4302
    lda #544
    sta a:$4305
    sep #$20
    .a8
    lda #1
    sta a:$420b
    lda #$81
    sta NMITIMEN
    rep #$20
    .a16
    plb
    rts
.endproc

; Wait for the start of the next vertical blank. DB is zero.
.proc wait_vblank
    .a8
@out:
    lda a:$4212
    bmi @out
@in:
    lda a:$4212
    bpl @in
    rts
.endproc

; ---------------------------------------------------------------- text
msg_time: .byte "TIME", 0
msg_total: .byte "TOTAL", 0
msg_score: .byte "SCORE ", 0
msg_done_in: .byte "DONE IN ", 0
msg_steps: .byte " STEPS", 0
msg_kept_word: .byte "KEPT ", 0
msg_of: .byte " OF ", 0
msg_fixes: .byte " FIXES", 0
