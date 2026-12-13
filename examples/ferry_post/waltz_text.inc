last_boat: .asciiz "THE LAST WALTZ"
    .asciiz "ONE SEAT BACK TO THE BALL"
    .asciiz "TWO MUSICIANS ON THE PIER"
    .asciiz "A   NELL AND HER BELLS"
    .asciiz "X   BO AND HIS DRUM"
    .asciiz "SELECT   MOON POST"
    .asciiz "STAMPS   .   .   ."
    .byte 0
nell: .asciiz "NELL RINGS A TINY BELL"
    .asciiz "MY GRAN IS AT THE BALL."
    .asciiz "SHE TAUGHT ME THIS TUNE."
    .asciiz "I STILL NEED BO FOR TIME."
    .asciiz "START   TAKE NELL"
    .asciiz "B       BACK TO THE PIER"
    .byte 0
bo: .asciiz "BO TAPS HIS SUITCASE"
    .asciiz "MY DRUM IS IN THE CASE."
    .asciiz "THE LATCH IS STUCK AGAIN."
    .asciiz "NELL SAYS IT SOUNDS BETTER."
    .asciiz "START   TAKE BO"
    .asciiz "B       BACK TO THE PIER"
    .byte 0
.macro call_to_pier heading
    .asciiz heading
    .asciiz "LET THE BALL COME TO US."
    .asciiz "ECHO OUR CALL FROM THE BOAT."
    .asciiz "A   HIGH       X   LOW"
    .asciiz "Y   HEAR THE CALL"
    .asciiz "B   PICK A PASSENGER"
    .byte 0
.endmacro
offer: call_to_pier "NELL LEADS THE CALL"
bo_leads: call_to_pier "BO LEADS THE CALL"
bell: .asciiz "LISTEN      A   HIGH"
    .asciiz "B   BACK TO THE PIER"
    .byte 0
drum: .asciiz "LISTEN      X   LOW"
    .asciiz "B   BACK TO THE PIER"
    .byte 0
echo: .asciiz "YOUR TURN"
    .asciiz "A   HIGH       X   LOW"
    .asciiz "B   BACK TO THE PIER"
    .byte 0
miss: .asciiz "A GULL ANSWERS INSTEAD."
    .asciiz "BO OFFERS IT A JOB."
    .asciiz "Y   HEAR THAT CALL AGAIN"
    .asciiz "B   BACK TO THE PIER"
    .byte 0
bells: .asciiz "NELL GETS THE SEAT"
    .asciiz "GRAN MISSES THE FIRST BEAT."
    .asciiz "THEN HER CANE HITS THE FLOOR"
    .asciiz "AND FIFTY FEET FOLLOW."
    .asciiz "START   ANOTHER CROSSING"
    .byte 0
suitcase: .asciiz "BO GETS THE SEAT"
    .asciiz "HALFWAY THROUGH THE WALTZ"
    .asciiz "THE LATCH SPRINGS OPEN."
    .asciiz "OUT ROLLS A SINGLE SOCK."
    .asciiz "THE CROWD DEMANDS AN ENCORE."
    .asciiz "START   ANOTHER CROSSING"
    .byte 0
dance: .asciiz "THE WHOLE PIER SWAYS"
    .asciiz "THE BALL COMES DOWN IN BOATS"
    .asciiz "LIT UP LIKE FIREFLIES."
    .asciiz "GRAN TAKES THE LAST SEAT."
    .asciiz "YOU GET THE FIRST DANCE."
    .asciiz "START   ANOTHER CROSSING"
    .byte 0
post_bag: .asciiz "MOON POST   EAST PIER"
    .asciiz "RAIN WASHED OFF THREE NAMES."
    .asciiz "A   SILVER WHISTLE"
    .asciiz "X   FEATHERED HAT"
    .asciiz "Y   TIN DRUM"
    .asciiz " "
    .asciiz "B   BACK TO THE BALL"
    .byte 0
.macro recipients
    .asciiz "A   CAT   X   SEAL   Y  GULL"
    .asciiz "B   BACK TO THE BAG"
    .byte 0
.endmacro
whistle: .asciiz "THE SILVER WHISTLE"
    .asciiz "TO THE ONE WHO CLAPS"
    .asciiz "WITH TWO WET MITTENS."
    .asciiz "HE NEVER TAKES THEM OFF."
    recipients
hat: .asciiz "THE FEATHERED HAT"
    .asciiz "TO THE CHIP THIEF."
    .asciiz "I SEWED A STRAP ON IT."
    .asciiz "NO MORE LOSING IT IN FLIGHT."
    recipients
tin: .asciiz "THE TIN DRUM"
    .asciiz "TO THE ONE WITH SOFT FEET."
    .asciiz "WE NEED TO HEAR YOU COMING."
    .asciiz "SIGNED   THE MICE"
    recipients
cat_no: .asciiz "THE CAT TAKES THE BOX."
    .asciiz "JUST THE BOX."
    .asciiz "B   TRY THE ADDRESS AGAIN"
    .byte 0
seal_no: .asciiz "THE SEAL READS THE LABEL."
    .asciiz "HE SHAKES HIS HEAD."
    .asciiz "AND MOST OF THE SEA."
    .asciiz "B   TRY THE ADDRESS AGAIN"
    .byte 0
gull_no: .asciiz "THE GULL SIGNS FOR IT."
    .asciiz "YOU NOTICE HE HAS SIGNED"
    .asciiz "FOR ALL THE PARCELS."
    .asciiz "B   TRY THE ADDRESS AGAIN"
    .byte 0
knock: .asciiz "A LOCK WITH TWO BELLS"
    .asciiz "Y   HEAR THE THREE NOTES"
    .asciiz "ECHO THEM TO OPEN THE BOX."
    .asciiz "A   HIGH       X   LOW"
    .asciiz " "
    .asciiz "B   CHECK THE ADDRESS"
    .byte 0
wrong_call: .asciiz "THE LOCK SNEEZES."
    .asciiz "Y   LISTEN AGAIN"
    .asciiz "B   TRY WITHOUT A HINT"
    .byte 0
.macro signed_for
    .asciiz "B   BACK TO THE BAG"
    .byte 0
.endmacro
seal_yes: .asciiz "SIGNED WITH A WET FLIPPER"
    .asciiz "ONE LONG WHISTLE."
    .asciiz "EVERY BOAT IN THE HARBOR"
    .asciiz "BACKS UP SIX INCHES."
    signed_for
gull_yes: .asciiz "SIGNED WITH A CHIP"
    .asciiz "THE GULL TIPS HIS NEW HAT."
    .asciiz "UNDER IT IS A SMALLER HAT."
    signed_for
cat_yes: .asciiz "SIGNED WITH A PAW"
    .asciiz "THREE TAPS FROM INSIDE."
    .asciiz "THE CAT OPENS THE DRUM."
    .asciiz "THE MICE HAVE A REQUEST."
    signed_for
moon_show: .asciiz "THE MIDNIGHT MATINEE"
    .asciiz "THE GULL PASSES THE HAT."
    .asciiz "THE SEAL BLOWS THE WHISTLE."
    .asciiz "THE CAT PLAYS THE DRUM."
    .asciiz "AND SIX MICE IN TINY SHOES"
    .asciiz "TAP DANCE ON THE LID."
    .asciiz "Y   REPLAY   B   MAIL BAG"
    .byte 0
post_high: .asciiz "HIGH   A"
    .asciiz "B   STOP LISTENING"
    .byte 0
post_low: .asciiz "LOW    X"
    .asciiz "B   STOP LISTENING"
    .byte 0
post_gap: .asciiz " "
    .asciiz "B   STOP LISTENING"
    .byte 0
