last_boat: .asciiz "THE LAST WALTZ"
    .asciiz "ONE SEAT BACK TO THE BALL"
    .asciiz "TWO MUSICIANS ON THE PIER"
    .asciiz "A   NELL AND HER BELLS"
    .asciiz "X   BO AND HIS DRUM"
    .asciiz " "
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
