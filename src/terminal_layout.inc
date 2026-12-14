; The editor and classifier share the selected profile.
TERMINAL_DECODE_MODE = $7e33e8

.ifdef WIDE_DRAFT
; Live editor with at least eleven compiled positions. The draft remains in
; the low WRAM mirror across edit/cancel. Token IDs live beyond the five
; inspector counters and before the scene work area at $7e3300.
DRAFT_CAP = 8
DRAFT_IDS = $7e3240
.assert $1f72+DRAFT_CAP <= $1f80, error, "draft overlaps embedding"
.assert DRAFT_IDS >= $7e321a && DRAFT_IDS+2*(DRAFT_CAP+2) <= $7e3300, error, "draft IDs overlap terminal state"
.endif

; Separate the editable eight cells from the exact bytes sent to BPE.
; 20-byte opening + 8-byte topic + BOS and the leading-space ID fit 32.
OPENING_MODE = $7e323e
INPUT_TEXT = $0602
INPUT_LIMIT = 28
.ifdef WIDE_DRAFT
.assert DRAFT_IDS+2*(INPUT_LIMIT+2) <= $7e3300, error, "expanded opening overlaps scene state"
.endif
