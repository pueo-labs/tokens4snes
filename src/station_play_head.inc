; Each station board has a sealed inventory. After the bulletin is filed the
; SAY tool is taken off duty. EOS always remains the first closed row.
    rep #$20
    .a16
    ldx #0
    ldy #0
@board_rows:
    cpx #4
    bne @copy_row
    lda f:SHIFT_STAGE
    bne @skip_row
@copy_row:
    lda a:board_ids,x
    phx
    tyx
    sta f:STATION_ROW_IDS,x
    plx
    iny
    iny
@skip_row:
    inx
    inx
    cpx #12
    bne @board_rows
    sty a:SHIFT_ROW_LIMIT
    sep #$20
    .a8
.ifdef STATION_SPARSE
    cpy #12
    bne :+
    jmp board_six
:
    projection_rows EW_ADDR, N_INPUT, 64, CLASS_RAW, EW_BANK, 5, 1
    scale_selected_rows CLASS_RAW, CLASS_LOGITS, ES_ADDR, ES_BANK, N_M, N_E, 9, 5, 1, 1
    jmp board_choose
board_six:
    projection_rows EW_ADDR, N_INPUT, 64, CLASS_RAW, EW_BANK, 6, 1
    scale_selected_rows CLASS_RAW, CLASS_LOGITS, ES_ADDR, ES_BANK, N_M, N_E, 9, 6, 1, 1
.else
    projection EW_ADDR, N_INPUT, 64, CLASS_RAW, EW_BANK, 512
    scale_rows CLASS_RAW, CLASS_LOGITS, ES_ADDR, ES_BANK, N_M, N_E, 9, 512, 1
.endif
board_choose:
    rep #$20
    .a16
    ldx #0
@rank:
.ifdef STATION_SPARSE
    lda a:CLASS_LOGITS,x
.else
    lda f:STATION_ROW_IDS,x
    asl a
    tay
    lda a:CLASS_LOGITS,y
.endif
    sta f:$7e3720,x
    eor #$8000
    cpx #0
    beq @better
    cmp a:$1c12
    bcc @next
    beq @next
@better:
    sta a:$1c12
    lda f:STATION_ROW_IDS,x
    sta a:$1c14
@next:
    inx
    inx
    cpx a:SHIFT_ROW_LIMIT
    bne @rank
    lda a:SHIFT_ROW_LIMIT
    sta f:SHIFT_ROW_BYTES
    ldx #0
@lookup:
    lda a:board_ids,x
    cmp a:$1c14
    beq @found
    inx
    inx
    cpx #12
    bne @lookup
    ldx #0
@found:
    sep #$20
    .a8
    lda #1
    sta f:$004200
    lda f:$7e3205
    beq :+
    jml f:$008003
:
    rep #$20
    .a16
    txa
    lsr a
    sta f:SHIFT_PROPOSAL
    lda f:SHIFT_MODEL_CALLS
    inc a
    sta f:SHIFT_MODEL_CALLS
    jml f:$8e8003
    .byte "STATION-SHIFT-IDS",0
board_ids: .res 12
