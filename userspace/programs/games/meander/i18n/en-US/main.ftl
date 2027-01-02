# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

app-name = Meander
motto = Eat, grow, and don’t bite yourself.
none = –

## The ways to play, and their choices

mode-classic = Classic
mode-mazes = Mazes
mode-today = Today’s garden
mode-two = Two players
way-classic-about = One garden, as long as you last
way-mazes-about = 20 in four gardens
way-mazes-about-at = 20 in four gardens · you’re at { $maze }
way-today-about = The same for everybody, once a day
way-two-about = One keyboard, first to 15

speed-relaxed = Relaxed
speed-normal = Normal
speed-fast = Fast
edges-walls = Walls
edges-wrap-around = Wrap-around
board-size-small = Small
board-size-medium = Medium
board-size-large = Large
garden-hedges = Hedges
garden-water = Water
garden-locks = Locks
garden-night = Night

## Home

best-for = Best for these choices: { $points }
best-for-on = Best for these choices: { $points } on { $day }
best-for-none = No game with these choices yet.
today-about = The same garden for everybody today, with its stones in the same places. The first game of the day counts.
two-about = The first to 15 berries wins a round, or the last one still moving. Two rounds win the game.
two-keys = Leaf turns with the keys at W A S D, River with the arrows.
was-closed = You closed the window in the middle of a game. It is just as you left it.
waits-here = Your game waits just as you left it.
today = Today
today-best = Your best today: { $points }. { $days ->
    [one] 1 day this week.
   *[other] { $days } days this week.
}
today-none = Your best today: not played yet. { $days ->
    [0] No days this week.
    [one] 1 day this week.
   *[other] { $days } days this week.
}
best-gardens = Best gardens
best-scores = Best scores
earlier = Earlier version
no-games-yet = None yet.
three-choices = { $speed }, { $edges }, { $size }

## The mazes

mazes = Mazes
mazes-about = 12 berries clear a maze, and each has 3 tries.
maze-named = Maze { $number } · { $name }
maze-number = Maze { $number }
hedges-about = Hedges stand in the way.
water-about = Ponds end the game, and bridges lead over them and under.
locks-about = Gates open as you eat, and turnstiles let you through one way.
night-about = The lamps, the berry and your own head are all you see by.
maze-is-cleared = Cleared
maze-is-cleared-helped = Cleared with help
maze-is-reached = Not cleared yet
maze-not-reached = Not reached yet

## The strip over the garden

score = Score
best = Best
length = Length
berries = Berries
tries = Tries
some-of = { $count } of { $of }
leaf = Leaf
river = River
first-to = First to { $berries } · round { $round } of { $rounds }
game-menu = Game
pause = Pause
key-space = Space
choice-classic = Classic · { $speed } · { $edges }
choice-classic-size = Classic · { $speed } · { $edges } · { $size }
choice-mazes = Mazes · { $speed }
choice-today = Today’s garden
choice-two = Two players
garden-one = { $game }. The garden. Score { $points }, length { $length }.
garden-two = { $game }. The garden.

## What lies over the garden

to-start = Press an arrow to start
to-go-on = Press an arrow to go on
to-start-two = Press one of your keys to start
to-go-on-two = Press one of your keys to go on
first-start = Eat the berries, grow, and don’t bite yourself. The snake waits for you.
help-ask = Three quick ones. Want some help?
help-ask-detail = A slower snake or more tries are in Help with playing. This is asked only once.
paused = Paused
paused-about = When you go on, the snake waits for your next turn.
paused-two = Leaf turns with { $leaf }, River with { $river }.
game-over = Game over
best-garden = A best garden
best-mazes = A best game
all-mazes = All 20 mazes
garden-filled = The whole garden
round-leaf = Leaf wins the round
round-river = River wins the round
round-none = Nobody wins the round
leaf-wins = Leaf wins
river-wins = River wins
maze-cleared = Maze cleared
next-maze = Next is maze { $number }, { $name }.
best-before = Your best until now
berries-golden = { $berries }, and { $golden } golden
maze = Maze
time = Time
time-taken = { $minutes ->
    [0] { $seconds } s
   *[other] { $minutes } min { $seconds } s
}
long-time = { $hours ->
    [0] { $minutes } min
   *[other] { $hours }:{ $minutes } h
}
rounds-won = { $rounds ->
    [one] 1 round
   *[other] { $rounds } rounds
}
helped-about = Played with help, so it is not among the best scores.
with-help = { $game } · with help
go-on-after = Go on
not-kept = Your games can’t be kept
not-kept-about = { $why } What you play is gone when you close the window.
elsewhere-terminal = This game goes on in a terminal
elsewhere-window = This game goes on in another window
elsewhere-about-terminal = You left Meander open in a terminal. A game is only in one place at a time.
elsewhere-about-window = You left Meander open in another window. A game is only in one place at a time.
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
picture-name = Meander
picture-saved = The picture is saved.
picture-not-saved = The picture could not be saved.
nothing-to-pause = No game is going.
no-berry = There is no berry to find.
no-garden = There is no garden to see.
no-game = No game is under way.
no-notice = There is no notice.
is-home = This is the home page.

## Words for a game: the reader, AI clients and the terminal say these.

say-right = { $count } to the right
say-left = { $count } to the left
say-up = { $count } up
say-down = { $count } down
say-both-ways = { $across }, { $along }
say-berry = The berry is { $place }.
say-golden = A golden berry is { $place }.

# $free is how many free cells lie between the head and the thing.
say-ahead = { $thing ->
   *[wall] Ahead: { $free } free, then the wall.
    [hedge] Ahead: { $free } free, then a hedge.
    [stone] Ahead: { $free } free, then a stone.
    [water] Ahead: { $free } free, then water.
    [gate] Ahead: { $free } free, then a shut gate.
    [turnstile] Ahead: { $free } free, then a turnstile that turns the other way.
    [lamp] Ahead: { $free } free, then a lamp.
    [itself] Ahead: { $free } free, then your own side.
    [other] Ahead: { $free } free, then the other snake.
    [dark] Ahead: { $free } free, then the dark.
}
say-next = { $thing ->
   *[wall] The wall is right ahead.
    [hedge] A hedge is right ahead.
    [stone] A stone is right ahead.
    [water] Water is right ahead.
    [gate] A shut gate is right ahead.
    [turnstile] A turnstile that turns the other way is right ahead.
    [lamp] A lamp is right ahead.
    [itself] Your own side is right ahead.
    [other] The other snake is right ahead.
    [dark] The dark is right ahead.
}
say-ahead-open = Nothing is in the way ahead.

say-hit-edge = You ran into the wall.
say-hit-hedge = You ran into a hedge.
say-hit-stone = You ran into a stone.
say-hit-water = You went into the water.
say-hit-gate = The gate was still shut.
say-hit-turnstile = The turnstile turns the other way.
say-hit-lamp = You ran into a lamp.
say-hit-itself = You bit your own side.
say-hit-other = You ran into the other snake.

say-free-up = The way up was still free.
say-free-down = The way down was still free.
say-free-left = The way to the left was still free.
say-free-right = The way to the right was still free.
say-no-way = { $moves ->
    [one] There was no way out. The last chance was 1 move ago.
   *[other] There was no way out. The last chance was { $moves } moves ago.
}
say-no-way-long = There was no way out. The last chance was more than { $moves } moves ago.
say-two-sentences = { $first } { $second }

say-filled = You filled the whole garden.
say-all-mazes = You cleared the last maze.
say-won-leaf = Leaf wins the game.
say-won-river = River wins the game.
say-round-leaf = Leaf wins the round.
say-round-river = River wins the round.
say-round-none = Nobody wins the round.

say-waiting = The snake waits for your first turn.
say-playing = The game is on.
say-cleared = The maze is cleared.
say-score = { $length ->
    [one] Score { $score }, length 1.
   *[other] Score { $score }, length { $length }.
}
say-maze = { $tries ->
    [one] Maze { $maze }, 1 try left.
   *[other] Maze { $maze }, { $tries } tries left.
}
say-eaten = { $eaten } of { $wanted } berries.
say-two = Leaf has { $leaf } berries and River { $river }, of { $wanted }. Rounds: { $leaf-rounds } to { $river-rounds }.
say-helped = Played with help.

say-aside-preferences = Your preferences could not be read
say-aside-results = Your statistics could not be read
say-aside-game = Your game under way could not be read
say-aside-file = The file is damaged. It was put aside as “{ $file }”.
say-aside-yesterday = The file is damaged. It was put aside as “{ $file }”, and yesterday’s copy is in use.

## The month of today’s gardens

days-window = Today’s garden – { app-name }
days-so-far = { $played } of the { $of ->
    [one] 1 day so far.
   *[other] { $of } days so far.
}
month-to-come = This month is still to come.
day-to-come = This day is still to come.
day-too-long-ago = A missed day can be made up for a week.
day-not-played = Not played yet.
day-first = Your first game had { $first } points.
day-first-and-best = Your first game had { $first } points, and your best { $best }.

## Statistics

statistics-title = Statistics
statistics-window = Statistics – { app-name }
kind-all = All games
kind-classic = Classic
kind-mazes = Mazes
kind-today = Today’s gardens
count-games = { $count ->
    [one] game played
   *[other] games played
}
count-berries = { $count ->
    [one] berry eaten
   *[other] berries eaten
}
count-longest = longest snake
count-time = played in all
count-cleared = mazes cleared
count-best-at = best, { $speed }
count-days = { $count ->
    [one] day played
   *[other] days played
}
count-best-first = best first game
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
first-game = First game
best-later = Best later
copied = The numbers are on the clipboard.

## Preferences

settings-window = Preferences – { app-name }
section-playing = Playing
section-look = Look
section-keys = Keys
section-help = Help with playing
presses-about = A click, a tap or a swipe in the garden turns the snake toward it.
effects-as-computer = As the computer
effects-full = Full
effects-calm = Calm
effects-about = Calm leaves out what floats, glows and shakes. The snake still glides.
flowers-about = The garden fills as you play. Flowers never touch the rules.
steer-up = Up
steer-down = Down
steer-left = Left
steer-right = Right
keys-first = First
key-first-of = { $way }, first key
key-second-of = { $way }, second key
keys-second = Second
keys-about = Keys are kept by their place on the keyboard and shown by what is printed on yours. Alone, both keys turn your snake. For two, the first turns River and the second Leaf.
help-about = For anybody who wants an easier garden. Scores made with help are kept in a list of their own.
no-edges-about = Leaving one side comes back at the other, in every garden with a wall.
stop-about = The snake holds for a second before it would run into something, so that you can still turn.
percent = { $percent }%

## How to play

learn-title = How to play
learn-window = How to play – { app-name }
learn-turn = Turn the snake with the arrows. It never stops by itself, and Space pauses.
learn-eat = Each berry is 10 points, a longer snake and a flower. Every fifth makes it faster.
learn-golden = A golden berry shows for eight seconds. The sooner you eat it, the more it brings.
learn-mazes = Hedges, water and your own side end the game. Bridges lead over water.
learn-two = Two play at one keyboard: W A S D for Leaf, the arrows for River.

## Commands of the window

meander-new-game = New game
meander-new-today = Today’s garden
meander-understood = Go on after the notice
meander-replace-game = New game
    .title = Give up the game under way and start a new one
    .card = { $value ->
        [none] Meander gives up the game under way and starts a new one of the kind chosen on its home page.
       *[other] Meander gives up the game under way and starts a new one: { $value }
    }
meander-replace = New game
meander-bring-it-here = Bring it here
meander-new-game-here = New game here
meander-pause = Pause
meander-resume = Show the game under way
meander-go-home = Home
meander-show-mazes = Mazes…
meander-go-on = Go on
meander-go-on-with = Go on · { $points } points
    .title = Go on with these points
meander-go-on-in = Go on · Maze { $maze }
    .title = Go on in this maze
meander-play-again = Play again
meander-start-again = Start again
meander-onward = Press the page’s main button
meander-next-maze = Next maze
meander-next-round = Next round
meander-play-maze = Play this maze
meander-show-days = Today’s gardens…
meander-show-statistics = Statistics…
meander-how-to-play = How to play
meander-show-preferences = Preferences…
meander-show-help = Show me
meander-no-help = No, thanks
meander-where-is-berry = Where is the berry?
meander-place = Place
meander-maze = Maze
meander-save-picture = Save picture…

preferences-mode = Way to play
preferences-speed = Speed
preferences-edges = Edges
preferences-size = Garden
preferences-maze = Maze
preferences-set-choices = Set the choices for the next game
preferences-effects = Effects
preferences-flowers = Flowers where you eat
preferences-presses = Turn by pointing
preferences-first-keys = Put the first keys back
preferences-game-speed = Game speed
preferences-tries = Tries in a maze
preferences-no-edges = No edges
preferences-stop-before-crash = Stop before a crash

book-bring-it-here = Bring it here
book-start-over = Start over…
    .title = Empty all statistics of Meander
    .confirm = Start the statistics over? The best scores, the counts and the mazes you reached go.
    .card = Meander empties its statistics: the best scores, the counts and the mazes reached.
book-holds-mazes = Mazes cleared
book-holds-games = Games played
book-query-statistics = The best score of each way to play
meander-query-status = How the game under way stands

days-choose = Day
days-play = Play

settings-show = Page
statistics-results = Results
statistics-show = Page
statistics-speed = Speed
statistics-edges = Edges
statistics-size = Garden
statistics-copy-as-text = Copy as text

## The game in a terminal. Every line fits 56 columns.

term-number = { $number }
term-play = Play
term-best-for = Best for these choices   { $points }
term-evening = This evening: Leaf { $leaf }, River { $river }.
term-go-on = Go on, { $points } points
term-new = New game
term-quit = Quit
term-home-keys = Up and Down choose a row, Left and Right change it,
term-home-keys-2 = Enter starts. s statistics, ? keys, q quits.

term-helped = With help
term-strip-maze = Maze { $maze }, tries { $tries }, { $eaten } of { $wanted }
term-strip-two = Leaf { $leaf }  River { $river }  of { $wanted }
term-strip-rounds = Rounds { $leaf } to { $river }
term-play-keys = Arrows turn · Space pauses · l says where · Esc home
term-play-keys-two = Leaf: w a s d · River: arrows · Space pauses · Esc home
say-held = Turn now, or it ends.
say-tries = { $left ->
    [one] 1 try left.
   *[other] { $left } tries left.
}

term-paused = Paused
term-paused-keys = Space or a turn goes on · Esc home
term-over = Game over
term-best-garden = A best garden
term-cleared = The maze is cleared
term-round-over = The round is over
term-end-score = Score { $points }
term-end-before = Your best until now { $points }
term-end-berries = Berries { $berries }, and { $golden } golden
term-end-length = Length { $length }
term-end-time = Time { $minutes } min { $seconds } s
term-again-keys = Enter plays again · Esc home
term-next-keys = Enter goes on · Esc home

term-give-up = This gives up the game under way.
term-give-up-keys = Enter starts a new one · Esc keeps it

term-small-window = Meander needs { $columns } by { $rows } here.
term-small-window-now = This terminal is { $columns } by { $rows }. Make it larger.

term-mazes-keys = Arrows choose · Enter starts · Esc home
term-today-stones = The same for everybody, set by the date.
term-today-first = The first game { $points }
term-today-best = The best after it { $points }
term-today-new = Not played yet.
term-today-keys = Left and Right choose a day · Enter plays · Esc home

term-counted = { $games ->
    [one] 1 game · { $berries } berries · { $golden } golden
   *[other] { $games } games · { $berries } berries · { $golden } golden
}
term-counted-more = Longest snake { $longest } · Played { $minutes } min
term-with-help = { $games ->
    [one] With help: 1 game, not counted above.
   *[other] With help: { $games } games, not counted above.
}
term-last = The last games
term-row-classic = Classic · { $speed } · { $edges } · { $size }
term-row-maze = Mazes · { $speed }
term-row-reached = Maze { $maze } reached, { $cleared } cleared
term-scroll-keys = Up and Down scroll · Esc back
term-back-keys = Esc back

term-keys = Keys
term-keys-turn = Arrows, w a s d or 8 4 6 2: turn
term-keys-pause = Space: pause and go on
term-keys-where = l: where the berry is, and what is ahead
term-keys-enter = Enter: start, go on, play again
term-keys-escape = Esc: home; the game is kept
term-keys-two = Two players: Leaf w a s d, River the arrows
term-keys-quit = q on the home page, or Ctrl+C anywhere: quit

term-elsewhere-window = This game goes on in a window
term-elsewhere-terminal = This game goes on in another terminal
term-elsewhere-why = A game is only in one place at a time.
term-elsewhere-keys = Enter brings it here · q quits
term-asking = Asking for the game…
term-let-go = The game was kept for the other place.

term-not-saved = Could not save: { $why }

term-plain-hello = Meander, in lines. Type help for the commands.
term-plain-help = up, down, left, right: turn and move. An empty line moves on. A number moves that far. where, status, go, new, pause, statistics, quit.
term-plain-new = new classic, new mazes, new today: start a game.
term-plain-nothing = There is no game. Type new.
term-plain-unknown = There is no such command. Type help.
term-plain-give-up = This gives up the game under way. Type yes to start a new one.
term-plain-ate = You ate a berry.
term-plain-golden = You ate the golden berry.
term-plain-kept = The game is kept.

term-needs = Meander needs a terminal that can move its cursor. For lines alone: meander --plain
term-usage = Usage: meander [--text] [--plain] [--seed NUMBER] [--help] [--version]
term-unknown = { $argument } is not something Meander takes. Type meander --help.
term-bad-seed = --seed takes a whole number. Type meander --help.
