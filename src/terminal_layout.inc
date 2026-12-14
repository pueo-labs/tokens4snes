; The editor and classifier share the selected profile.
TERMINAL_DECODE_MODE = $7e33e8

.ifdef CHAT_V1
.ifndef WIDE_DRAFT
.error "CHAT_V1 requires WIDE_DRAFT"
.endif
CHAT_STOP       = $7e33ea
CHAT_TILE_LIMIT = $7e33ec
CHAT_DRAFT      = $7e3290
.endif

.ifdef WIDE_DRAFT
; Live editor with at least eleven compiled positions. Chat saves its draft
; after the IDs, the story terminal uses low WRAM. IDs live beyond the five
; inspector counters and before the scene work area at $7e3300.
DRAFT_IDS = $7e3240
.assert DRAFT_IDS >= $7e321a, error, "draft IDs overlap inspector counters"
; Only the chat builder supplies a different cap. Keep each constant
; single-valued so the source audit can prove the bounds in both builds.
.ifndef CHAT_DRAFT_CAP
CHAT_DRAFT_CAP = 8
.endif
DRAFT_CAP = CHAT_DRAFT_CAP
.ifdef CHAT_V1
.assert DRAFT_CAP >= 8 && DRAFT_CAP <= 30, error, "chat draft capacity is 8 to 30"
; User: + trailing LF, BOS and the tokenizer's leading-space token.
DRAFT_TOK_CAP = DRAFT_CAP+7+2
.assert DRAFT_IDS+2*DRAFT_TOK_CAP <= CHAT_DRAFT, error, "chat draft overlaps IDs"
.assert CHAT_DRAFT+DRAFT_CAP+1 <= $7e3300, error, "chat draft guard overlaps scene state"
.else
.assert DRAFT_CAP = 8, error, "the story editor uses eight cells"
.assert DRAFT_IDS+2*(DRAFT_CAP+2) <= $7e3300, error, "draft IDs overlap terminal state"
.assert $1f72+DRAFT_CAP <= $1f80, error, "draft overlaps embedding"
.endif
.endif

; Separate the editable eight cells from the exact bytes sent to BPE.
; 20-byte opening + 8-byte topic + BOS and the leading-space ID fit 32.
OPENING_MODE = $7e323e
INPUT_TEXT = $0602
INPUT_LIMIT = 28
.ifdef WIDE_DRAFT
.assert DRAFT_IDS+2*(INPUT_LIMIT+2) <= $7e3300, error, "expanded opening overlaps scene state"
.endif
