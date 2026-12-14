; The text panel under the room: notebook pages, idea cards, the songbook
; and the sung words. Original 65816 code. The panel is rebuilt in WRAM
; every frame and copied in vertical blank.

PAL_INK  = $04
PAL_GOLD = $08
PAL_DIM  = $0c

; ---------------------------------------------------------------- helpers

.proc buf_start
    .a8
    stz z:BUF_N
    stz z:BUF_N+1
    rts
.endproc

; A8: append one character.
.proc buf_char
    .a8
    .i16
    ldx z:BUF_N
    cpx #28
    bcs :+
    sta a:LINEBUF,x
    inc z:BUF_N
:
    rts
.endproc

; Append the zero-terminated string at [PTR].
.proc buf_text
    .a8
    .i16
    ldy #0
@char:
    lda [PTR],y
    beq @done
    phy
    jsr buf_char
    ply
    iny
    cpy #28
    bne @char
@done:
    rts
.endproc

; X = a bank-0 string.
.proc buf_cstr
    .a8
    .i16
    stx z:PTR
    stz z:PTR+2
    jmp buf_text
.endproc

; A8: append a number in 0..255 without leading zeros.
.proc buf_num
    .a8
    .i16
    sta z:T6
    stz z:T6+1
    cmp #100
    bcc @tens
    ldx #0
@hundreds:
    inx
    sec
    sbc #100
    cmp #100
    bcs @hundreds
    sta z:T6
    txa
    clc
    adc #'0'
    jsr buf_char
    lda z:T6
    bra @two
@tens:
    cmp #10
    bcc @one
@two:
    ldx #0
@ten:
    cmp #10
    bcc :+
    inx
    sec
    sbc #10
    bra @ten
:
    sta z:T6
    txa
    clc
    adc #'0'
    jsr buf_char
    lda z:T6
@one:
    clc
    adc #'0'
    jmp buf_char
.endproc

; A8: append a note name for pitch class A (0 = C).
.proc buf_note
    .a8
    .i16
    rep #$20
    .a16
    and #$00ff
    asl a
    tax
    sep #$20
    .a8
    lda f:note_names,x
    phx
    jsr buf_char
    plx
    lda f:note_names+1,x
    cmp #' '
    beq :+
    jmp buf_char
:
    rts
.endproc

; A8: append the chord named by a band chord byte.
.proc buf_chord
    .a8
    .i16
    pha
    and #$3f
    sec
    sbc #8
    rep #$20
    .a16
    and #$00ff
    tax
    sep #$20
    .a8
    lda f:mod12,x
    jsr buf_note
    pla
    and #$c0
    beq @done
    cmp #$40
    bne @power
    lda #'m'
    jmp buf_char
@power:
    lda #'5'
    jmp buf_char
@done:
    rts
.endproc

; Print LINEBUF on ROW in PAL.
.proc buf_show
    .a8
    .i16
    ldx z:BUF_N
    stz a:LINEBUF,x
    ldx #LINEBUF
    stx z:PTR
    stz z:PTR+2
    stz z:HIGHLIGHT
    jmp print_row
.endproc

; X = a bank-0 string, printed on ROW in PAL.
.proc show_cstr
    .a8
    .i16
    stx z:PTR
    stz z:PTR+2
    stz z:HIGHLIGHT
    jmp print_row
.endproc

; Print the string at [PTR] on ROW from column 2. The first HIGHLIGHT
; characters take the gold ink.
.proc print_row
    .a8
    .i16
    lda z:ROW
    sec
    sbc #19
    rep #$20
    .a16
    and #$00ff
    xba
    lsr a
    lsr a
    clc
    adc #PANEL+4
    sta z:T7
    sep #$20
    .a8
    ldy #0
@char:
    lda [PTR],y
    beq @done
    rep #$20
    .a16
    and #$007f
    tax
    sep #$20
    .a8
    lda f:charmap,x
    sta z:T5
    lda z:PAL
    cpy z:HIGHLIGHT
    bcs :+
    lda #PAL_GOLD
:
    sta z:T5+1
    phy
    rep #$20
    .a16
    tya
    asl a
    clc
    adc z:T7
    tax
    lda z:T5
    sta a:0,x
    sep #$20
    .a8
    ply
    iny
    cpy #28
    bne @char
@done:
    rts
.endproc

.proc clear_panel
    .a8
    .i16
    rep #$20
    .a16
    ldx #9*64-2
@clear:
    stz a:PANEL,x
    dex
    dex
    bpl @clear
    sep #$20
    .a8
    rts
.endproc

; A8: A = row, X = bank-0 string, ink.
.proc ink_line
    .a8
    sta z:ROW
    lda #PAL_INK
    sta z:PAL
    jmp show_cstr
.endproc

; PTR at topic record field: A = topic, X = table base offset in WORDS.
.proc topic_title_ptr
    .a8
    .i16
    lda a:RECIPE+R_TOPIC
    asl a
    clc
    adc a:RECIPE+R_TOPIC
    clc
    adc a:RECIPE+R_TITLE
    jmp title_record
.endproc

; A8: A = topic * 3 + title. PTR = its title string.
.proc title_record
    .a8
    rep #$20
    .a16
    and #$00ff
    asl a
    asl a
    asl a
    asl a
    asl a
    clc
    adc #titles & $ffff
    sta z:PTR
    sep #$20
    .a8
    lda #^titles
    sta z:PTR+2
    rts
.endproc

; A8: A = topic. PTR = its name.
.proc topic_name_ptr
    .a8
    rep #$20
    .a16
    and #$00ff
    asl a
    asl a
    asl a
    asl a
    asl a
    clc
    adc #topic_names & $ffff
    sta z:PTR
    sep #$20
    .a8
    lda #^topic_names
    sta z:PTR+2
    rts
.endproc

; A8: A = topic. PTR = its idea card word.
.proc topic_word_ptr
    .a8
    rep #$20
    .a16
    and #$00ff
    asl a
    asl a
    asl a
    asl a
    clc
    adc #topic_words & $ffff
    sta z:PTR
    sep #$20
    .a8
    lda #^topic_words
    sta z:PTR+2
    rts
.endproc

; A8: A = local line. Prints that line of the recipe's topic on ROW, PAL.
.proc show_line
    .a8
    .i16
    sta z:LOCAL
    jsr line_record
    stz z:HIGHLIGHT
    jmp print_row
.endproc

; ------------------------------------------------------------------ panel

.proc draw_panel
    .a8
    .i16
    jsr clear_panel
    lda z:MODE
    cmp #MODE_REST
    bne :+
    lda #22
    ldx #resting
    jsr ink_line
    lda #25
    ldx #wake_text
    jmp ink_line
:
    lda z:CARD
    beq :+
    jmp draw_card
:
    lda z:MODE
    cmp #MODE_STAGE
    bne :+
    jsr draw_page
    ldx #studio_keys
    jsr last_page
    bne @keys
    lda z:COZY
    bne @keys
    lda #24
    sta z:ROW
    lda #PAL_GOLD
    sta z:PAL
    ldx #concert_ask
    jsr show_cstr
    ldx #concert_keys
@keys:
    lda #25
    jsr ink_line
    bra @footer
:
    cmp #MODE_YARD
    bne :+
    jsr draw_song
    bra @footer
:
    jsr draw_title
    lda #22
    ldx #cheering
    jsr ink_line
    lda #23
    ldx #after_song
    jsr ink_line
@footer:
    jsr cozy_note
    lda #26
    sta z:ROW
    lda #PAL_DIM
    sta z:PAL
    ldx #no_sound
    lda z:EPOCH
    beq @show
    ldx #model_off
    lda z:QUEUED
    beq @show
    lda #PAL_GOLD
    sta z:PAL
    ldx #queued_text
@show:
    jmp show_cstr
.endproc

; For a moment after R, row 24 says what cozy mode does now.
.proc cozy_note
    .a8
    lda z:NOTE_TIMER
    beq @done
    lda #24
    sta z:ROW
    lda #PAL_GOLD
    sta z:PAL
    ldx #cozy_on
    lda z:COZY
    bne :+
    ldx #cozy_off
:
    jmp show_cstr
@done:
    rts
.endproc

.proc draw_title
    .a8
    jsr topic_title_ptr
    lda #20
    sta z:ROW
    lda #PAL_INK
    sta z:PAL
    stz z:HIGHLIGHT
    jmp print_row
.endproc

; One notebook page.
.proc draw_page
    .a8
    .i16
    ; Header: NOTEBOOK, page number and name.
    jsr buf_start
    ldx #notebook_word
    jsr buf_cstr
    lda z:STAGE
    inc a
    jsr buf_num
    lda #' '
    jsr buf_char
    jsr buf_char
    jsr page_code
    cmp #STAGE_FIX
    bcc :+
    lda #6
:
    rep #$20
    .a16
    and #$00ff
    asl a
    tax
    lda f:page_names,x
    tax
    sep #$20
    .a8
    jsr buf_cstr
    lda #20
    sta z:ROW
    lda #PAL_INK
    sta z:PAL
    jsr buf_show
    lda #22
    sta z:ROW
    jsr page_code
    cmp #STAGE_FIX
    bcc :+
    jmp page_fix
:
    rep #$20
    .a16
    and #$00ff
    asl a
    tax
    sep #$20
    .a8
    jmp (page_jumps,x)
.endproc

page_jumps:
    .addr page_topic, page_title, page_feel, page_chords, page_melody
    .addr page_words, page_fix, page_clean, page_ready

.proc page_topic
    .a8
    .i16
    lda a:RECIPE+R_TOPIC
    jsr topic_name_ptr
    stz z:HIGHLIGHT
    jsr print_row
    lda #23
    sta z:ROW
    lda #PAL_DIM
    sta z:PAL
    lda a:RECIPE+R_SOURCE
    bne :+
    ldx #own_idea
    jmp show_cstr
:
    cmp #1
    bne @lick
    jsr buf_start
    ldx #your_word
    jsr buf_cstr
    lda a:RECIPE+R_TOPIC
    jsr topic_word_ptr
    jsr buf_text
    jmp buf_show
@lick:
    ldx #lick_rises
    rep #$20
    .a16
    lda a:RECIPE+R_LICK_N
    and #$00ff
    tay
    sep #$20
    .a8
    lda a:RECIPE+R_LICK-1,y
    cmp a:RECIPE+R_LICK
    beq @level
    bcs @show
    ldx #lick_falls
    bra @show
@level:
    ldx #lick_level
@show:
    jmp show_cstr
.endproc

.proc page_title
    .a8
    jsr topic_title_ptr
    stz z:HIGHLIGHT
    jsr print_row
    lda #23
    ldx #title_note
    sta z:ROW
    lda #PAL_DIM
    sta z:PAL
    jmp show_cstr
.endproc

.proc page_feel
    .a8
    .i16
    lda a:RECIPE+R_FEEL
    rep #$20
    .a16
    and #$00ff
    asl a
    tax
    lda f:feel_names,x
    tax
    sep #$20
    .a8
    jsr show_cstr
    lda #23
    sta z:ROW
    lda #PAL_DIM
    sta z:PAL
    jsr buf_start
    ldx #key_of
    jsr buf_cstr
    lda a:RECIPE+R_KEY
    jsr buf_note
    ldx #three_spaces
    jsr buf_cstr
    ; 7500 / ticks per sixteenth = beats per minute.
    ldx #7500
    stx a:$4204
    lda a:RECIPE+R_TEMPO
    sta a:$4206
    jsr divide_wait
    lda a:$4214
    jsr buf_num
    ldx #bpm_text
    jsr buf_cstr
    jmp buf_show
.endproc

.proc divide_wait
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    rts
.endproc

.proc page_chords
    .a8
    .i16
    jsr buf_start
    ldx #verse_word
    jsr buf_cstr
    lda a:RECIPE+R_VPROG
    jsr buf_prog
    jsr buf_show
    lda #23
    sta z:ROW
    jsr buf_start
    ldx #chorus_word
    jsr buf_cstr
    lda a:RECIPE+R_CPROG
    jsr buf_prog
    jmp buf_show
.endproc

; A8: A = progression id. Appends its four chords.
.proc buf_prog
    .a8
    .i16
    sta z:T8
    lda a:RECIPE+R_FEEL
    sta z:FEEL
    ldy #0
@chord:
    phy
    lda z:T8
    jsr prog_chord
    jsr chord_byte
    jsr buf_chord
    lda #' '
    jsr buf_char
    ply
    iny
    cpy #4
    bne @chord
    rts
.endproc

.proc page_melody
    .a8
    .i16
    jsr buf_start
    ldx #lick_word
    jsr buf_cstr
    ldy #0
@note:
    cpy z:LICK_N16
    beq @done
    lda a:RECIPE+R_LICK,y
    rep #$20
    .a16
    and #$00ff
    tax
    sep #$20
    .a8
    lda f:penta,x
    clc
    adc a:RECIPE+R_KEY
    rep #$20
    .a16
    and #$00ff
    tax
    sep #$20
    .a8
    lda f:mod12,x
    phy
    jsr buf_note
    lda #' '
    jsr buf_char
    ply
    iny
    bra @note
@done:
    jsr buf_show
    lda #23
    sta z:ROW
    lda #PAL_DIM
    sta z:PAL
    jsr buf_start
    ldx #verse_tune
    jsr buf_cstr
    lda a:RECIPE+R_VCON
    inc a
    jsr buf_num
    ldx #chorus_tune
    jsr buf_cstr
    lda a:RECIPE+R_CCON
    inc a
    jsr buf_num
    jmp buf_show
.endproc

.proc page_words
    .a8
    lda a:RECIPE+R_TITLE
    clc
    adc #20
    jsr show_line
    lda #23
    sta z:ROW
    lda #PAL_DIM
    sta z:PAL
    lda a:RECIPE+R_VERSE1
    jmp show_line
.endproc

; A failed check and the line that fixed it.
.proc page_fix
    .a8
    .i16
    jsr page_slot
    and #$0f
    cmp #5
    beq @lift
    dec a
    rep #$20
    .a16
    and #$00ff
    asl a
    tax
    lda f:fix_names,x
    tax
    sep #$20
    .a8
    jsr show_cstr
    lda #23
    sta z:ROW
    lda #PAL_GOLD
    sta z:PAL
    jsr page_slot_offset
    lda a:RECIPE,x
    jmp show_line
@lift:
    ldx #low_chorus
    jsr show_cstr
    lda #23
    sta z:ROW
    lda #PAL_GOLD
    sta z:PAL
    jsr buf_start
    ldx #lift_it
    jsr buf_cstr
    lda a:RECIPE+R_LIFT
    jsr buf_num
    ldx #steps_word
    jsr buf_cstr
    jmp buf_show
.endproc

; Out: A = the page code (X kept as the page's STAGES index).
.proc page_slot
    .a8
    jmp page_code
.endproc

; Out: X = the recipe offset this page rewrote.
.proc page_slot_offset
    .a8
    .i16
    jsr page_code
    lda a:STAGES+1,x
    rep #$20
    .a16
    and #$00ff
    tax
    sep #$20
    .a8
    rts
.endproc

.proc page_clean
    .a8
    ldx #clean_text
    jsr show_cstr
    lda #23
    ldx #nothing_to_fix
    sta z:ROW
    lda #PAL_DIM
    sta z:PAL
    jmp show_cstr
.endproc

.proc page_ready
    .a8
    .i16
    jsr topic_title_ptr
    stz z:HIGHLIGHT
    jsr print_row
    lda #23
    sta z:ROW
    lda #PAL_DIM
    sta z:PAL
    jsr buf_start
    ; Seconds = ticks * 16 * bars * 2 ms = ticks * bars * 4 / 125.
    lda a:RECIPE+R_TEMPO
    sta a:$4202
    ldx z:FEEL
    lda f:plan_bars,x
    sta z:T8
    sta a:$4203
    nop
    nop
    nop
    nop
    rep #$20
    .a16
    lda a:$4216
    asl a
    asl a
    sta a:$4204
    sep #$20
    .a8
    lda #125
    sta a:$4206
    jsr divide_wait
    ldx a:$4214
    stx a:$4204
    lda #60
    sta a:$4206
    jsr divide_wait
    lda a:$4214
    jsr buf_num
    ldx #min_word
    jsr buf_cstr
    lda a:$4216
    cmp #10
    bcs :+
    pha
    lda #'0'
    jsr buf_char
    pla
:
    jsr buf_num
    ldx #sec_word
    jsr buf_cstr
    lda z:T8
    jsr buf_num
    ldx #bars_word
    jsr buf_cstr
    jmp buf_show
.endproc

; ------------------------------------------------------------------ cards

.proc draw_card
    .a8
    .i16
    lda z:CARD
    cmp #TAPE_CARD
    bne :+
    jmp draw_tape
:
    cmp #3
    bne :+
    jmp draw_encore
:
    cmp #2
    beq @lick
    lda #20
    ldx #card_word
    jsr ink_line
    lda #22
    sta z:ROW
    lda #PAL_GOLD
    sta z:PAL
    jsr buf_start
    lda #'['
    jsr buf_char
    lda #' '
    jsr buf_char
    lda z:CARD_SEL
    jsr topic_word_ptr
    jsr buf_text
    lda #' '
    jsr buf_char
    lda #']'
    jsr buf_char
    jsr buf_show
    lda #23
    sta z:ROW
    lda #PAL_DIM
    sta z:PAL
    lda z:CARD_SEL
    jsr topic_name_ptr
    stz z:HIGHLIGHT
    jsr print_row
    lda #25
    ldx #word_keys
    jsr ink_line
    lda #26
    ldx #word_keys2
    jmp ink_line
@lick:
    lda #20
    ldx #card_lick
    jsr ink_line
    lda #22
    sta z:ROW
    lda #PAL_GOLD
    sta z:PAL
    jsr buf_start
    ldy #0
@note:
    cpy z:IDEA_N16
    beq @shown
    lda a:IDEA_DEG,y
    rep #$20
    .a16
    and #$00ff
    tax
    sep #$20
    .a8
    lda f:penta,x
    rep #$20
    .a16
    and #$00ff
    tax
    sep #$20
    .a8
    lda f:mod12,x
    phy
    jsr buf_note
    lda #' '
    jsr buf_char
    ply
    iny
    bra @note
@shown:
    lda z:IDEA_N
    bne :+
    ldx #hum_prompt
    jsr buf_cstr
:
    jsr buf_show
    lda #23
    ldx #lick_pad
    jsr ink_line
    lda #25
    ldx #lick_keys
    jsr ink_line
    lda #26
    ldx #lick_keys2
    jmp ink_line
.endproc

.proc draw_encore
    .a8
    .i16
    lda #20
    ldx #songbook_word
    jsr ink_line
    jsr book_pick
    jsr book_slot
    lda a:BOOK+R_TOPIC,x
    sta z:T8
    asl a
    clc
    adc z:T8
    clc
    adc a:BOOK+R_TITLE,x
    jsr title_record
    lda #22
    sta z:ROW
    lda #PAL_GOLD
    sta z:PAL
    stz z:HIGHLIGHT
    jsr print_row
    lda #23
    sta z:ROW
    lda #PAL_DIM
    sta z:PAL
    jsr buf_start
    ldx #song_word
    jsr buf_cstr
    lda z:BOOK_SEL
    inc a
    jsr buf_num
    ldx #of_word
    jsr buf_cstr
    lda z:BOOK_N
    jsr buf_num
    jsr buf_show
    lda #25
    ldx #encore_keys
    jsr ink_line
    lda #26
    ldx #book_back
    jmp ink_line
.endproc

; --------------------------------------------------------------- karaoke

; The song in the yard: its title, the line being sung with the sung
; syllables in gold, the next line, and the section with its chord.
.proc draw_song
    .a8
    .i16
    jsr draw_title
    lda z:STARTED
    bne :+
    lda #22
    ldx #counting_in
    jmp ink_line
:
    lda z:BAND_BAR
    jsr bar_phrase
    sta z:T8
    cmp #$ff
    bne @phrase
    lda #$fe
    sta z:LOCAL
    bra @next
@phrase:
    lsr a
    rep #$20
    .a16
    and #$00ff
    tax
    sep #$20
    .a8
    lda a:SONG+LINE_MAP,x
    sta z:LOCAL
    cmp #$fe
    bne @sung
    ; A lick: name it.
    lda #22
    sta z:ROW
    lda #PAL_DIM
    sta z:PAL
    ldx #hook_lick
    lda z:T8
    cmp #30
    bcc :+
    ldx #guitar_solo
:
    jsr show_cstr
    bra @next
@sung:
    jsr sung_count
    jsr line_record
    lda z:T3
    beq @none
    clc
    adc #LINE_ENDS-1
    rep #$20
    .a16
    and #$00ff
    tay
    sep #$20
    .a8
    lda [PTR],y
    bra @lit
@none:
    lda #0
@lit:
    sta z:HIGHLIGHT
    stz z:HIGHLIGHT+1
    lda #22
    sta z:ROW
    lda #PAL_INK
    sta z:PAL
    jsr print_row
@next:
    jsr next_line
    cmp #$ff
    beq @section
    pha
    lda #23
    sta z:ROW
    lda #PAL_DIM
    sta z:PAL
    pla
    jsr show_line
@section:
    jsr buf_start
    lda z:SECTION
    rep #$20
    .a16
    and #$00ff
    asl a
    tax
    lda f:section_names,x
    tax
    sep #$20
    .a8
    jsr buf_cstr
    lda z:BAND_BAR
    rep #$20
    .a16
    and #$00ff
    asl a
    asl a
    tax
    sep #$20
    .a8
    lda a:SONG+SONG_HEADER,x
    cmp #$ff
    beq :+
    pha
    ldx #three_spaces
    jsr buf_cstr
    pla
    jsr buf_chord
:
    lda #25
    sta z:ROW
    lda #PAL_INK
    sta z:PAL
    jmp buf_show
.endproc

; T8 = phrase byte. Out: T3 = syllables sung so far in this phrase.
.proc sung_count
    .a8
    .i16
    lda z:T8
    lsr a
    jsr phrase_at
    lda z:T8
    and #1
    asl a
    asl a
    asl a
    asl a
    clc
    adc z:BAND_STEP
    sta z:T4
    stz z:T3
    ldx #0
@bit:
    txa
    lsr a
    lsr a
    lsr a
    rep #$20
    .a16
    and #$0003
    tay
    sep #$20
    .a8
    lda (OUT),y
    sta z:T5
    txa
    and #7
    rep #$20
    .a16
    and #$00ff
    tay
    sep #$20
    .a8
    phx
    tyx
    lda f:bit8,x
    plx
    and z:T5
    beq :+
    inc z:T3
:
    txa
    cmp z:T4
    beq @done
    inx
    bra @bit
@done:
    rts
.endproc

; Out: A = the next sung line's local id after the current bar, or $ff.
.proc next_line
    .a8
    .i16
    lda z:BAND_BAR
    sta z:T6
    lda z:T8
    lsr a
    sta z:T7
    lda #12
    sta z:T5
@scan:
    inc z:T6
    lda z:T6
    cmp a:SONG+1
    bcs @none
    jsr bar_phrase
    cmp #$ff
    beq @again
    lsr a
    cmp z:T7
    beq @again
    rep #$20
    .a16
    and #$00ff
    tax
    sep #$20
    .a8
    lda a:SONG+LINE_MAP,x
    cmp #$fe
    bne @found
@again:
    dec z:T5
    bne @scan
@none:
    lda #$ff
@found:
    rts
.endproc

; ---------------------------------------------------------------- strings

notebook_word: .asciiz "PAGE "
page_names:
    .addr name_topic, name_title, name_feel, name_chords, name_melody
    .addr name_words, name_check, name_check, name_ready
name_topic: .asciiz "TOPIC"
name_title: .asciiz "TITLE"
name_feel: .asciiz "KEY AND FEEL"
name_chords: .asciiz "CHORDS"
name_melody: .asciiz "MELODY AND LICK"
name_words: .asciiz "WORDS TO THE TUNE"
name_check: .asciiz "READ IT BACK"
name_ready: .asciiz "TAKE IT OUTSIDE"
own_idea: .asciiz "HIS OWN IDEA TONIGHT"
your_word: .asciiz "YOUR WORD  "
lick_rises: .asciiz "YOUR LICK CLIMBS"
lick_falls: .asciiz "YOUR LICK COMES DOWN"
lick_level: .asciiz "YOUR LICK STAYS LEVEL"
title_note: .asciiz "A NAME FROM THE TOPIC"
key_of: .asciiz "KEY OF "
three_spaces: .asciiz "   "
bpm_text: .asciiz " BPM"
verse_word: .asciiz "VERSE   "
chorus_word: .asciiz "CHORUS  "
lick_word: .asciiz "LICK  "
verse_tune: .asciiz "VERSE TUNE "
chorus_tune: .asciiz "   CHORUS TUNE "
fix_names:
    .addr fix_verse1, fix_verse2, fix_chorus, fix_bridge
fix_verse1: .asciiz "VERSE 1 RHYME MISSED"
fix_verse2: .asciiz "VERSE 2 RHYME MISSED"
fix_chorus: .asciiz "CHORUS RHYME MISSED"
fix_bridge: .asciiz "BRIDGE RHYME MISSED"
low_chorus: .asciiz "CHORUS SITS UNDER THE VERSE"
lift_it: .asciiz "LIFT THE CHORUS "
steps_word: .asciiz " STEPS"
clean_text: .asciiz "EVERY RHYME LANDS"
nothing_to_fix: .asciiz "NOTHING TO FIX"
min_word: .asciiz " MIN "
sec_word: .asciiz " SEC   "
bars_word: .asciiz " BARS"
studio_keys: .asciiz "X IDEA  SELECT SONGS  R COZY"
concert_ask: .asciiz "READY FOR THE CONCERT?"
concert_keys: .asciiz "A TAKE IT OUTSIDE   X IDEA"
cozy_on: .asciiz "COZY ON  HE PLAYS WHEN READY"
cozy_off: .asciiz "COZY OFF  HE ASKS FIRST"
model_off: .asciiz "RULE WRITER   MODEL OFF"
no_sound: .asciiz "SOUND UNIT DID NOT ANSWER"
resting: .asciiz "THE ROOM IS RESTING"
wake_text: .asciiz "START WAKE"
cheering: .asciiz "THE YARD CHEERS"
after_song: .asciiz "BACK TO THE NOTEBOOK"
card_word: .asciiz "IDEA CARD   A WORD"
word_keys: .asciiz "LEFT RIGHT  A GIVE  B BACK"
word_keys2: .asciiz "Y HUM A LICK INSTEAD"
card_lick: .asciiz "IDEA CARD   A LICK"
hum_prompt: .asciiz "HUM UP TO 8 NOTES"
lick_pad: .asciiz "PAD DOWN LEFT UP RIGHT"
lick_keys: .asciiz "A GIVE  B BACK"
lick_keys2: .asciiz "Y A WORD INSTEAD"
songbook_word: .asciiz "SONGBOOK   ENCORE"
song_word: .asciiz "SONG "
of_word: .asciiz " OF "
encore_keys: .asciiz "SELECT NEXT  A YARD  X TAPE"
book_back: .asciiz "B BACK"
counting_in: .asciiz "COUNTING IN"
hook_lick: .asciiz "THE HOOK LICK"
guitar_solo: .asciiz "GUITAR SOLO"
queued_text: .asciiz "NEXT SONG   YOUR IDEA"
section_names:
    .addr sec_quiet, sec_verse, sec_chorus, sec_solo, sec_quiet
sec_quiet: .asciiz "THE BAND"
sec_verse: .asciiz "VERSE"
sec_chorus: .asciiz "CHORUS"
sec_solo: .asciiz "GUITAR"
feel_names:
    .addr feel_steel, feel_clean, feel_drive
feel_steel: .asciiz "STEEL STRING STRUM"
feel_clean: .asciiz "CLEAN ELECTRIC PICKING"
feel_drive: .asciiz "DRIVEN ELECTRIC CHUGS"
lick_buttons: .word $0400, $0200, $0800, $0100
