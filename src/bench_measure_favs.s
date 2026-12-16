; A Good Measure opt-in Favorites Edition (#198): 2 battery SRAM favorite slots
; using the shared T4S Slot v1 two-copy journal (src/save_slots.inc, #82).
; Strictly separate from the default 256 KiB volatile A Good Measure cartridge
; ($FFD6=$00, $FFD8=$00 remains volatile pending #171).
;
; 32 KiB SlowROM LoROM ($20) with 8 KiB battery SRAM ($02, $03).
; Mode-7 safe: zero writes to $211B-$2120 or $4202/$4203.
;
; Controls sampled after VBlank:
;   A ($0080): Save Favorite Recipe A (48 B) into Slot 0.
;              If Slot 0 is occupied and W_CONFIRM_ARMED == 0, arms confirm
;              without overwriting! Second A press commits overwrite cleanly.
;   X ($0040): Append Favorite Recipe B (48 B) into Slot 1 (max 2 favorites).
;   Y ($4000): Recall cold-loaded Slot 0 into W_PLAY_RECIPE + CRC-16 (refused if
;              model_version != CURRENT_WRITER_VER = 1).

.p816
.smart
.include "hw.inc"
.include "ppu_init.inc"

RDNMI        = $4210
HVBJOY       = $4212
JOY1L        = $4218

MAX_FAV_SLOTS     = 2
CURRENT_WRITER_VER = 1

; Status & diagnostics ($0200..$023f)
W_CANARY        = $01b0 ; u16 = $AC35
W_DONE          = $0200 ; u8  = 1 when action finished
W_LOADED        = $0201 ; u8  = 1 if valid SRAM loaded on boot
W_FAV_COUNT     = $0202 ; u8  = 0..2 active favorites
W_GEN           = $0204 ; u16 = active journal generation
W_ACTIVE_PG     = $0206 ; u8  = 0, 1, or $FF
W_CONFIRM_ARMED = $0207 ; u8  = 1 when overwrite awaits second A press
W_VER_MISMATCH  = $0208 ; u8  = 1 if any loaded slot has model_version != 1
W_PLAY_OK       = $0209 ; u8  = 1 if Y recalled a version-valid favorite
W_PLAY_CRC      = $020a ; u16 = CRC-16 of recalled 48-byte recipe
W_COMMIT_ERR    = $020c ; u8  = 0 ok, 1 error
W_NMI_CNT       = $020e ; u16
W_LAST_PAD      = $0210 ; u16
W_EDGE          = $0212 ; u16
W_COMMITS       = $0214 ; u16
W_REC_VER_FOUND = $0216 ; u16 = first loaded slot model_version

; Recalled 48-byte A Good Measure recipe ($0300..$032f)
W_PLAY_RECIPE   = $0300
; Staging copy of Recipe A / B / Overwrite C ($0340..$03cf)
W_TMP_REC       = $0340

CANARY_VAL      = $ac35

.segment "CODE"

.proc rti_stub
    rti
.endproc

.proc nmi_handler
    rep #$20
    .a16
    pha
    sep #$20
    .a8
    lda RDNMI
    rep #$20
    .a16
    inc a:W_NMI_CNT
    pla
    rti
.endproc

.proc wait_vblank
    .a8
    .i16
    rep #$20
    .a16
    lda a:W_NMI_CNT
@spin:
    cmp a:W_NMI_CNT
    beq @spin
    sep #$20
    .a8
@jb:
    lda HVBJOY
    and #$01
    bne @jb
    rep #$20
    .a16
    lda a:W_LAST_PAD
    eor #$ffff
    and JOY1L
    sta a:W_EDGE
    lda JOY1L
    sta a:W_LAST_PAD
    sep #$20
    .a8
    rts
.endproc

; Inspect loaded SS_ACTIVE slots for writer-version mismatch (model_version != 1).
.proc check_loaded_versions
    .a8
    .i16
    stz a:W_VER_MISMATCH
    rep #$20
    .a16
    stz a:W_REC_VER_FOUND
    sep #$20
    .a8
    lda z:SS_COUNT
    beq @done
    ; Slot 0 starts at SS_ACTIVE + 10: +0..+1="SL", +2=type, +3=sver, +4..+5=mver, +6..+7=len
    rep #$20
    .a16
    ldx #10
    ldy #0
@lp:
    sep #$20
    .a8
    tya
    cmp z:SS_COUNT
    bcs @done
    rep #$20
    .a16
    lda a:SS_ACTIVE+4,x ; model_version
    cpy #0
    bne @not_first
    sta a:W_REC_VER_FOUND
@not_first:
    cmp #CURRENT_WRITER_VER
    beq @ver_ok
    sep #$20
    .a8
    lda #1
    sta a:W_VER_MISMATCH
    rep #$20
    .a16
@ver_ok:
    lda a:SS_ACTIVE+6,x ; payload_len
    clc
    adc #10             ; 8 B header + 2 B crc
    sta z:SS_PTR
    txa
    clc
    adc z:SS_PTR
    tax
    iny
    bra @lp
@done:
    sep #$20
    .a8
    rts
.endproc

; Overwrite Slot 0 cleanly while preserving Slot 1 (if present) in ONE SINGLE
; atomic alternating-page commit to SRAM (zero intermediate 1-slot SRAM state)!
; Input: SS_SRC = ROM address of 48-byte replacement recipe.
.proc overwrite_slot0_atomic
    .a8
    .i16
    lda z:SS_COUNT
    cmp #2
    bcs @two_slots

    ; Only 0 or 1 slot currently present: commit Slot 0 directly in 1 atomic write.
    stz z:SS_COUNT
    rep #$20
    .a16
    lda #T4SS_HDR_BYTES
    sta z:SS_USED
    lda #CURRENT_WRITER_VER
    sta z:SS_MVER
    lda #48
    sta z:SS_LEN
    sep #$20
    .a8
    lda #2                  ; ItemType::SongRecipe
    sta z:SS_TYPE
    jsr slots_append_and_commit
    bcs @ok_s0
    sec
    rts
@ok_s0:
    stz a:W_VER_MISMATCH
    clc
    rts

@two_slots:
    ; Copy preserved Slot 1 payload (SS_ACTIVE + 76..124) into W_TMP_REC.
    ldx #0
@cp_s1:
    lda a:SS_ACTIVE+76,x
    sta a:W_TMP_REC,x
    inx
    cpx #48
    bne @cp_s1

    ; Stage new Slot 0 header + 48-byte payload + CRC-16 directly in SS_ACTIVE[10..68]
    ; (pure WRAM staging; SRAM stays untouched until slots_append_and_commit!).
    lda #'S'
    sta a:SS_ACTIVE+10
    lda #'L'
    sta a:SS_ACTIVE+11
    lda #2                  ; ItemType::SongRecipe
    sta a:SS_ACTIVE+12
    lda #1                  ; format v1
    sta a:SS_ACTIVE+13
    rep #$20
    .a16
    lda #CURRENT_WRITER_VER
    sta a:SS_ACTIVE+14
    lda #48
    sta a:SS_ACTIVE+16
    sep #$20
    .a8
    ldy #0
@cp_s0:
    lda (SS_SRC),y
    sta a:SS_ACTIVE+18,y
    iny
    cpy #48
    bne @cp_s0
    ; Copy 56 bytes (8B slot hdr + 48B payload) into SS_WORK[10..66) for Slot 0 CRC-16
    ldx #0
@cp_h0:
    lda a:SS_ACTIVE+10,x
    sta f:SS_WORK+10,x
    inx
    cpx #56
    bne @cp_h0
    rep #$20
    .a16
    lda #10
    sta z:SS_PTR
    lda #66
    sta z:SS_END
    sep #$20
    .a8
    jsr slots_crc16_work
    rep #$20
    .a16
    lda z:SS_CRC
    sta a:SS_ACTIVE+66
    ; Now SS_ACTIVE holds 1 valid Slot 0 (used = 10 + 58 = 68).
    ; Call slots_append_and_commit ONCE to append preserved Slot 1 and commit BOTH atomically!
    lda #68
    sta z:SS_USED
    lda #CURRENT_WRITER_VER
    sta z:SS_MVER
    lda #48
    sta z:SS_LEN
    lda #W_TMP_REC
    sta z:SS_SRC
    sep #$20
    .a8
    lda #1
    sta z:SS_COUNT
    lda #2                  ; ItemType::SongRecipe
    sta z:SS_TYPE
    jsr slots_append_and_commit
    bcs @ok_s1
    sec
    rts
@ok_s1:
    stz a:W_VER_MISMATCH
    clc
    rts
.endproc

; Recall Slot 0 (48 bytes at SS_ACTIVE+18) into W_PLAY_RECIPE and compute CRC-16.
.proc recall_slot0
    .a8
    .i16
    stz a:W_PLAY_OK
    lda z:SS_COUNT
    beq @ret
    lda a:W_VER_MISMATCH
    bne @ret ; refuse to play mismatched writer version!
    ldx #0
@cp:
    lda a:SS_ACTIVE+18,x
    sta a:W_PLAY_RECIPE,x
    sta f:SS_WORK,x
    inx
    cpx #48
    bne @cp
    rep #$20
    .a16
    stz z:SS_PTR
    lda #48
    sta z:SS_END
    sep #$20
    .a8
    jsr slots_crc16_work
    rep #$20
    .a16
    lda z:SS_CRC
    sta a:W_PLAY_CRC
    sep #$20
    .a8
    lda #1
    sta a:W_PLAY_OK
@ret:
    rts
.endproc

.proc sync_status
    .a8
    .i16
    lda z:SS_COUNT
    sta a:W_FAV_COUNT
    rep #$20
    .a16
    lda z:SS_GEN
    sta a:W_GEN
    lda z:SS_ACTIVE_PAGE
    cmp #$ffff
    beq @pg_none
    cmp #$1000
    beq @pg1
    sep #$20
    .a8
    stz a:W_ACTIVE_PG
    rts
@pg1:
    sep #$20
    .a8
    lda #1
    sta a:W_ACTIVE_PG
    rts
@pg_none:
    sep #$20
    .a8
    lda #$ff
    sta a:W_ACTIVE_PG
    rts
.endproc

.proc reset
    .a8
    .i8
    sei
    clc
    xce
    cld
    rep #$30
    .a16
    .i16
    ldx #$01ff
    txs
    lda #0
    tcd
    phk
    plb

    lda #CANARY_VAL
    sta a:W_CANARY
    ldx #0
@clr:
    stz a:$0200,x
    inx
    inx
    cpx #$0200
    bne @clr

    sep #$20
    .a8
    lda #$80
    sta INIDISP
    ppu_quiet
    stz NMITIMEN
    stz HDMAEN

    ; Cold-boot load existing two-copy T4S Slot v1 favorites from 8 KiB battery SRAM
    jsr slots_init
    lda z:SS_VALID_MASK
    beq @no_sram
    lda #1
    sta a:W_LOADED
    jsr check_loaded_versions
@no_sram:
    jsr sync_status

    ; Enable VBlank NMI + auto-joypad
    lda #$81
    sta NMITIMEN
    jsr wait_vblank
    ; Reset edge baseline so held buttons on frame 2 still register cleanly
    rep #$20
    .a16
    stz a:W_LAST_PAD
    sep #$20
    .a8

@loop:
    jsr wait_vblank

    ; A ($0080): Save Slot 0 (first press arms overwrite confirm if occupied; second press commits!)
    rep #$20
    .a16
    lda a:W_EDGE
    bit #$0080
    beq @chk_x
    sep #$20
    .a8
    lda z:SS_COUNT
    beq @save_s0_fresh
    ; Slot 0 already occupied -> require double-press confirmation!
    lda a:W_CONFIRM_ARMED
    bne @do_overwrite
    lda #1
    sta a:W_CONFIRM_ARMED
    sta a:W_DONE
    bra @loop
@do_overwrite:
    stz a:W_CONFIRM_ARMED
    rep #$20
    .a16
    lda #fav_recipe_c
    sta z:SS_SRC
    sep #$20
    .a8
    jsr overwrite_slot0_atomic
    bcc @ov_ok
    lda #1
    sta a:W_COMMIT_ERR
    bra @ov_end
@ov_ok:
    rep #$20
    .a16
    inc a:W_COMMITS
    sep #$20
    .a8
@ov_end:
    jsr sync_status
    lda #1
    sta a:W_DONE
    bra @loop

@save_s0_fresh:
    lda #2 ; SongRecipe
    sta z:SS_TYPE
    rep #$20
    .a16
    lda #CURRENT_WRITER_VER
    sta z:SS_MVER
    lda #48
    sta z:SS_LEN
    lda #fav_recipe_a
    sta z:SS_SRC
    sep #$20
    .a8
    jsr slots_append_and_commit
    bcs @s0_ok
    lda #1
    sta a:W_COMMIT_ERR
    bra @s0_end
@s0_ok:
    rep #$20
    .a16
    inc a:W_COMMITS
    sep #$20
    .a8
@s0_end:
    jsr sync_status
    lda #1
    sta a:W_DONE
    jmp @loop

@chk_x:
    .a16
    ; X ($0040): Append Favorite Recipe B into Slot 1 (if count < MAX_FAV_SLOTS)
    lda a:W_EDGE
    bit #$0040
    beq @chk_y
    sep #$20
    .a8
    lda z:SS_COUNT
    cmp #MAX_FAV_SLOTS
    bcs @x_done
    lda #2
    sta z:SS_TYPE
    rep #$20
    .a16
    lda #CURRENT_WRITER_VER
    sta z:SS_MVER
    lda #48
    sta z:SS_LEN
    lda #fav_recipe_b
    sta z:SS_SRC
    sep #$20
    .a8
    jsr slots_append_and_commit
    bcs @x_ok
    lda #1
    sta a:W_COMMIT_ERR
    bra @x_done
@x_ok:
    rep #$20
    .a16
    inc a:W_COMMITS
    sep #$20
    .a8
@x_done:
    jsr sync_status
    lda #1
    sta a:W_DONE
    jmp @loop

@chk_y:
    .a16
    ; Y ($4000): Recall Favorite Slot 0 for outdoor playback
    lda a:W_EDGE
    bit #$4000
    beq @idle
    sep #$20
    .a8
    jsr recall_slot0
    lda #1
    sta a:W_DONE
    jmp @loop

@idle:
    sep #$20
    .a8
    jmp @loop
.endproc

.include "save_slots.inc"

.byte "MEASURE-FAVS-RECIPES",0
fav_recipe_a: .res 48
fav_recipe_b: .res 48
fav_recipe_c: .res 48

.segment "HEADER"
    .byte "GOOD MEASURE FAVS    "
    .byte $20, $02, $05, $03, $01, $00, $00
    .word 0, 0

.segment "VECTORS"
    .word 0, 0, rti_stub, rti_stub, rti_stub, nmi_handler, 0, rti_stub
    .word 0, 0, rti_stub, 0, rti_stub, nmi_handler, reset, rti_stub
