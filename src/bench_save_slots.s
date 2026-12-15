; Unified versioned save-slot cartridge diagnostic (T4S Slot v1, #82).
; 32 KiB SlowROM LoROM ($20) with 8 KiB battery SRAM ($02, $03 = two 4 KiB journal pages).
; Exercises native 65816 journal load, append, page alternation, rollover, and
; torn-write recovery across PictureRecipe, SongRecipe, TextTokens, and IdeaPitch.
; Mode-7 safe: zero writes to $211B-$2120 or $4202/$4203.

.p816
.smart
.include "hw.inc"
.include "ppu_init.inc"

RDNMI        = $4210
HVBJOY       = $4212
JOY1L        = $4218

; Status block at $0200..$021F (clear of direct page $00..$7F).
W_DONE       = $0200    ; u8 : 1 when command finished
W_LOADED     = $0201    ; u8 : 1 if a valid SRAM page loaded on boot
W_ACTIVE_PG  = $0202    ; u8 : 0 = page 0, 1 = page 1, $FF = none
W_GEN        = $0204    ; u16: active generation after command
W_COUNT      = $0206    ; u8 : active slot count after command
W_USED       = $0208    ; u16: active used_bytes after command
W_VALID_MASK = $020a    ; u8 : valid pages bitmask at boot (bit0=p0, bit1=p1)
W_COMMITS    = $020c    ; u16: commits performed this boot
W_COMMIT_ERR = $020e    ; u8 : 0 ok, 1 commit error
W_BOOT_GEN   = $0210    ; u16: generation loaded on boot
W_BOOT_COUNT = $0212    ; u8 : slot count loaded on boot
W_BOOT_USED  = $0214    ; u16: used_bytes loaded on boot
W_NMI_CNT    = $0216    ; u16: VBlank NMI counter
W_PAD        = $0218    ; u16: latched JOY1 word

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
@joy_busy:
    lda HVBJOY
    and #$01
    bne @joy_busy
    rts
.endproc

; Append fixture slot specified by (A=type, X=ptr, Y=len, SS_MVER set).
.proc do_append
    .a8
    .i16
    sta z:SS_TYPE
    stx z:SS_SRC
    sty z:SS_LEN
    jsr slots_append_and_commit
    bcc @err
    rep #$20
    .a16
    inc a:W_COMMITS
    sep #$20
    .a8
    rts
@err:
    lda #1
    sta a:W_COMMIT_ERR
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
    sep #$20
    .a8

    lda #$80
    sta INIDISP
    ppu_quiet
    stz NMITIMEN
    stz HDMAEN

    ; Clear status block $0200..$021F.
    ldx #0
@clr_st:
    stz a:W_DONE,x
    inx
    cpx #$20
    bne @clr_st

    ; Load existing two-copy SRAM journal on cold boot.
    jsr slots_init

    ; Snapshot boot state before any pad command.
    lda z:SS_VALID_MASK
    sta a:W_VALID_MASK
    lda z:SS_COUNT
    sta a:W_BOOT_COUNT
    rep #$20
    .a16
    lda z:SS_GEN
    sta a:W_BOOT_GEN
    lda z:SS_USED
    sta a:W_BOOT_USED
    lda z:SS_ACTIVE_PAGE
    cmp #$ffff
    sep #$20
    .a8
    beq @no_boot_page
    lda #1
    sta a:W_LOADED
@no_boot_page:

    ; Enable NMI + auto-joypad and wait 3 frames so JOY1 latches cleanly.
    lda #$0f
    sta INIDISP
    lda #$81
    sta NMITIMEN
    cli
    jsr wait_vblank
    jsr wait_vblank
    jsr wait_vblank

    ; Latch JOY1 (16-bit LE: A=$0080, X=$0040, B=$8000).
    rep #$20
    .a16
    lda JOY1L
    sta a:W_PAD
    sep #$20
    .a8

    ; Dispatch command from pad:
    ;   A ($0080): append PictureRecipe slot 1 ("A LIGHTHOUSE AT DUSK", model_ver=1)
    ;   B ($8000): append SongRecipe + TextTokens + IdeaPitch (3 alternating commits)
    ;   X ($0040): append legacy PictureRecipe ("A SAILBOAT UNDER THE MOON", model_ver=0)
    ;   0        : read-only boot verification
    lda a:W_PAD
    and #$80
    beq @check_b
    rep #$20
    .a16
    lda #1
    sta z:SS_MVER
    sep #$20
    .a8
    lda #1
    ldx #fix_picture_1
    ldy #(fix_picture_1_end - fix_picture_1)
    jsr do_append
    jmp @publish

@check_b:
    lda a:W_PAD+1
    and #$80
    beq @check_x
    rep #$20
    .a16
    lda #1
    sta z:SS_MVER
    sep #$20
    .a8
    lda #2
    ldx #fix_song_2
    ldy #(fix_song_2_end - fix_song_2)
    jsr do_append
    lda #3
    ldx #fix_text_3
    ldy #(fix_text_3_end - fix_text_3)
    jsr do_append
    lda #4
    ldx #fix_pitch_4
    ldy #(fix_pitch_4_end - fix_pitch_4)
    jsr do_append
    jmp @publish

@check_x:
    lda a:W_PAD
    and #$40
    beq @publish
    rep #$20
    .a16
    lda #0
    sta z:SS_MVER
    sep #$20
    .a8
    lda #1
    ldx #fix_picture_legacy
    ldy #(fix_picture_legacy_end - fix_picture_legacy)
    jsr do_append

@publish:
    lda z:SS_COUNT
    sta a:W_COUNT
    rep #$20
    .a16
    lda z:SS_GEN
    sta a:W_GEN
    lda z:SS_USED
    sta a:W_USED
    lda z:SS_ACTIVE_PAGE
    cmp #$ffff
    beq @pg_none
    cmp #0
    beq @pg_zero
    sep #$20
    .a8
    lda #1
    bra @store_pg
@pg_zero:
    sep #$20
    .a8
    lda #0
    bra @store_pg
@pg_none:
    sep #$20
    .a8
    lda #$ff
@store_pg:
    sta a:W_ACTIVE_PG
    lda #1
    sta a:W_DONE

@idle:
    wai
    bra @idle
.endproc

.include "save_slots.inc"

; --- Diagnostic marker & deterministic fixture payloads ---
marker_str:
    .byte "TOKENS4SNES-SAVE-SLOTS",0

; Slot 1: PictureRecipe for Scene Composer caption 0 ("A LIGHTHOUSE AT DUSK")
; Format: caption_len(1), caption, seed(u16), kit(1), flags(1: bit0=gallery, bits1..2=time),
;         n_items(1), (concept,count)*n, n_rels(1), (a,rel,b)*n, n_srels(1), (obj,rel)*n, frames(u16)
fix_picture_1:
    .byte 20
    .byte "A LIGHTHOUSE AT DUSK"
    .word $5a22         ; composer_ref::seed(0)
    .byte 0             ; kit = COAST
    .byte (1 << 1)      ; gallery=0, time=1 (DUSK)
    .byte 1             ; 1 item
    .byte 0, 1          ; K_LIGHTHOUSE, count=1
    .byte 0             ; 0 binary rels
    .byte 0             ; 0 setting rels
    .word 0             ; frames = 0
fix_picture_1_end:

; Slot 2: SongRecipe ("PULSE DECK GROOVE", 120 BPM, electric piano preset 4, swing 1, 8 notes)
; Format: title_len(1), title, bpm(u16), preset(1), swing(1), n_notes(1), (midi,dur16,vel)*n
fix_song_2:
    .byte 17
    .byte "PULSE DECK GROOVE"
    .word 120
    .byte 4             ; GM Electric Piano 1
    .byte 1             ; light swing
    .byte 8             ; 8 notes
    .byte 60, 2, 96     ; C4
    .byte 64, 2, 88     ; E4
    .byte 67, 2, 92     ; G4
    .byte 72, 2, 100    ; C5
    .byte 71, 2, 90     ; B4
    .byte 67, 2, 84     ; G4
    .byte 64, 2, 86     ; E4
    .byte 60, 4, 96     ; C4 hold
fix_song_2_end:

; Slot 3: TextTokens (vocab_id=0 ASCII tokens, 16 tokens + preview "HARBOR BEACON ON")
; Format: vocab_id(1), n_tokens(1), tokens(u16 LE)*n, preview_len(1), preview
fix_text_3:
    .byte 0             ; vocab_id = 0 (ASCII token IDs)
    .byte 16
    .word 'H','A','R','B','O','R',' ','B','E','A','C','O','N',' ','O','N'
    .byte 16
    .byte "HARBOR BEACON ON"
fix_text_3_end:

; Slot 4: IdeaPitch (Idea Machine #69: genre, hook, twist, seed)
; Format: genre_len(1), genre, hook_len(1), hook, twist_len(1), twist, seed(u16)
fix_pitch_4:
    .byte 14
    .byte "HARBOR MYSTERY"
    .byte 24
    .byte "A LAMP READS OLD LETTERS"
    .byte 22
    .byte "THE TIDE HIDES THE KEY"
    .word $1994
fix_pitch_4_end:

; Slot 5: Legacy model_version=0 PictureRecipe ("A SAILBOAT UNDER THE MOON")
fix_picture_legacy:
    .byte 25
    .byte "A SAILBOAT UNDER THE MOON"
    .word $5c80         ; composer_ref::seed(6) = 0x5a22 + 606
    .byte 0             ; kit = COAST
    .byte (2 << 1)      ; gallery=0, time=2 (NIGHT)
    .byte 2             ; 2 items
    .byte 4, 1          ; K_SAILBOAT, count=1
    .byte 6, 1          ; K_MOON, count=1
    .byte 1             ; 1 binary rel
    .byte 0, 4, 1       ; sailboat R_UNDER moon
    .byte 0             ; 0 setting rels
    .word 0
fix_picture_legacy_end:

.segment "SAVE_LAYOUT"
    .byte "T4SR", 1, 9
    .faraddr T4SS_SRAM_BASE
    .word T4SS_PAGE_BYTES, T4SS_PAGE_BYTES
    .byte 2

.segment "HEADER"
    .byte "T4S SAVE SLOTS V1    "
    .byte $20, $02, $05, $03, $01, $00, $00
    .word 0, 0

.segment "VECTORS"
    .word 0, 0, rti_stub, rti_stub, rti_stub, nmi_handler, 0, rti_stub
    .word 0, 0, rti_stub, 0, rti_stub, nmi_handler, reset, rti_stub
