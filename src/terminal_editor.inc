; Player-paced editor. Ordinary polling stays enabled between frame updates.
; A types the selected key, B erases one letter, and Start submits the draft.
.proc edit_prompt
    sep #$30
    .a8
    .i8
    stz a:CUR_R
    stz a:CUR_C
.ifndef ACTION_PANEL
    stz a:STARTER_OFFSET
.endif
    lda a:$1f70
    sta a:PLEN
    tax
@draft:
    cpx #0
    beq @restored
    dex
.ifdef CHAT_V1
    lda f:CHAT_DRAFT,x
.else
    lda a:$1f72,x
.endif
.ifdef WIDE_DRAFT
    cmp #32
    bne :+
    lda #64
:
.endif
    sec
    sbc #64
    sta a:PROMPT,x
    bra @draft
@restored:
.ifdef CHAT_CAST
    ; Open on Rune. A completed or canceled free turn returns to that editor.
    stz a:$0610
    stz a:$0616
    stz a:CAST_CHORD
    lda f:$7e33f6
    bne :+
    inc a:$0610
    lda #1
    sta f:$7e33f6
:
.endif
    ; A button held through power-on or generation is not a fresh press.
    rep #$20
    .a16
    lda #$ffff
    sta a:$0540
    sep #$20
    .a8
    lda #1
    sta a:ROW
    sta a:COL
    ldy #0
@label:
    phy
    lda edit_hint,y
    jsr put_tile
    ply
    iny
    cpy #edit_hint_end-edit_hint
    bne @label
.ifdef CHAT_V1
    lda #2
    sta a:ROW
    lda #1
    sta a:COL
    ldy #0
@chat_title:
    phy
    lda chat_title,y
    jsr put_tile
    ply
    iny
    cpy #chat_title_end-chat_title
    bne @chat_title
.endif
    jsr draw_prompt
    jsr draw_keys
    ; The NMI raised the cancel flag when B interrupted the last turn. Reset
    ; clears it, and every submission clears it again before inference.
    lda f:CANCEL_FLAG
    beq :+
    ldy #stopped_note-status_lines
    ldx #stopped_note_end-stopped_note
    jsr draw_status
:
.ifdef STATION_PLAY
    jsr station_editor_hint
.elseif .defined(ACTION_PANEL)
    jsr draw_desk_goal
.endif
.ifndef ACTION_PANEL
    jsr draw_starter_panel
.endif
.ifdef CHAT_QUICK
    jsr quick_reset
.ifdef CHAT_CAST
    jsl f:$0cb006
.endif
.endif
    jsr program_ppu
    lda #1
    sta NMITIMEN
@display:
    lda a:$4212
    bmi @display
@blank:
    lda a:$4212
    bpl @blank
@busy:
    lda a:$4212
    bpl @display
    and #1
    beq @busy
@ready:
    lda a:$4212
    bpl @display
    and #1
    bne @ready
    rep #$20
    .a16
    lda a:$0540
    eor #$ffff
    and a:$4218
    ; Preserve all twelve edge bits across the state update.
    pha
    lda a:$4218
    sta a:$0540
    pla
.ifdef CHAT_CAST
    ; In the free writer (ACTOR == 0), Y+Start triggers the direct tool in
    ; either press order without clobbering the draft or launching AI.
    ldx a:$0610
    bne @cast_actor
    bit #$afff
    beq :+
    sep #$20
    .a8
    stz a:CAST_CHORD
    rep #$20
    .a16
:
    bit #$5000
    beq @cast_check_release
    pha
    lda a:$0540
    and #$5000
    cmp #$5000
    pla
    bcc @cast_arm
    sep #$20
    .a8
    stz a:CAST_CHORD
    jmp @cast_free_tool
@cast_arm:
    .a16
    bit #$1000
    beq @cast_arm_y
    sep #$20
    .a8
    lda #2
    sta a:CAST_CHORD
    jmp @again
@cast_arm_y:
    sep #$20
    .a8
    lda #1
    sta a:CAST_CHORD
    jmp @again
@cast_check_release:
    .a16
    pha
    lda a:CAST_CHORD
    and #255
    beq @cast_no_rel
    cmp #2
    beq @cast_rel_start
    lda a:$0540
    and #$4000
    bne @cast_no_rel
    sep #$20
    .a8
    stz a:CAST_CHORD
    rep #$20
    .a16
    pla
    jmp @use_card
@cast_rel_start:
    lda a:$0540
    and #$1000
    bne @cast_no_rel
    sep #$20
    .a8
    stz a:CAST_CHORD
    rep #$20
    .a16
    pla
    jmp @submit
@cast_no_rel:
    pla
@cast_actor:
.endif
    bit #$1000
    beq @editing
    jmp @submit
@editing:
.ifdef CHAT_QUICK
    bit #$0030
    beq :+
    pha
    lda a:$0540
    and #$0030
    cmp #$0030
    pla
    bcc :+
    sep #$20
    .a8
.ifdef CHAT_CAST
    stz a:CUR_R
    stz a:CUR_C
.endif
    stz a:PLEN
    ldx #DRAFT_CAP-1
@clear_text:
    stz a:PROMPT,x
    dex
    bpl @clear_text
    jmp @paint
:
    .a16
    bit #$0040
    beq :+
    sep #$20
    .a8
.ifdef CHAT_CAST
    ; Only the selected draft is ever visible to the tool or the model.
    jsl f:$0cb000
    jmp @paint
.else
    jsr quick_run
    jmp @upload
.endif
:
    .a16
.endif
.if .defined(WIDE_DRAFT) .and (.not .defined(CHAT_V1))
.if ::TERMINAL_CAPACITY >= 32
    ; Either shoulder edge while both are down changes the opening.
    bit #$0030
    beq :+
    pha
    lda a:$0540
    and #$0030
    cmp #$0030
    pla
    bcc :+
    lda f:OPENING_MODE
    inc a
    cmp #3
    bcc @mode
    lda #0
@mode:
    sta f:OPENING_MODE
    sep #$20
    .a8
    jmp @paint
:
    .a16
.endif
.endif
.ifdef TERMINAL_SETTINGS
    bit #$0040
    beq :+
    sep #$20
    .a8
    lda f:TERMINAL_DECODE_MODE
    inc a
    and #3
    sta f:TERMINAL_DECODE_MODE
    jmp @paint
:
    .a16
.endif
    bit #$8000
.ifdef ACTION_PANEL
    bne @erase
.else
    beq :+
    jmp @erase
:
.endif
    bit #$0080
.ifdef WIDE_DRAFT
    beq :+
    jmp @type
:
.else
    bne @type
.endif
    bit #$0100
    bne @right
    bit #$0200
    bne @left
    bit #$0400
    bne @down
    bit #$0800
    bne @up
.ifndef ACTION_PANEL
    bit #$0020
    bne @previous_card
    bit #$0010
    bne @next_card
    bit #$4000
    bne @use_card
.ifdef WIDE_DRAFT
    bit #$2000
    bne @space
.endif
.endif
    jmp @idle
.ifndef ACTION_PANEL
.ifdef WIDE_DRAFT
@space:
    sep #$20
    .a8
    ldx a:PLEN
    cpx #DRAFT_CAP
    bcs :+
    stz a:PROMPT,x
    inc a:PLEN
:
    jmp @paint
.endif
@previous_card:
    sep #$20
    .a8
    lda a:STARTER_OFFSET
    bne :+
    lda #9
:
    sec
    sbc #3
    bra @select_card
@next_card:
    sep #$20
    .a8
    lda a:STARTER_OFFSET
    clc
    adc #3
    cmp #9
    bne @select_card
    lda #0
@select_card:
    sta a:STARTER_OFFSET
    bra @paint
@use_card:
    sep #$20
    .a8
    ldx a:STARTER_OFFSET
.ifdef CHAT_QUICK
.ifdef CHAT_CAST
    lda a:$0610
    beq :+
    jsl f:$0cb00c
    bra @paint
:
.endif
    jsr quick_pick
.else
    ldy #0
@copy_card:
    lda starter_letters,x
    sta a:PROMPT,y
    inx
    iny
    cpy #3
    bne @copy_card
    sty a:PLEN
.endif
    bra @paint
.endif
@up:
    .a16
    lda #3
    bra @apply
@right:
    lda #0
    bra @apply
@left:
    lda #1
    bra @apply
@down:
    lda #2
    bra @apply
@type:
    lda #4
@apply:
    sep #$20
    .a8
    jsr apply_event
    bra @paint
@erase:
    sep #$20
    .a8
    ldx a:PLEN
.ifdef CHAT_CAST
    bne :+
    jmp @again
:
.else
    beq @again
.endif
    dex
    stx a:PLEN
    stz a:PROMPT,x
@paint:
    rep #$20
    .a16
    ; Any edit retires the status note under the draft.
    ldx #2*29
@clear_status:
    stz a:MAP+STATUS_ROW*64+2,x
    dex
    dex
    bpl @clear_status
.ifdef WIDE_DRAFT
    ldx #2*(DRAFT_CAP-1)
@clear_draft:
    stz a:MAP+194,x
    dex
    dex
    bpl @clear_draft
.else
    stz a:MAP+194
    stz a:MAP+196
    stz a:MAP+198
.endif
    jsr draw_prompt
    jsr draw_keys
.ifndef ACTION_PANEL
    jsr draw_starter_name
.endif
.ifdef CHAT_QUICK
    jsr quick_reset
.ifdef CHAT_CAST
    jsl f:$0cb006
    lda a:$0616
    beq :+
    stz a:$0616
    jsr program_ppu
    .a8
    lda #1
    sta NMITIMEN
    jmp @display
:
.endif
.endif
    ; The composer has finished. Transfer its stable 2 KiB map at VBlank.
@upload:
    sep #$30
    .a8
    .i8
@active:
    lda a:$4212
    bmi @active
@vblank:
    lda a:$4212
    bpl @vblank
    stz VMADD
    stz VMADD+1
    lda #1
    sta a:$4300
    lda #$18
    sta a:$4301
    rep #$20
    .a16
    lda #MAP
    sta a:$4302
    lda #2048
    sta a:$4305
    sep #$20
    .a8
    lda #$7e
    sta a:$4304
    lda #1
    sta a:$420b
.ifdef CHAT_CAST
    lda a:$0610
    beq @again
    rep #$10
    .i16
    ldx #rune_ready
    lda a:$0613
    beq @pose
    ldx #rune_read
    cmp #1
    beq @pose
    ldx #rune_ink
@pose:
    jsr rune_show
    lda #$13
    sta TM
    sep #$10
    .i8
.endif
    bra @again
@idle:
    sep #$20
    .a8
@again:
    jmp @display
@submit:
    sep #$20
    .a8
.ifdef CHAT_V1
    ; Never spend a full inference turn on an empty or all-space request.
    ldx a:PLEN
@chat_validate:
    cpx #0
    beq @chat_empty
    dex
    lda a:PROMPT,x
    beq @chat_validate
    bra @chat_ready
@chat_empty:
    ldy #empty_note-status_lines
    ldx #empty_note_end-empty_note
    jsr draw_status
    jmp @upload
@chat_ready:
.ifdef CHAT_CAST
    lda a:$0610
    beq @free_write
    jsr quick_clear
    jsl f:$0cb00f
    beq @parse
    jsr qm_execute
    sta a:Q_KIND
    bra @reply
@parse:
    jsr quick_run
@reply:
    jsl f:$0cb003
    jmp @upload
@free_write:
    lda a:$0541
    and #$40
    beq :+
@cast_free_tool:
    ldx a:PLEN
@tool_validate:
    cpx #0
    beq @chat_empty
    dex
    lda a:PROMPT,x
    beq @tool_validate
    jsr quick_run
    jsl f:$0cb012
    jmp @upload
:
.endif
.endif
.ifdef ACTION_PANEL
    ; An order has two or three letters. Refuse a shorter draft in place.
    lda a:PLEN
    cmp #2
    bcs @order
    ldy #short_note-status_lines
    ldx #short_note_end-short_note
    jsr draw_status
    jmp @upload
@order:
.endif
    stz NMITIMEN
    ; Auto-read just completed inside VBlank. Replace the editor hint
    ; before starting the tokenizer so the button has visible feedback.
    rep #$20
    .a16
    lda #32
    sta VMADD
    sep #$20
    .a8
    ldx #0
@status:
    lda writing_hint,x
    sta VMDATAL
    stz VMDATAL+1
    inx
    cpx #32
    bne @status
.ifndef ACTION_PANEL
    ; Replace the starter, space and decoding hints with the writing footer.
    ; Those keys do nothing until the turn ends.
    rep #$20
    .a16
.ifdef CHAT_V1
    lda #5*32
    sta VMADD
    ; Blank the inactive keys and footer with a fixed source.
    lda #footer_zero
    sta a:$4302
    lda #21*64
    sta a:$4305
    lda #$1809
    sta a:$4300
    sep #$20
    .a8
    phk
    pla
    sta a:$4304
    lda #1
    sta a:$420b
    rep #$20
    .a16
    lda #15*32
.else
    lda #13*32
.endif
    sta VMADD
    lda #writing_footer
    sta a:$4302
    lda #writing_footer_end-writing_footer
    sta a:$4305
    sep #$20
    .a8
    phk
    pla
    sta a:$4304
    lda #1
    sta a:$4300
    lda #$18
    sta a:$4301
    lda #1
    sta a:$420b
.endif
    rep #$20
    .a16
    lda #0
    sta f:PROGRESS_COUNT
    sep #$20
.ifdef CHAT_V1
    rep #$10
    .i16
    jsr chat_wait
    sep #$10
    .i8
.endif
    .a8
.ifdef TERMINAL_SETTINGS
    rep #$10
    .i16
    ldx #rune_read
    jsr rune_show
.if ::TERMINAL_CAPACITY >= 32
    lda #$11
    sta TM
.endif
    sep #$10
    .i8
.endif
    rts
.endproc

; Row 4 under the draft carries one short note. X = length, Y = offset.
STATUS_ROW = 4
.proc draw_status
    sep #$30
    .a8
    .i8
    lda #STATUS_ROW
    sta a:ROW
    lda #1
    sta a:COL
@letter:
    phx
    phy
    lda status_lines,y
    jsr put_tile
    ply
    plx
    iny
    dex
    bne @letter
    rts
.endproc

; Foreground progress between model positions. Layer code calls this bank
; with JSL while NMI stays enabled. Each call waits for the next VBlank and
; writes one word on row 17: a mark on the first pass across 28 cells, a
; blank on the next, so the row keeps changing during a long wait.
PROGRESS_COUNT = $7e3206
.proc show_progress
    phb
    phd
    php
    phk
    plb
    rep #$30
    .a16
    .i16
    lda #0
    tcd
    lda f:PROGRESS_COUNT
    inc a
    sta f:PROGRESS_COUNT
    dec a
    ldy #KEY_MARK
@pass:
    cmp #28
    bcc @cell
    sbc #28
    pha
    tya
    eor #KEY_MARK
    tay
    pla
    bra @pass
@cell:
    clc
    adc #17*32+1
    tax
    sep #$20
    .a8
@visible:
    lda a:$4212
    bmi @visible
@blank:
    lda a:$4212
    bpl @blank
    lda #$80
    sta VMAIN
    stx VMADD
    tya
    sta VMDATAL
.ifdef TERMINAL_SETTINGS
.if ::TERMINAL_CAPACITY >= 32
    lda #8
    sta VMDATAL+1
.else
    stz VMDATAL+1
.endif
.else
    stz VMDATAL+1
.endif
.ifdef CHAT_V1
    jsr chat_wait
.endif
.ifdef TERMINAL_SETTINGS
    ; Change pose only at a real prompt-position boundary.
    lda f:PROGRESS_COUNT
    and #1
    .if ::TERMINAL_CAPACITY >= 32
    ldx #reading_pose
    .else
    ldx #rune_read
    .endif
    cmp #0
    beq :+
    .if ::TERMINAL_CAPACITY >= 32
    ldx #writing_pose
    .else
    ldx #rune_ink
    .endif
:
    jsr rune_show
.if ::TERMINAL_CAPACITY >= 32
    lda #$13
    sta TM
.endif
.endif
    plp
    pld
    plb
    rtl
.endproc

CANCEL_FLAG = $7e3205
CAST_CHORD = $054a
status_lines:
stopped_note: .byte 19,20,15,16,16,5,4,0,0,4,18,1,6,20,0,11,5,16,20
stopped_note_end:
short_note: .byte 15,18,4,5,18,0,14,5,5,4,19,0,20,23,15,0,12,5,20,20,5,18,19
short_note_end:
.ifdef CHAT_V1
; ASK A QUESTION OR PICK A TOPIC
empty_note: .byte 1,19,11,0,1,0,17,21,5,19,20,9,15,14,0,15,18,0,16,9,3,11,0,1,0,20,15,16,9,3
empty_note_end:
.endif
.ifndef ACTION_PANEL
; Rows 13 to 19 while the model writes. Row 15 says how to stop.
.ifdef CHAT_V1
footer_zero: .byte 0
writing_footer:
    .word 0,2,0,19,20,15,16,19,0,1,14,4,0,11,5,5,16,19,0,20,8,5,0,4,18,1,6,20
writing_footer_end:
.else
writing_footer:
    .res 2*32*2,0
    .word 0,2,0,19,20,15,16,19,0,1,14,4,0,11,5,5,16,19,0,20,8,5,0,4,18,1,6,20
    .res 2*(32-28),0
    .res 2*32*4,0
writing_footer_end:
.endif
.endif
.if .defined(ACTION_PANEL) .and (.not .defined(STATION_PLAY))
desk_title: .byte 19,20,1,20,9,15,14,0,1,3,20,9,15,14,0,4,5,19,11
desk_title_end:
desk_goal: .byte 15,18,4,5,18,0,0,20,23,15,0,15,18,0,20,8,18,5,5,0,12,5,20,20,5,18,19
desk_goal_end:
.proc draw_desk_goal
    sep #$30
    .a8
    .i8
    lda #13
    sta a:ROW
    lda #1
    sta a:COL
    ldy #0
@title:
    phy
    lda desk_title,y
    jsr put_tile
    ply
    iny
    cpy #desk_title_end-desk_title
    bne @title
    lda #15
    sta a:ROW
    lda #1
    sta a:COL
    ldy #0
@goal:
    phy
    lda desk_goal,y
    jsr put_tile
    ply
    iny
    cpy #desk_goal_end-desk_goal
    bne @goal
    rts
.endproc
.endif

edit_hint:
.ifdef CHAT_QUICK
    ; A TYPE  B ERASE  SELECT SPACE
    .byte 1,0,20,25,16,5,0,0,2,0,5,18,1,19,5,0,0,19,5,12,5,3,20,0,19,16,1,3,5
.else
    .byte 1,0,20,25,16,5,0,0,2,0,5,18,1,19,5,0,0,19,20,1,18,20,0,18,21,14
.endif
edit_hint_end:
.ifdef ACTION_PANEL
writing_hint: .byte 0,19,3,15,18,9,14,7,0,0,2,0,5,4,9,20
.else
writing_hint: .byte 0,23,18,9,20,9,14,7,0,0,2,0,5,4,9,20
.endif
.res 16,0


.ifndef ACTION_PANEL
; One byte of editor-only work. The stored draft and its tokenizer IDs
; stay independent of the highlighted seed.
STARTER_OFFSET = $0548
.ifdef CHAT_V1
; T4S CHAT V1. Inspector digit tiles start at 45.
chat_title: .byte 20,49,19,0,3,8,1,20,0,22,46
chat_title_end:
.ifdef CHAT_QUICK
quick_cursor: .byte 0,$40,$60,$70,$60,$40,0,0
; The shared editor cycles indices 0, 3, 6. Pad each display slot to 14.
quick_offsets: .byte 0,0,0,14,0,0,28
quick_lengths: .byte 3,0,0,14,0,0,4
.proc quick_pick
    .a8
    .i8
    lda quick_lengths,x
    sta a:PLEN
    lda quick_offsets,x
    tax
    ldy #0
@copy:
    lda starter_letters,x
    sta a:PROMPT,y
    inx
    iny
    cpy a:PLEN
    bne @copy
    rts
.endproc
starter_letters:
    .byte 8,5,25
    .res 11,0
    .byte 19,9,24,0,20,9,13,5,19,0,14,9,14,5
    .byte 13,1,18,19
    .res 10,0
.else
starter_letters: .byte 8,5,25, 23,8,25, 19,21,14
.endif
.else
starter_letters: .byte 6,15,7, 15,23,12, 11,5,25
.endif
starter_title: .byte 19,20,1,18,20,5,18
starter_title_end:
starter_help: .byte 12,0,18,0,2,18,15,23,19,5,0,0,0,25,0,21,19,5
starter_help_end:
.ifdef WIDE_DRAFT
.ifdef CHAT_V1
.ifdef CHAT_QUICK
; LIMIT 30 LETTERS AND SPACES
space_hint: .byte 12,9,13,9,20,0,48,45,0,12,5,20,20,5,18,19,0,1,14,4,0,19,16,1,3,5,19
.else
; SELECT SPACE   LIMIT NN
space_hint: .byte 19,5,12,5,3,20,0,19,16,1,3,5,0,0,0,12,9,13,9,20,0
.if DRAFT_CAP >= 10
    .byte 45+(DRAFT_CAP/10)
.endif
    .byte 45+(DRAFT_CAP .mod 10)
.endif
.else
space_hint: .byte 19,5,12,5,3,20,0,19,16,1,3,5,0,0,0,5,9,7,8,20,0,3,5,12,12,19
.endif
space_hint_end:
.endif

.proc draw_starter_panel
    sep #$30
    .a8
    .i8
    lda #13
    sta a:ROW
    lda #1
    sta a:COL
    ldy #0
@title:
    phy
    lda starter_title,y
    jsr put_tile
    ply
    iny
    cpy #starter_title_end-starter_title
    bne @title
    lda #15
    sta a:ROW
    lda #1
    sta a:COL
    ldy #0
@help:
    phy
    lda starter_help,y
    jsr put_tile
    ply
    iny
    cpy #starter_help_end-starter_help
    bne @help
.ifdef WIDE_DRAFT
    lda #17
    sta a:ROW
    lda #1
    sta a:COL
    ldy #0
@spaces:
    phy
    lda space_hint,y
    jsr put_tile
    ply
    iny
    cpy #space_hint_end-space_hint
    bne @spaces
.endif
    jmp draw_starter_name
.endproc

.proc draw_starter_name
    sep #$30
    .a8
    .i8
    lda #13
    sta a:ROW
    lda #11
    sta a:COL
    ldy a:STARTER_OFFSET
.ifdef CHAT_QUICK
    lda quick_offsets,y
    tay
    ldx #14
.else
    ldx #3
.endif
@letter:
    phx
    phy
    lda starter_letters,y
    jsr put_tile
    ply
    plx
    iny
    dex
    bne @letter
.ifdef TERMINAL_SETTINGS
.ifdef WIDE_DRAFT
.if ::TERMINAL_CAPACITY >= 32
    jsr draw_opening
.endif
.endif
    jmp draw_decode_setting
.else
    rts
.endif
.endproc
.if .defined(TERMINAL_SETTINGS) .and (.not .defined(CHAT_V1))
.include "terminal_decoding.inc"
.endif
.endif
