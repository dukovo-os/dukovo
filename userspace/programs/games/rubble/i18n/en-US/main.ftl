# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

app-name = Rubble Rebound
motto = Find what holds the wall up.
none = –

speed-relaxed = Relaxed
speed-normal = Normal
speed-fast = Fast

place-quarry = Quarry
place-old-town = Old Town
place-glassworks = Glassworks
place-summit = Summit

material-clay = Clay
material-sandstone = Sandstone
material-stone = Stone
material-mossy-stone = Mossy stone
material-glass = Glass
material-iron = Iron

power-wide = Wide
power-easy = Easy
power-triple = Triple
power-catch = Catch
power-life = Life

## The places and the bricks

quarry-about = Loose walls fall
old-town-about = Stone cracks first, then breaks
glassworks-about = The ball goes through glass
summit-about = Iron holds, and never breaks
clay-about = One hit
sandstone-about = One hit, often hides a capsule
stone-about = Two hits; cracks at the first
mossy-stone-about = Two hits; holds a capsule for sure
glass-about = Breaks, and the ball flies on
iron-about = Never breaks; holds what it touches

## Home

mode-journey = The journey
mode-walls = Your walls
level-of = Level { $level } of { $of }
level-named = Level { $level } · { $name }
not-reached = Not reached
reached = Reached
play-level = Play level { $level }
play-this-wall = Play this wall
three-lives = Three lives.
three-lives-journey = Three lives. A level reached stays open.
was-closed = You closed the window in the middle of a game. It is just as you left it.
waits-here = Your game waits just as you left it.
go-on-in = Go on · Level { $level } · { $points ->
    [one] 1 point
   *[other] { $points } points
}
go-on-with = Go on · { $name } · { $points ->
    [one] 1 point
   *[other] { $points } points
}
best-at = Best, { $speed }
best-on-level = Best on level { $level }
best-on-wall = Best on this wall
bricks-in-one-fall = { $bricks ->
    [one] 1 brick in one fall
   *[other] { $bricks } bricks in one fall
}
earlier = Earlier version
no-games-yet = None yet.

## Your walls

walls-count = { $count ->
    [0] No walls yet
    [one] 1 wall
   *[other] { $count } walls
}
no-walls = No walls yet
no-walls-about = Build one, or open a wall that somebody gave you.
drop-here = Drop a .rubble file here
or-open = or open one…
shelf-full = There are { $most } walls, which is all there is room for. Take one out first.
no-such-wall = There is no wall of this ID.
is-built = This wall is being built right now. It can be changed once that is done.
no-wall-chosen = No wall is chosen.
wall-is-faulty = Not finished yet
wall-is-cleared = Cleared · { $points }
wall-has-best = Best { $points }
wall-made-by = Made by { $maker }
wall-not-played = Not played
wall-words = { $name }, { $place }. { $about }.
first-name = My wall
copy-of = { $name } (copy)
wall-saved = The wall is saved as a file.
wall-not-saved = The wall could not be saved. { $why }
walls-taken = { $count ->
    [one] The wall is among yours.
   *[other] { $count } walls are among yours.
}
files-wait = What you opened is added once your game is here.
broken-files = { $more ->
    [0] “{ $file }.rubble” in the folder of your walls can’t be read. { $why }
   *[other] “{ $file }.rubble” and { $more } more in the folder of your walls can’t be read. { $why }
}
trouble = This wall can’t be opened
trouble-wrong = “{ $file }”, line { $line }: { $why } Nothing was changed.
trouble-too-large = “{ $file }” has more than { $most } KiB, and a wall never has. Nothing was changed.
trouble-unread = “{ $file }” can’t be read. { $why }
trouble-full = There is no room for “{ $file }”. You have { $most } walls, which is all there is room for.
close = Close

wrong-in-line = Line { $line }: { $why }
wrong-too-large = The file has more than { $most } KiB, and a wall never has.
wrong-not-text = This is not text.
wrong-not-a-wall = A wall begins with “rubble 1”, and this file does not.
wrong-version = This wall is from a later version of the game.
wrong-name = Here stands “name: ” and a name of up to 40 letters.
wrong-place = Here stands “place: ” and Quarry, Old Town, Glassworks or Summit.
wrong-not-empty = This line is empty in a wall.
wrong-row-length = { $letters ->
    [one] A row has { $wanted } letters, and this one has 1.
   *[other] A row has { $wanted } letters, and this one has { $letters }.
}
wrong-letter = No brick has the letter in column { $column }. There are c, s, t, m, g, i, and a dot for no brick.
wrong-too-many-rows = The wall has { $rows } rows, and a wall has { $most } at most.

## Building

builder-window = { $name }.rubble – { app-name }
builder-field = The wall “{ $name }”. The arrows go from place to place, Space lays a brick, and Delete takes it away.
wall = Wall
wall-name = Name
name-the-wall = Name the wall
needs-name = A wall needs a name.
material = Material
place-behind = Place
pick-and-draw = Pick a material and draw.
wall-stands = { $bricks ->
    [one] 1 brick, and it holds.
   *[other] { $bricks } bricks, and all of them hold.
}
fault-loose = { $bricks ->
    [one] 1 brick holds on to nothing
   *[other] { $bricks } bricks hold on to nothing
}
fault-loose-about = They would fall before the game starts.
fault-out-of-reach = { $bricks ->
    [one] No ball gets to 1 brick
   *[other] No ball gets to { $bricks } bricks
}
fault-out-of-reach-about = Iron is all around them.
fault-nothing-to-break = There is no brick to break
fault-nothing-to-break-about = Iron alone makes no game.
more-faults = and { $count } more
fault-at = { $fault }: { $places }.
places-named = { $more ->
    [0] { $places }
   *[other] { $places } and { $more } more
}
line-and-column = line { $line }, column { $column }
row-and-column = row { $row }, column { $column }
row = Row { $row }
cell = { $brick }, column { $column }
no-brick = No brick
nothing-to-undo = Nothing was changed yet.
nothing-to-redo = Nothing was undone.
nothing-wrong = Nothing is wrong with the wall.

## The strip over the field

score = Score
game-menu = Game
pause = Pause
go-on = Go on
key-p = P
key-f5 = F5
times = ×{ $count }
lives = { $lives ->
    [one] 1 life
   *[other] { $lives } lives
}
with-help = { $game } · with help
choice-journey = The journey · { $speed }
choice-level = Level { $level } · { $speed }
choice-wall = { $name } · { $speed }
field = { $wall }. { $left }

## What lies over the field

to-start = { $key } or a press sends the ball
first-start = Break the bricks that hold the wall up, and the rest comes down by itself.
slow = Fewer effects from here on
slow-about = Pictures came late on this computer. Your choice in Preferences stays as it is.
help-ask = Three quick ones. Want some help?
help-ask-detail = A slower ball, more lives or a solid ground are in Help with playing. This is asked only once.
paused = Paused
paused-about = Your pointer is free. When you go on, a ring closes for one second before the ball moves.
start-level-again = Start level { $level } again
start-wall-again = Start this wall again
game-over = Game over
best-game = A best game
level-cleared = Level { $level } cleared
next-level = Next is level { $level }, { $name }.
journey-done = The whole journey
wall-cleared = Wall cleared
wall-cleared-best = Wall cleared, your best
lost-at-level = Level { $level } stays open. You start there again.
lost-at-wall = { $left ->
    [one] 1 brick was left.
   *[other] { $left } bricks were left.
}
best-before = Your best until now
bricks-broken = Bricks broken
bricks-fallen = Bricks that fell
largest-fall = Largest fall
time = Time
time-taken = { $minutes ->
    [0] { $seconds } s
   *[other] { $minutes } min { $seconds } s
}
long-time = { $hours ->
    [0] { $minutes } min
   *[other] { $hours } h { $minutes } min
}
helped-about = Played with help, so it is not among the best scores.
not-kept = Your games can’t be kept
not-kept-about = { $why } What you play is gone when you close the window.
earlier-here = Your old scores are here
earlier-here-about = Best scores and levels from the earlier Rubble Rebound were taken over. They stand under “Earlier version”, because the walls are new.
good = Good
elsewhere = This game goes on in another window
elsewhere-about = You left Rubble Rebound open in another window. A game is only in one place at a time.
elsewhere-asked = Asking for the game…
replace-ask = Leave the game under way?
replace-keep = Go on with it
replace-ask-detail = It has { $points ->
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
level-not-reached = This level is not reached yet.

## Words for a game: the reader and AI clients say these.

loose = { $bricks ->
    [one] Loose! 1 brick
   *[other] Loose! { $bricks } bricks
}
say-waiting = The ball lies on the paddle.
say-playing = The ball is flying.
say-cleared = The wall is cleared.
say-score = { $lives ->
    [0] Score { $score }, no life left.
    [one] Score { $score }, 1 life.
   *[other] Score { $score }, { $lives } lives.
}
say-left = { $left ->
    [one] 1 brick is left.
   *[other] { $left } bricks are left.
}
say-power = { $power } is on.
say-largest-fall = { $bricks ->
    [one] The largest fall was 1 brick.
   *[other] The largest fall was { $bricks } bricks.
}
say-helped = Played with help.
say-no-lives = The last ball is lost.
say-wall-cleared = You cleared the wall.
say-journey-done = You cleared the last level.
say-lost-life = { $lives ->
    [one] The ball is lost. 1 life left.
   *[other] The ball is lost. { $lives } lives left.
}
say-won-life = One more life: { $lives }.

say-aside-preferences = Your preferences could not be read
say-aside-results = Your statistics could not be read
say-aside-game = Your game under way could not be read
say-aside-file = The file is damaged. It was put aside as “{ $file }”.
say-aside-yesterday = The file is damaged. It was put aside as “{ $file }”, and yesterday’s copy is in use.

## Statistics

statistics-window = Statistics – { app-name }
kind-all = All games
kind-journey = The journey
kind-levels = Levels
kind-walls = Your walls
count-games = { $count ->
    [one] game played
   *[other] games played
}
count-broken = bricks broken
count-fallen = bricks that fell
count-largest-fall = in the largest fall
count-time = played in all
count-reached = levels reached
count-cleared = levels cleared
count-best-at = best, { $speed }
count-walls = { $count ->
    [one] wall
   *[other] walls
}
some-of = { $count } of { $of }
last-games = { $games ->
    [one] The last game
   *[other] The last { $games } games
}
last-games-about = The scores of the last { $games } games. The highest is { $most }, the newest { $newest }.
helped-games = { $games ->
    [one] 1 more game was played with help and is not counted here.
   *[other] { $games } more games were played with help and are not counted here.
}
no-games = No game has ended yet.
place = Place
day = Day
level = Level
cleared = Cleared
yes = Yes
no = No
copied = The numbers are on the clipboard.

## Preferences

settings-window = Preferences – { app-name }
section-playing = Playing
section-look = Look
section-keys = Keys
section-help = Help with playing
holds-pointer-about = It is free again when the game pauses.
finds-last-about = When three or fewer are left, a bounce goes toward one.
effects-as-computer = As the computer
effects-full = Full
effects-calm = Calm
effects-about = Calm leaves out splinters, dust and what turns as it falls. The game is the same.
act-left = To the left
act-right = To the right
act-send = Send the ball
act-small-steps = Small steps
keys-first = First
keys-second = Second
key-first-of = { $act }, first key
key-second-of = { $act }, second key
keys-about = Keys are kept by their place on the keyboard and shown by what is printed on yours. A press of the mouse sends the ball, too.
help-about = For anybody who wants an easier wall. Scores made with help are kept in a list of their own.
solid-ground-about = The ball bounces off the ground, so none is ever lost.
wide-paddle-about = It is half again as wide.
percent = { $percent }%

## How to play

learn-title = How to play
learn-window = How to play – { app-name }
learn-steer = Move the paddle with the mouse, a finger or the arrows. Where the ball meets it says where the ball goes.
learn-fall = A brick holds while others join it to the top, a side or iron. Break what holds, and the rest falls.
learn-bricks = Clay and sandstone take one hit, stone two. Glass lets the ball through, and iron never breaks.
learn-capsules = Catch the capsules: a wider paddle, a slower ball, three balls, a ball that sticks, or a life.
learn-build = Build walls of your own under Your walls, and give them away as files.

## Commands of the window

rubble-new-game = New game
rubble-from-the-start = Start the journey again
rubble-replace-game = New game
    .title = Give up the game under way and start a new one
    .card = { $value ->
        [none] Rubble Rebound gives up the game under way and starts a new one of the kind chosen on its home page.
       *[other] Rubble Rebound gives up the game under way and starts a new one: { $value }
    }
rubble-replace = New game
rubble-pause = Pause
rubble-toggle-pause = Pause or go on
rubble-resume = Show the game under way
rubble-go-home = Home
rubble-go-on = Go on
rubble-play-again = Play again
rubble-start-again = Start again
rubble-next-level = Next level
rubble-onward = Press the page’s main button
rubble-level = Level
rubble-play-level = Play
rubble-play-wall = Play
rubble-new-wall = New wall
rubble-change-wall = Change…
rubble-copy-file = Copy
rubble-copy-wall = Make a copy
rubble-save-wall = Save as…
rubble-take-out = Take out
rubble-play-chosen = Play
rubble-back-to-building = Back to building
rubble-open-walls = Open walls…
rubble-open-another = Open another…
rubble-show-statistics = Statistics…
rubble-how-to-play = How to play
rubble-show-preferences = Preferences…
rubble-show-help = Show me
rubble-no-help = No, thanks
rubble-understood = Go on after the notice
rubble-bring-it-here = Bring it here
rubble-new-game-here = New game here
rubble-query-status = How the game under way stands

preferences-mode = What is played
preferences-speed = Speed
preferences-level = Level
preferences-set-choices = Set the choices for the next game
preferences-mouse-speed = Mouse speed here
preferences-holds-pointer = Hold the pointer while I play
preferences-finds-last = Help with the last bricks
preferences-effects = Effects
preferences-first-keys = Put the first keys back
preferences-game-speed = Game speed
preferences-lives = Lives
preferences-solid-ground = Solid ground
preferences-wide-paddle = A wide paddle

book-bring-it-here = Bring it here
book-start-over = Start over…
    .title = Empty all statistics of Rubble Rebound
    .confirm = Start the statistics over? The best scores, the counts and the levels you reached go. Your walls stay.
    .card = Rubble Rebound empties its statistics: the best scores, the counts and the levels reached.
book-query-statistics = The best scores and the levels reached

walls-make-wall = Make a wall
walls-change-wall = Change a wall
walls-remove-wall = Take a wall out
    .title = Take a wall out of Your walls
    .confirm = Take this wall out? Undo brings it back.
    .card = Rubble Rebound takes the wall “{ $value }” out of Your walls. Undo brings it back.
walls-query-walls = Your walls
walls-query-wall = One of your walls as text, and what is wrong with it

builder-material = Material
builder-place = Place
builder-mirror = Mirror
builder-show-holds = Show what holds
builder-show-faults = Show them
builder-undo = Undo
builder-redo = Redo
builder-rename = Name…
builder-take-name = Name it
builder-try-it = Try it
builder-new-wall = New wall
builder-copy-wall = Make a copy
builder-save-wall = Save as…
builder-go-home = Home

settings-show = Page
statistics-show = Page
statistics-speed = Speed
statistics-copy-as-text = Copy as text
