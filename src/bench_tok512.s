; Encode one bounded UTF-8 prompt using converter-produced tok512 tables.
; The Rust builder places UTF-8 and sparse pair directories after the marker.
; All ids, ranks, counts and offsets are 16-bit. Work RAM holds the live ids.
.p816
.smart
.ifdef WIDE_DRAFT
.include "terminal_layout.inc"
.endif
.segment "CODE"
.ifdef TERMINAL_INPUT
    jmp reset
.endif

T_COUNT = $20
T_POS   = $22
T_LEN   = $24
T_PAIR  = $26
T_BEST  = $28
T_WHERE = $2a
T_ID    = $2c
T_RIGHT = $2e
T_END   = $30
T_CHAR  = $32
T_STOP  = $34
T_BYTE  = $36
T_BUF   = $0400

.proc rti_stub
    rti
.endproc

; The initial token count is bounded by input bytes + BOS + prefix + EOS.
; T_COUNT is a byte offset into a word array.
.proc push
    .a16
    .i16
    ldx a:T_COUNT
    sta a:T_BUF,x
    inx
    inx
    stx a:T_COUNT
    rts
.endproc

; T_POS points to a non-ASCII byte. Each 8-byte record holds length,
; four UTF-8 bytes and the token id. A zero length terminates the list.
.proc wide_char
    .a16
    .i16
    stz a:T_CHAR
@record:
    ldx a:T_CHAR
    lda unicode,x
    beq @fallback
    clc
    adc a:T_POS
    cmp a:T_LEN
    bcc @try
    beq @try
    bra @next
@try:
    sta a:T_STOP
    inx
    inx
    ldy a:T_POS
@byte:
    lda unicode,x
    and #255
    sta a:T_BYTE
    .ifdef TERMINAL_INPUT
        .ifdef WIDE_DRAFT
            lda a:INPUT_TEXT,y
        .else
            lda a:$1f72,y
        .endif
    .else
        lda prompt,y
    .endif
    and #255
    cmp a:T_BYTE
    bne @next
    inx
    iny
    tya
    cmp a:T_STOP
    bne @byte
    sty a:T_POS
    ldx a:T_CHAR
    lda unicode+6,x
    rts
@next:
    lda a:T_CHAR
    clc
    adc #8
    sta a:T_CHAR
    bra @record
@fallback:
    ldy a:T_POS
    .ifdef TERMINAL_INPUT
        .ifdef WIDE_DRAFT
            lda a:INPUT_TEXT,y
        .else
            lda a:$1f72,y
        .endif
    .else
        lda prompt,y
    .endif
    and #255
    clc
    adc #3
    inc a:T_POS
    rts
.endproc

; Select the highest score. Strict comparison retains the first tied pair.
.proc merge
    .a16
    .i16
@round:
    stz a:T_BEST
    stz a:T_PAIR
@pair:
    lda a:T_PAIR
    clc
    adc #2
    cmp a:T_COUNT
    bcs @apply
    tax
    lda a:T_BUF,x
    sta a:T_RIGHT
    ldx a:T_PAIR
    lda a:T_BUF,x
    asl a
    tax
    lda starts+2,x
    sta a:T_END
    lda starts,x
@find:
    cmp a:T_END
    bcs @advance
    tax
    lda pairs,x
    cmp a:T_RIGHT
    beq @hit
    bcs @advance
    txa
    clc
    adc #6
    bra @find
@hit:
    lda pairs+4,x
    cmp a:T_BEST
    bcc @advance
    beq @advance
    sta a:T_BEST
    lda pairs+2,x
    sta a:T_ID
    lda a:T_PAIR
    sta a:T_WHERE
@advance:
    inc a:T_PAIR
    inc a:T_PAIR
    bra @pair
@apply:
    lda a:T_BEST
    beq @done
    ldx a:T_WHERE
    lda a:T_ID
    sta a:T_BUF,x
    dec a:T_COUNT
    dec a:T_COUNT
@move:
    inx
    inx
    txa
    cmp a:T_COUNT
    bcs @round
    lda a:T_BUF+2,x
    sta a:T_BUF,x
    bra @move
@done:
    rts
.endproc

.proc reset
    sei
    clc
    xce
    cld
    rep #$30
    .a16
    .i16
.ifndef TERMINAL_INPUT
    ldx #$01ff
    txs
.endif
    phk
    plb
    stz a:T_COUNT
    stz a:T_POS
    stz a:$0010
    .ifdef TERMINAL_INPUT
        .ifdef CHAT_V1
            lda a:$1f70
            cmp #DRAFT_CAP+1
        .elseif .defined(WIDE_DRAFT)
            lda a:INPUT_TEXT-2
            cmp #INPUT_LIMIT+1
        .else
            lda a:$1f70
            cmp #4
        .endif
        bcc @valid_keyboard
        jmp @invalid
@valid_keyboard:
        .ifdef CHAT_V1
            clc
            adc #7
        .endif
    .else
        lda prompt_len
    .endif
    cmp #253
    bcc @length
    lda #1
    sta a:$0012
    bra @finish
@length:
    sta a:T_LEN
    stz a:$0012
    lda flags
    and #1
    beq @prefix
    jsr push
@prefix:
    lda a:T_LEN
    beq @eos
    lda prefix_id
    cmp #512
    bcs @text
    jsr push
@text:
    ldy a:T_POS
    tya
    cmp a:T_LEN
    bcs @merge
    .ifdef CHAT_V1
        ; Read the framing and the draft as one byte stream, so a normal
        ; BPE merge can cross either boundary. Leave editor bytes untouched.
        cpy #6
        bcc @chat_prefix
        inc a
        cmp a:T_LEN
        beq @chat_lf
        tyx
        lda f:CHAT_DRAFT-6,x
        ; Editor input is A..Z and spaces. Keep the first letter as shown
        ; and lowercase the remaining bytes for the conversation vocabulary.
        cpy #6
        beq @chat_byte
        ora #$0020
        bra @chat_byte
@chat_prefix:
        lda chat_prefix,y
        bra @chat_byte
@chat_lf:
        lda #10
@chat_byte:
    .elseif .defined(TERMINAL_INPUT)
        .ifdef WIDE_DRAFT
            lda a:INPUT_TEXT,y
        .else
            lda a:$1f72,y
        .endif
    .else
        lda prompt,y
    .endif
    and #255
    cmp #128
    bcs @wide
    asl a
    tax
    lda ascii,x
    inc a:T_POS
    bra @append
@wide:
    jsr wide_char
@append:
    jsr push
    bra @text
@merge:
    jsr merge
@eos:
    lda flags
    and #2
    beq @finish
    jsr push
@finish:
.ifdef TERMINAL_INPUT
    lda a:T_COUNT
    beq @invalid
.ifdef WIDE_DRAFT
.ifdef CHAT_V1
    cmp #2*DRAFT_TOK_CAP+1
.else
    cmp #2*(INPUT_LIMIT+2)+1
.endif
.else
    cmp #11
.endif
    bcs @invalid
    lsr a
    sta a:$1f4e
    ldx a:T_COUNT
@copy:
    dex
    dex
    lda a:T_BUF,x
.ifdef WIDE_DRAFT
    sta f:DRAFT_IDS,x
.else
    sta a:$1f76,x
.endif
    cpx #0
    bne @copy
    rtl
@invalid:
    lda #2
    sta a:$0010
    bra @invalid
.endif
    lda #1
    sta a:$0010
@park:
    bra @park
.endproc

.ifdef CHAT_V1
chat_prefix: .byte "User: ",0
.endif

.byte "TOKENS4SNES-BPE512",0
flags:      .word 0
prefix_id:  .word 0
prompt_len: .word 0
prompt:     .res 254,0
ascii:      .res 256,0
unicode:    .res 513*8,0
starts:     .res 513*2,0
pairs:      .res 16384,0

.segment "HEADER"
.byte "TOKENIZER 512        "
.byte $20,$00,$05,$00,$01,$00,$00
.word 0,0
.segment "VECTORS"
.word 0,0,rti_stub,rti_stub,rti_stub,rti_stub,0,rti_stub
.word 0,0,rti_stub,0,rti_stub,rti_stub,reset,rti_stub
