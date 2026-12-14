; Shared 2 KiB creative cartridges. Before allowing a write, look for
; another game's committed v1 marker on either page. Do not require a
; good CRC: even a damaged foreign page belongs to the other cartridge.
; The caller supplies OWNER_TAG. A and X are 16 bit. Carry set means
; read-only. The tag and version are adjacent little-endian bytes.
.proc foreign_battery
    .a16
    .i16
    ldx #1024
@page:
    lda f:$700000,x
.if ::OWNER_TAG <> $a7
    cmp #$01a7
    beq @locked
.endif
.if ::OWNER_TAG <> $d5
    cmp #$01d5
    beq @locked
.endif
.if ::OWNER_TAG <> $d6
    cmp #$01d6
    beq @locked
.endif
    cpx #0
    beq @safe
    ldx #0
    bra @page
@safe:
    clc
    rts
@locked:
    sec
    rts
.endproc
