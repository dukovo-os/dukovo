app-name = Comet
about = Break the comets before they reach the ground.
keys = Arrows or A and D to move, Space to fire, P to pause.

play-new-game = New game
play-pause = Pause
play-go-on = Go on
play-go-home = Home

waits = Your game waits, at { $score ->
        [one] { $score } point
       *[other] { $score } points
    }.
paused = Paused
game-over = Game over
points = You scored { $score ->
        [one] { $score } point
       *[other] { $score } points
    }.
best-score = Best score: { $score }

score = Score
best = Best
ships = Ships
stage = Stage { $stage }
sky = A night sky with comets falling, and your ship at the bottom. Stage { $stage }, { $score } points, { $ships ->
        [one] { $ships } ship
       *[other] { $ships } ships
    } left.

nothing-to-pause = No game is being played.
no-game = There is no game to go on with.
is-home = The home page is already shown.
