; Keep one completed performance, including all 256 solo choices.
BATTERY=$700000
PAGE=$52
GENERATION=$54
STORED=$56
REPLAY=$58
CONFIRM=$5a
STATUS=$5c
CRC=$5e
NONEMPTY=$60
WORK=$1600
PLAYED=$1660
KEPT=$16c0
SONG_TAG=$d6
SONG_VERSION=$0202
SONG_BYTES=65
SONG_FIRST=PAGE
.macro validate_song
    lda a:WORK+7
    beq @bad
    cmp #4
    bcs @bad
.endmacro
.include "song_journal.inc"

; The SPC echoes the sampled pair. Four successive shifts discard every
; old bit in the destination byte before a take can be committed.
.proc listen
    .a16
    lda a:COUNT
    lsr
    lsr
    tax
    sep #$20
    .a8
    lda a:PLAYED+1,x
    lsr
    lsr
    sta a:PLAYED+1,x
    lda a:$2143
    and #$30
    asl
    asl
    ora a:PLAYED+1,x
    sta a:PLAYED+1,x
    rep #$20
    .a16
    rts
.endproc

; While playing a saved take, stage the next pair between SPC steps.
.proc mix_input
    .a16
    lda a:REPLAY
    beq @live
    lda a:COUNT
    cmp #256
    bcs @live
    lsr
    lsr
    tax
    lda a:COUNT
    and #3
    tay
    lda a:KEPT+1,x
    and #255
    cpy #0
    beq @first
@shift:
    lsr
    lsr
    dey
    bne @shift
@first:
    asl
    asl
    asl
    asl
    bra @mask
@live:
    lda a:LAST_PAD
@mask:
    and #$30
    sep #$20
    .a8
    sta a:$2142
    rts
.endproc

; Only a finished live set can replace a take. A second fresh Up confirms.
.proc keep_mix
    .a16
    lda a:READ_ONLY
    bne @done
    lda a:LAST_PAD
    cmp #$0800
    bne @done
    lda a:REPLAY
    bne @done
    lda a:COUNT
    cmp #256
    bne @done
    lda a:MASK
    cmp #$ff
    bne @done
    lda a:STORED
    beq @commit
    lda a:CONFIRM
    bne @commit
    lda #180
    sta a:CONFIRM
@done:
    rts
@commit:
    stz a:CONFIRM
    sep #$20
    .a8
    jsr commit_mix
    rep #$20
    .a16
    ; Leave the completed take protected from a repeated Up.
    inc a:REPLAY
    rts
.endproc

.proc commit_mix
    .a8
    publish_song
.endproc

.proc draw_status
    .a16
    lda a:CONFIRM
    beq @check
    dec a:CONFIRM
    beq @check
    lda #3
    bra @show
@check:
    lda a:QUIZ
    bne @quiz
    lda a:READ_ONLY
    beq :+
    lda #7
    bra @show
:
    lda a:REPLAY
    beq @live
    lda a:MASK
    cmp #$ff
    beq @saved
    lda #4
    bra @show
@saved:
    lda #5
    bra @show
@live:
    lda a:COUNT
    cmp #256
    bne @idle
    lda a:MASK
    cmp #$ff
    bne @idle
    lda #2
    bra @show
@quiz:
    lda #6
    bra @show
@idle:
    lda a:STORED
@show:
    cmp a:STATUS
    beq @done
    sta a:STATUS
    asl
    asl
    asl
    asl
    asl
    tax
    lda #5*32+2
    sta VMADD
    ldy #16
@copy:
    lda a:labels+22*32,x
    sta VMDATAL
    inx
    inx
    dey
    bne @copy
@done:
    rts
.endproc
