; Pond wildlife simulation, encounter consequences and compact integer policy.
; Runs independently of optional text generation. The simulation owns safety
; cooldowns so fish never become permanently hidden.
.proc pond_tick
    .a16
    ; Wider 32-bit simulation clock separate from the 16-bit animation FRAME.
    inc a:SIM_LO
    bne :+
    inc a:SIM_HI
:
    inc a:BIRD_TIMER
    ; Track whether the player is rushing or encroaching on the reed kingfisher.
    lda a:DIVE
    beq :+
    rts
:
    lda a:BIRD_LOC
    and #255
    bne @check_auto
    ; Kingfisher is at the reeds (loc 0). Check for startled flight.
    lda a:BIRD_LOC
    xba
    and #255
    cmp #1
    beq @check_auto         ; Already calmed at the reeds; stays perched.
    lda a:ROUTE
    bne @check_auto
    lda a:STRIDE
    beq @check_auto
    ; Rushing with R held past x=96, or walking straight past x=134 without listening.
    lda a:LAST_PAD
    and #$0010
    beq @walk_encroach
    lda a:POS
    cmp #96
    bcc @check_auto
    bra @scare_bird
@walk_encroach:
    lda a:POS
    cmp #134
    bcc @check_auto
@scare_bird:
    jsr wildlife_scare
    rts
@check_auto:
    ; Autonomous pond rhythm when unattended or watching calmly.
    lda a:BIRD_TIMER
    cmp #360
    beq @auto_call
    cmp #660
    beq @auto_shadow
    cmp #960
    bcc @done
    ; Reset cycle, settle any scared state, and advance wildlife calmly.
    stz a:BIRD_TIMER
    lda a:BIRD_LOC
    xba
    and #255
    cmp #2
    bne @cycle_roost
    ; Settle back from shadow flight so fish and bird never stay permanently hidden.
    lda #$0301              ; loc=1 willow, mood=3 settled
    sta a:BIRD_LOC
    lda #$0306              ; clue=3 willow bubbles, cause=6 calm recovery
    sta a:BIRD_CAUSE
    jsr wildlife_policy_step
    rts
@cycle_roost:
    lda a:SIM_LO
    and #$0400
    bne @roost_willow
    lda #$0000              ; loc=0 reeds, mood=0 calling
    sta a:BIRD_LOC
    lda #$0104              ; clue=1 reed ripples, cause=4 autonomous call
    sta a:BIRD_CAUSE
    lda a:SIM_LO
    and #$0800
    bne :+
    lda #0
    jsr trigger_call
:
    jsr wildlife_policy_step
    rts
@roost_willow:
    lda #$0301              ; loc=1 willow, mood=3 settled
    sta a:BIRD_LOC
    lda #$0306              ; clue=3 willow bubbles, cause=6 roost shift
    sta a:BIRD_CAUSE
    jsr wildlife_policy_step
@done:
    rts
@auto_call:
    ; Only fire the opening distant call if the player has not already disturbed it.
    lda a:BIRD_CAUSE
    and #255
    bne @done
    lda #$0000              ; loc=0 reeds, mood=0 calling
    sta a:BIRD_LOC
    lda #$0104              ; clue=1 reed ripples, cause=4 autonomous call
    sta a:BIRD_CAUSE
    lda #0
    jsr trigger_call
    jsr wildlife_policy_step
    rts
@auto_shadow:
    ; Only let the autonomous shadow move the bird if it was not calmed/settled.
    lda a:BIRD_LOC
    xba
    and #255
    cmp #1
    beq @done
    cmp #3
    beq @done
    lda #$0201              ; loc=1 willow, mood=2 scared/moved by shadow
    sta a:BIRD_LOC
    lda #$0205              ; clue=2 bubble trail, cause=5 shadow flight
    sta a:BIRD_CAUSE
    lda #1
    jsr trigger_call
    jsr wildlife_policy_step
    rts
.endproc

; Startle the kingfisher from the reeds to the fallen willow, leaving a visible
; feather and bubble trail and sending the minnows under cover.
.proc wildlife_scare
    .a16
    lda #$0201              ; loc=1 willow, mood=2 scared
    sta a:BIRD_LOC
    lda #$0202              ; clue=2 reed feather trail, cause=2 scared rush
    sta a:BIRD_CAUSE
    ; Increment rushed counter in high byte of CALM_VISITS (capped at 15).
    lda a:CALM_VISITS
    xba
    and #255
    cmp #15
    bcs :+
    inc a
:
    xba
    and #$ff00
    sta a:ADDRESS
    lda a:CALM_VISITS
    and #255
    ora a:ADDRESS
    sta a:CALM_VISITS
    lda #2                  ; minnows seek cover immediately
    jsr set_fish_state
    lda #1                  ; startled descending call
    jsr trigger_call
    lda #7                  ; status 7: startled wings caption
    sta a:STATUS
    stz a:BIRD_TIMER
    jsr ui
    rts
.endproc

; Called from observe (A pressed). Updates encounter state for quiet approach or
; return-visit trail follow, and triggers the directional pond call.
.proc wildlife_observe
    .a16
    ; Check 1: Quiet approach to the reed kingfisher (upper bank, x=84..133).
    lda a:ROUTE
    bne @check_willow
    lda a:POS
    cmp #84
    bcc @check_willow
    cmp #134
    bcs @check_willow
    lda a:BIRD_LOC
    and #255
    bne @check_reed_clue
    ; Calmly spotted the kingfisher at the reeds!
    lda #$0100              ; loc=0 reeds, mood=1 seen calm
    sta a:BIRD_LOC
    lda #$0101              ; clue=1 reed ripples, cause=1 quiet approach
    sta a:BIRD_CAUSE
    jsr bump_calm_visits
    jsr wildlife_policy_step
    rts
@check_reed_clue:
    ; Bird already fled to the willow; listening at the reeds inspects its trail.
    lda a:BIRD_CAUSE
    and #$ff00
    cmp #$0200
    bne @check_willow
    jsr wildlife_policy_step
    rts
@check_willow:
    ; Check 2: Following the trail or returning calmly near the willow log (x >= 176).
    lda a:POS
    cmp #176
    bcc @policy_only
    lda a:BIRD_LOC
    and #255
    cmp #1
    bne @policy_only
    lda a:BIRD_LOC
    xba
    and #255
    cmp #2
    bne @policy_only
    ; Quietly settled the kingfisher at the willow! Record the shelter sketch.
    lda #$0301              ; loc=1 willow, mood=3 settled return
    sta a:BIRD_LOC
    lda #$0303              ; clue=3 willow shelter sketch, cause=3 quiet return
    sta a:BIRD_CAUSE
    jsr bump_calm_visits
    lda #3                  ; minnows returning / shelter found
    jsr set_fish_state
    rts
@policy_only:
    jsr wildlife_policy_step
    rts
.endproc

.proc bump_calm_visits
    .a16
    lda a:CALM_VISITS
    and #255
    cmp #15
    bcs @done
    inc a
    sta a:ADDRESS
    lda a:CALM_VISITS
    and #$ff00
    ora a:ADDRESS
    sta a:CALM_VISITS
@done:
    rts
.endproc

; Evaluate the 16-entry compact integer wildlife policy table with safety guard.
; State bits:
;   bit 0: near_shelter (POS >= 104)
;   bit 1: recent_footfalls (STRIDE != 0 or RUSH > CALM)
;   bit 2: recent_shadow (BIRD_LOC mood == 2 scared)
;   bit 3: prior_calm_memory (CALM > RUSH, masked off by policy table in control)
.proc wildlife_policy_step
    .a16
    ldx #0
    lda a:POS
    cmp #104
    bcc :+
    txa
    ora #1
    tax
:
    lda a:STRIDE
    bne @foot
    lda a:BIRD_CAUSE
    and #255
    cmp #2
    bne @chk_shadow
@foot:
    txa
    ora #2
    tax
@chk_shadow:
    lda a:BIRD_LOC
    xba
    and #255
    cmp #2
    bne @chk_mem
    txa
    ora #4
    tax
@chk_mem:
    ; Compare calm count (low byte) against rush count (high byte).
    lda a:CALM_VISITS
    xba
    and #255
    sta a:ADDRESS
    lda a:CALM_VISITS
    and #255
    cmp a:ADDRESS
    bcc @lookup
    beq @lookup
    txa
    ora #8
    tax
@lookup:
    lda wildlife_policy,x
    and #3
    ; Safety guard: fish never stay permanently hidden after an undisturbed tick.
    cmp #2
    bne @store_fish
    lda a:BIRD_LOC
    xba
    and #255
    cmp #2
    beq @store_fish
    lda #3                  ; Recover from cover to returning
@store_fish:
    jsr set_fish_state
    rts
.endproc

.proc set_fish_state
    .a16
    and #3
    sta a:ADDRESS
    lda a:FISH_STATE
    and #$ff00
    ora a:ADDRESS
    sta a:FISH_STATE
    rts
.endproc

; Trigger a two-note pond call without overlapping an active call.
; A = 0 for rising reed call, 1 for descending clover/alarm call.
.proc trigger_call
    .a16
    ldx a:CALL_LEFT
    bne @busy
    sep #$20
    .a8
    pha
    lda a:EPOCH
    beq @pop_done
    cmp a:$2140
    bne @pop_done
    lda #18
    sta a:CALL_LEFT
    stz a:CALL_LEFT+1
    pla
    sta a:CALL_ROUTE
    stz a:CALL_ROUTE+1
    inc a
    sta a:$2141
    jsr advance_epoch
    rep #$20
    .a16
    rts
@pop_done:
    pla
    rep #$20
    .a16
@busy:
    rts
.endproc

.proc advance_epoch
    .a8
    ; Zero means the driver never answered. A wrap skips it.
    lda a:EPOCH
    inc a
    bne :+
    inc a
:
    sta a:EPOCH
    sta a:$2140
    rts
.endproc

.byte "TURTLE-WILDLIFE-POLICY",0
wildlife_policy: .res 16
