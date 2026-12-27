# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

app-name = Zenith Zappers
motto = Twenty stages. Twenty constellations. One sky of your own.
none = –
yes = Yes

## The ways to play, and their choices

speed-relaxed = Relaxed
speed-normal = Normal
speed-fast = Fast
choice-stages = Stages · { $speed }
choice-endless = Endless · { $speed }
choice-one = { $stage } · { $speed }
start-last-boss = After the last boss beaten
start-first-star = The first star
start-endless = Endless

## Home

speed = Speed
best-at = Best, { $speed }
no-games-yet = None yet.
your-sky = Your sky
some-of = { $count } of { $of }
in-gold = { $count } in gold: cleared without losing a ship
in-gold-none = A stage cleared without losing a ship stands in gold.
endless = Endless
endless-after = after stage 20
endless-about = The stages come round again, harder each time.
was-closed = You closed the window in the middle of a game. It is just as you left it.
sky = Your sky
figure-label = { $number } { $name }
figure-said = { $stage }. { $state }
figure-gold = In your sky, in gold.
figure-joined = In your sky.
figure-reached = Not cleared yet.
figure-not-reached = Not reached yet.
figure-best = { $state } Best alone: { $points }.
figure-picture = The stage’s figure

## Stages, bosses and powers

stage-number = Stage { $number }
stage-named = Stage { $number } · { $name }
stage-round = Round { $round } · Stage { $number } · { $name }
stage-short = { $number } · { $name }
stage-short-round = Round { $round } · { $number } · { $name }
stage-number-round = Round { $round } · Stage { $number }
boss-lantern = Put out both pods, then the lamp.
boss-loom = Hit the shuttle as it runs from side to side.
boss-orrery = Its heart opens as the rings line up.
boss-zenith = Break both wings, then the bar, then the core.
power-twin = Twin shots
power-fan = Fan of shots
power-rapid = Quick shots
power-shield = Shield
power-life = Another ship

## The strip over the field

score = Score
best = Best
game-menu = Game
pause = Pause
ship = A ship
times = × { $count }
ships = { $ships ->
    [0] No ship left
    [one] 1 ship
   *[other] { $ships } ships
}
parts-left = { $left } of { $of } parts left

## Beside the field

stars-lit = { $lit } of { $of } stars lit
with-help = With help
with-you = With you
zap = Zap
zap-fills = Fills as you hit.
zap-ready = Ready.
zap-ready-key = Ready. Press { $key }.
zap-filled = The Zap is { $percent }% full

## The field

field-drones = { $stage }. The field. { $ships ->
    [one] 1 ship
   *[other] { $ships } ships
}, { $drones ->
    [one] 1 drone
   *[other] { $drones } drones
} left.
field-boss = { $stage }. The field. { $ships ->
    [one] 1 ship
   *[other] { $ships } ships
}, { $parts ->
    [one] 1 part of the boss
   *[other] { $parts } parts of the boss
} left.
points-won = +{ $points }
points-zapped = { $drones ->
    [one] 1 drone, +{ $points }
   *[other] { $drones } drones, +{ $points }
}

## What lies over the field

first-start = Move with the mouse or the arrows. Hold the left button or Space to fire.
slow = Fewer effects from here on
slow-about = Pictures came late on this computer. Your choice in Preferences stays as it is.
help-ask = Three quick ones. Want some help?
help-ask-detail = A slower sky or more ships are in Help with playing. This is asked only once.
paused = Paused
paused-at = { $stage }. { $points ->
    [one] 1 point
   *[other] { $points } points
}.
joins = { $name } joins your sky
joins-in-gold = { $name } joins your sky, in gold
accuracy = Accuracy, { $percent }%
no-ship-lost = No ship lost
game-over = Game over
best-game = A best game
again-from = Play again starts at stage { $stage }, after the last boss you beat.
best-before = Your best until now
stage = Stage
time = Time
time-taken = { $minutes ->
    [0] { $seconds } s
   *[other] { $minutes } min { $seconds } s
}
long-time = { $hours ->
    [0] { $minutes } min
   *[other] { $hours }:{ $minutes } h
}
helped-about = Played with help, so it is not among the best scores.
go-on-after = Go on
not-kept = Your games can’t be kept
not-kept-about = { $why } What you play is gone when you close the window.
elsewhere = This game goes on in another window
elsewhere-about = You left Zenith Zappers open in another window. A game is only in one place at a time.
elsewhere-asked = Asking for the game…
replace-ask = Leave the game under way?
replace-keep = Go on with it
replace-ask-detail = It is in { $stage }, with { $points ->
    [one] 1 point
   *[other] { $points } points
} and { $minutes ->
    [one] 1 minute
   *[other] { $minutes } minutes
}. A new game takes its place.
game-under-way = A game of more than a minute is under way. Use replace-game to give it up.
nothing-to-pause = No game is going.
no-game = No game is under way.
no-notice = There is no notice.
is-home = This is the home page.

## What the reader says as a game goes on

say-ship-lost = { $left ->
    [0] A ship is lost. It was the last.
    [one] A ship is lost. 1 is left.
   *[other] A ship is lost. { $left } are left.
}
say-zap-ready = The Zap is ready.
say-over = { $points ->
    [one] Game over. 1 point.
   *[other] Game over. { $points } points.
}
say-points = { $points ->
    [one] 1 point.
   *[other] { $points } points.
}

## Damaged files

aside-results = Your statistics could not be read
aside-game = Your game under way could not be read
aside-file = The file is damaged. It was put aside as “{ $file }”.
aside-yesterday = The file is damaged. It was put aside as “{ $file }”, and yesterday’s copy is in use.

## Statistics

statistics-window = Statistics – { app-name }
kind-all = All games
kind-stages = Stages
kind-sky = Your sky
kind-endless = Endless
count-games = { $count ->
    [one] game played
   *[other] games played
}
count-stages = { $count ->
    [one] stage cleared
   *[other] stages cleared
}
count-best = best score
count-time = played in all
count-figures = figures joined up
count-gold = in gold
last-games = { $games ->
    [one] The last game
   *[other] The last { $games } games
}
last-games-about = The scores of the last { $games } games. The highest is { $most }, the newest { $newest }.
helped-games = { $games ->
    [one] 1 more game was played with help and is not counted here.
   *[other] { $games } more games were played with help and are not counted here.
}
earlier-best = Best in the earlier version: { $points }
no-games = No game has ended yet.
place = Place
day = Day
gold = In gold
best-alone = Best alone
copied = The numbers are on the clipboard.

## Preferences

settings-window = Preferences – { app-name }
section-playing = Playing
section-look = Look
section-keys = Keys
section-help = Help with playing
speed-about = The speed is that of the next game, and each has its own best scores.
effects-as-computer = As the computer
effects-full = Full
effects-calm = Calm
effects-about = Calm leaves out what drifts, glows and flies apart. Everything that can hit you still shows.
few-frames-about = For a computer that has a lot to do. The game goes just as fast.
action-left = Left
action-right = Right
action-up = Up
action-down = Down
action-slowly = Slowly, while held
action-fire = Fire
action-zap = Zap
action-pause = Pause
keys-first = First
keys-second = Second
key-first-of = { $action }, first key
key-second-of = { $action }, second key
keys-about = Keys are kept by their place on the keyboard and shown by what is printed on yours.
hold-to-fire-about = Off: one press starts firing, the next stops it.
help-about = For anybody who wants an easier sky. Games with help are counted by themselves, and never among the best scores.
fire-by-itself-about = The ship fires whenever something is ahead.
nothing-hits-about = For learning a stage. The points are not kept.
outlines-about = A white edge round every shot and diving drone.
percent = { $percent }%

## How to play

learn-title = How to play
learn-window = How to play – { app-name }
# The first words of each sentence are bold.
learn-move-first = Move
learn-move = { learn-move-first } with the mouse or the arrows. Hold the left button or Space to fire. Only the bright core can be hit.
learn-dive-first = Drones that dive
learn-dive = { learn-dive-first } are worth twice as much, and fill the Zap.
learn-catch-first = Catch what falls.
learn-catch = { learn-catch-first } It helps for a while.
learn-clear-first = Clear all of them
learn-clear = { learn-clear-first } and the stars join up in your sky.
drone = A drone
capsule = A capsule

## Commands

zappers-new-game = New game
zappers-replace-game = New game
    .title = Give up the game under way and start a new one
    .card = { $value ->
        [none] Zenith Zappers gives up the game under way and starts a new one after the last boss beaten.
       *[other] Zenith Zappers gives up the game under way and starts a new one. Where it starts: { $value }
    }
zappers-replace = New game
zappers-play-stage = Play stage { $value }
    .title = Play one stage by itself
zappers-start-at = New game · Stage { $stage }
    .title = New game after the last boss beaten
zappers-start-from-the-first = Start from the first star
zappers-play-endless = Play Endless
zappers-pause = Pause
zappers-pause-or-go-on = Pause or go on
zappers-back = Pause, then home
zappers-resume = Show the game under way
zappers-go-home = Home
zappers-go-on = Go on
zappers-go-on-in = Go on · Stage { $stage }
    .title = Go on with the game under way
zappers-play-again = Play again
zappers-start-again = Start again
zappers-onward = Press the page’s main button
zappers-show-statistics = Statistics…
zappers-how-to-play = How to play
zappers-show-preferences = Preferences…
zappers-show-help = Show me
zappers-no-help = No, thanks
zappers-zap = Zap
zappers-bring-it-here = Bring it here
zappers-understood = Go on after the notice
zappers-query-status = How the game under way stands

preferences-speed = Speed
preferences-set-choices = Set the choices for the next game
preferences-effects = Effects
preferences-outlines = Outline what is dangerous
preferences-few-frames = Fewer pictures a second
preferences-mouse-speed = Mouse speed
preferences-hold-to-fire = Hold to fire
preferences-first-keys = Put the first keys back
preferences-game-speed = Game speed
preferences-ships = Ships at the start
preferences-fire-by-itself = Fire by itself
preferences-nothing-hits = Nothing can hit me

book-bring-it-here = Bring it here
book-start-over = Start over…
    .title = Empty all statistics of Zenith Zappers
    .confirm = Start the statistics over? The figures in your sky, the best scores and the counts go.
    .card = Zenith Zappers empties its statistics: the figures in the sky, the best scores and the counts.
book-holds-figures = Figures in your sky
book-holds-games = Games played
book-query-statistics = The best score of each way to play

settings-show = Page
statistics-results = Results
statistics-show = Page
statistics-speed = Speed
statistics-copy-as-text = Copy as text
