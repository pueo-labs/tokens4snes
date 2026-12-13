; Return A to 16 bits without touching either index. Each consecutive
; pair includes one latch's overhead. STAT78 resets the byte selectors.
.macro stamp index
    sep #$20
    .a8
    lda a:$213f
    sta a:BEFORE+index
    lda a:$2137
    lda a:$213c
    sta a:STAMPS+4*(index)
    lda a:$213c
    sta a:STAMPS+4*(index)+1
    lda a:$213d
    sta a:STAMPS+4*(index)+2
    lda a:$213d
    sta a:STAMPS+4*(index)+3
    lda a:$213f
    sta a:AFTER+index
    rep #$20
    .a16
.endmacro
