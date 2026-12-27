# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

app-name = Mine Mosaic
motto = There is a picture under every board.
none = –

## The boards

board-size-small = Small
board-size-medium = Medium
board-size-large = Large
board-size-yours = Your size
size-about = { $columns } × { $rows }, { $mines } mines
size-yours-about = Up to 40 × 24
kind-no-guess = Never a guess
kind-any = Any board
size-and-kind = { $size } · { $kind }
own-size-and-kind = { $columns } × { $rows } · { $kind }
board-of = Board of { $day }

## Home

first-press = First press
opens-a-clearing = Always opens a clearing
tiles = tiles
across = Across
down = Down
mines = Mines
tiles = tiles
share = · { $share }
own-size-about = From 5 × 5 to 40 × 24, a tenth to a quarter mines.
best-for = Best for these choices: { $time } on { $day } · { $won } of { $played } cleared
best-for-none = No board with these choices yet.
cleared-of = { $won } of { $played } cleared
was-closed = You closed the window in the middle of a board. It is just as you left it.
today = Today’s board
today-about = Medium, never a guess. Its picture has a gold frame.
play = Play
today-cleared-in = Cleared in { $time }. A new one comes tomorrow.
today-cleared = Cleared. A new one comes tomorrow.
your-pictures = Your pictures
all-pictures = All pictures
some-of = { $count } of { $of }
best-times = Best times
no-times-yet = None yet.

## The strip over the board

mines-left = Mines left
left = Left
time = Time
game-menu = Game
flag-mode = Flag mode
flag = Flag
pause = Pause
go-on = Go on
key-p = P
with-help = Played with help
with-help-about = A program made moves on this board. It counts on a list of its own.
board-named = { $game }. { $about }

## What lies over the board and beside it

to-start = Press any tile to start
first-start = The first press always opens a clearing. A number counts the mines in the tiles around it.
paused = Paused
paused-about = The board is covered while the clock stands.
laying = Laying the board…
looking = Looking for what could be known…
step-number = { $number }.
go-on-about = Going on flags the mine for you. You still win the picture, but not a best time.
picture-yours = { $picture ->
    [1] The Lighthouse is yours
    [2] The Two Koi are yours
    [3] The Fox is yours
    [4] Moon Bay is yours
    [5] The Heron is yours
    [6] The Owl is yours
    [7] The Cat is yours
    [8] The Whale is yours
    [9] The Tulips are yours
    [10] The Volcano is yours
    [11] The Rocket is yours
    [12] The Balloon is yours
    [13] The Butterfly is yours
    [14] The Autumn Oak is yours
    [15] The Toadstool is yours
    [16] The Penguin is yours
    [17] The Teapot is yours
    [18] The Snail is yours
    [19] The Cactus is yours
    [20] The Windmill is yours
    [21] The Crab is yours
    [22] The Turtle is yours
    [23] The Sunflower is yours
   *[24] The Castle is yours
}
won-line = { $time } · { $presses ->
    [one] 1 press
   *[other] { $presses } presses
} where { $needed } would do
won-line-least = { $time } · { $presses ->
    [one] 1 press
   *[other] { $presses } presses
}. One tile at a time it takes { $needed }.
time-with-help = { $time }, played with help
time-after-loss = { $time }, after a mine
time-again = { $time }, the second time on this board
time-best-by = { $seconds ->
    [0] { $time }, a best time by a blink
    [one] { $time }, a best time by 1 second
   *[other] { $time }, a best time by { $seconds } seconds
}
time-first = { $time }, the first time for this list
go-on-after = Go on
not-kept = Your games can’t be kept
not-kept-about = { $why } What you play is gone when you close the window.
elsewhere = This board is open in another window
elsewhere-about = You left Mine Mosaic open in another window. A board is only in one place at a time.
elsewhere-asked = Asking for the board…
replace-ask = Leave the board under way?
replace-keep = Go on with it
replace-ask-detail = It has { $mines ->
    [one] 1 mine
   *[other] { $mines } mines
} left and took { $minutes ->
    [one] 1 minute
   *[other] { $minutes } minutes
} until now. A new board takes its place.
again-ask-detail = It has { $mines ->
    [one] 1 mine
   *[other] { $mines } mines
} left and took { $minutes ->
    [one] 1 minute
   *[other] { $minutes } minutes
} until now. Started again it gives no time and no picture.
board-was-left = This board was left before it was laid.
game-under-way = A board of more than a minute is under way. Use replace-game to give it up.
picture-saved = The picture is saved.
picture-not-saved = The picture could not be saved.
not-on = No board is being played.
no-board-to-start = There is no board to start again.
no-picture-yet = The picture comes when the board is cleared.
no-game = No board is under way.
not-lost = No mine went off.
no-notice = There is no notice.
is-home = This is the home page.
tiles-too-many = One call takes at most { $most } tiles.
tile-off-the-board = The board has { $rows } rows and { $columns } columns, counted from 1.

## The tiles, for the screen reader

tile-closed = closed
tile-flagged = flagged
tile-marked = marked as a mine by the board
tile-open = { $mines ->
    [0] clear
    [one] 1 mine around it
   *[other] { $mines } mines around it
}
tile-mine = a mine
tile-blown = the mine that went off
tile-wrong = flagged, but no mine
tile-at = Row { $row }, column { $column }, { $what }
tile-was-safe = { $tile }, was safe
tile-ringed = { $ring ->
    [1] { $tile }, with the amber ring
    [2] { $tile }, with the blue ring
   *[3] { $tile }, with the pink ring
}
row = Row { $row }

## Words for a board: the reader and AI clients say these.

say-opened = { $tiles ->
    [one] 1 tile is open.
   *[other] { $tiles } tiles are open.
}
say-flagged = { $mines ->
    [one] Flagged. 1 mine left.
   *[other] Flagged. { $mines } mines left.
}
say-unflagged = { $mines ->
    [one] The flag is gone. 1 mine left.
   *[other] The flag is gone. { $mines } mines left.
}
say-won = The board is cleared. Its picture is: { $picture }.
say-waiting = The board waits for its first press.
say-playing = The board is under way.
say-mines-left = { $mines ->
    [one] 1 mine left.
   *[other] { $mines } mines left.
}
say-helped = Played with help.
say-went-on = A mine went off, and you went on.
say-again = This board was started again.
say-flag-mode = Flag mode is on. A press flags a tile.
say-open-mode = Flag mode is off. A press opens a tile.
lost = That one was a mine
board-won = The picture: { $picture }.
board-about = { $columns } columns, { $rows } rows, { $mines ->
    [one] 1 mine left.
   *[other] { $mines } mines left.
}
picture-name = { $picture ->
    [1] Lighthouse
    [2] Two Koi
    [3] Fox
    [4] Moon Bay
    [5] Heron
    [6] Owl
    [7] Cat
    [8] Whale
    [9] Tulips
    [10] Volcano
    [11] Rocket
    [12] Balloon
    [13] Butterfly
    [14] Autumn Oak
    [15] Toadstool
    [16] Penguin
    [17] Teapot
    [18] Snail
    [19] Cactus
    [20] Windmill
    [21] Crab
    [22] Turtle
    [23] Sunflower
   *[24] Castle
}

## Why a board was lost

why-safe = { $tiles ->
    [one] There was a safe tile you could have known. The green one was free, and this is how to see it:
   *[other] There was a safe tile you could have known. The green ones were free, and this is how to see it:
}
why-mine = This mine could have been known, and this is how to see it:
why-mine-and-safe = { $tiles ->
    [one] This mine could have been known, and the green tile was free. This is how to see it:
   *[other] This mine could have been known, and the green tiles were free. This is how to see it:
}
why-luck = That one was bad luck
why-luck-best = No tile was certain. The one you chose had a mine about { $odds }, and nothing better was on the board.
why-luck-better = No tile was certain. The one you chose had a mine about { $odds }. The best one on the board had a mine about { $least }.
why-unknown = This board was too tangled to say in time whether a tile was certain.
odds = { $times ->
    [one] 1 time in { $of }
   *[other] { $times } times in { $of }
}
step-one-mines = { $mines ->
    [one] { $number } touches one closed tile only, so that tile is its mine.
    [2] { $number } touches 2 closed tiles only, so both are mines.
   *[other] { $number } touches { $mines } closed tiles only, so all of them are mines.
}
step-one-mines-beside-safe = { $mines ->
    [one] { $number } has one tile left for its mine, so that tile is the mine.
   *[other] { $number } has { $mines } tiles left for its mines, so all of them are mines.
}
step-one-same = { $number } touches the same mine. It has no other.
step-one-found = { $mines ->
    [one] { $number } has its one mine already.
    [2] { $number } has both of its mines already.
   *[other] { $number } has all { $mines } of its mines already.
}
step-so-safe = So everything else it touches is safe.
step-and-safe = { $has } So everything else it touches is safe.
step-together-mines = { $tiles ->
    [one] Taken together, { $numbers } leave one tile that has to be a mine.
   *[other] Taken together, { $numbers } leave { $tiles } tiles that have to be mines.
}
step-together-safe = { $tiles ->
    [one] Taken together, { $numbers } leave no mine for one tile, so it is safe.
   *[other] Taken together, { $numbers } leave no mine for { $tiles } tiles, so they are safe.
}
step-all-ways-mine = However the other mines may lie, this tile always has one.
step-all-ways-safe = { $tiles ->
    [one] However the mines may lie, the green tile never has one.
   *[other] However the mines may lie, the green tiles never have one.
}
step-count-safe = { $tiles ->
    [one] All { $mines } mines of the board are found, so the last tile is safe.
   *[other] All { $mines } mines of the board are found, so the tiles left are safe.
}
step-count-mines = { $tiles ->
    [one] The board has { $mines } mines. One is not found, and one tile is left for it.
   *[other] The board has { $mines } mines. There are as many still to find as tiles left, so all of them are mines.
}
step-count-safe-with = { $tiles ->
    [one] The board has { $mines } mines. Those that are left all touch { $numbers }, so the tile away from them is safe.
   *[other] The board has { $mines } mines. Those that are left all touch { $numbers }, so the tiles away from them are safe.
}
step-count-mines-with = { $tiles ->
    [one] The board has { $mines } mines. Even with all that can touch { $numbers }, the tile away from them has to be one.
   *[other] The board has { $mines } mines. Even with all that can touch { $numbers }, the tiles away from them have to be mines.
}
number-at = The { $number } in row { $row }, column { $column },
number-ringed = { $ring ->
    [1] The { $number } with the amber ring
    [2] { $side ->
        [left] The { $number } to its left, ringed in blue,
        [right] The { $number } to its right, ringed in blue,
        [above] The { $number } above it, ringed in blue,
        [below] The { $number } below it, ringed in blue,
       *[none] The { $number } with the blue ring
    }
   *[3] The { $number } with the pink ring
}
number-with = { $ring ->
    [1] the { $number } with the amber ring
    [2] the { $number } with the blue ring
    [3] the { $number } with the pink ring
   *[4] the { $number } in row { $row }, column { $column }
}
numbers-two = { $one } and { $two }
numbers-three = { $one }, { $two } and { $three }
numbers-ringed = the ringed numbers

aside-results = Your statistics could not be read
aside-game = Your board under way could not be read
aside-file = The file is damaged. It was put aside as “{ $file }”.
aside-yesterday = The file is damaged. It was put aside as “{ $file }”, and yesterday’s copy is in use.

## The month of today’s boards

days-window = Today’s board – { app-name }
days-so-far = { $cleared } of the { $of ->
    [one] 1 day so far.
   *[other] { $of } days so far.
}
month-to-come = This month is still to come.
day-to-come = This day is still to come.
day-too-long-ago = A missed day can be made up for a week.
day-not-played = Medium, never a guess. Not cleared yet.
day-cleared-in = Cleared in { $time }.
day-cleared = Cleared with help.

## Your pictures

shelf-window = Your pictures – { app-name }
picture-of-a-board = Found under a board of yours.
picture-of-a-day = Found under a board of the day.
not-found-yet = Not found yet
all-shown = All pictures are shown.

## Statistics

statistics-window = Statistics – { app-name }
sheet-all = All games
sheet-times = Best times
sheet-today = Today’s boards
boards = Boards
cleared = Cleared
fastest = Fastest
place = Place
day = Day
count-games = { $count ->
    [one] board played
   *[other] boards played
}
count-cleared = cleared, { $share }
count-pictures = of { $of } pictures
count-time = played in all
count-days = { $count ->
    [one] day cleared
   *[other] days cleared
}
count-fastest = fastest of them
last-games = { $games ->
    [one] The last game
   *[other] The last { $games } games
}
last-games-about = { $cleared } of the last { $games } boards were cleared.
won-mark = W
helped-games = { $games ->
    [one] 1 more game was played with help and is not counted here.
   *[other] { $games } more games were played with help and are not counted here.
}
no-games = No board has ended yet.
no-games-yet = None yet.
with-help-alone = With help
long-time = { $hours ->
    [0] { $minutes } min
   *[other] { $hours }:{ $minutes } h
}
copied = The numbers are on the clipboard.

## Preferences

settings-window = Preferences – { app-name }
section-playing = Playing
section-look = Look
section-keys = Keys
flag-mode-about = A press flags a tile, and a right press opens it.
playing-about = A right press or a long press does the other thing. A press on a number that has all its flags opens the rest around it.
picture-about = It stays dark enough that every number is easy to read.
effects-as-computer = As the computer
effects-full = Full
effects-calm = Calm
effects-about = Calm shows a cleared picture at once, without light that spreads.
act-open = Open a tile
act-flag = Flag a tile
act-next = To the next closed tile
keys-first = First
keys-second = Second
key-first-of = { $act }, first key
key-second-of = { $act }, second key
keys-about = The arrows move the ring over the tiles. Keys are kept by their place on the keyboard and shown by what is printed on yours.

## How to play

learn-title = How to play
learn-window = How to play – { app-name }
learn-open = Press a tile to open it. The first press always opens a clearing.
learn-number = A number counts the mines in the eight tiles around it.
learn-flag = Flag a mine with a right press, a long press, or in flag mode.
learn-rest = Press a number that has all its flags, and the rest around it opens.
learn-picture = Open every tile that has no mine, and the picture is yours.

## Commands of the window

mosaic-new-game = New board
mosaic-new-today = Today’s board
mosaic-replace-game = New board
    .title = Give up the board under way and start a new one
    .card = { $value ->
        [none] Mine Mosaic gives up the board under way and starts a new one of the size chosen on its home page.
       *[other] Mine Mosaic gives up the board under way and starts a new one. Size: { $value }
    }
mosaic-replace = New board
mosaic-pause = Pause
mosaic-go-home = Home
mosaic-go-on = Go on
mosaic-go-on-with = Go on · { $mines ->
    [one] 1 mine left
   *[other] { $mines } mines left
}
    .title = Go on with these mines left
mosaic-go-on-anyway = Go on anyway
mosaic-replace-again = Start this board again
mosaic-start-again = Start this board again
mosaic-onward = Press the page’s main button
mosaic-open = Open tiles
mosaic-flag = Flag tiles
mosaic-flag-mode = Flag mode
mosaic-larger = Larger tiles
mosaic-smaller = Smaller tiles
mosaic-show-days = Days…
mosaic-show-statistics = Statistics…
mosaic-show-pictures = Your pictures…
mosaic-how-to-play = How to play
mosaic-show-preferences = Preferences…
mosaic-save-picture = Save picture…
mosaic-bring-it-here = Bring it here
mosaic-understood = Go on after the notice

preferences-size = Size
preferences-boards = Boards
preferences-columns = Across
preferences-rows = Down
preferences-mines = Mines
preferences-set-choices = Set the choices for the next board
preferences-picture = The picture shows through the board
preferences-effects = Effects
preferences-flag-mode = Flag mode
preferences-first-keys = Put the first keys back

book-bring-it-here = Bring it here
book-start-over = Start over…
    .title = Empty all statistics of Mine Mosaic
    .confirm = Start the statistics over? The best times, the counts and the pictures you found go.
    .card = Mine Mosaic empties its statistics: the best times, the counts and the pictures found.
book-holds-boards = Boards
book-holds-pictures = Pictures
book-query-statistics = The boards played and cleared, and the best times
mosaic-query-status = How the board under way stands
mosaic-query-board = The board as the person sees it
mosaic-query-why = Why the board was lost

days-choose = Day
days-play = Play

shelf-show = Show a picture
shelf-show-all = All pictures

settings-show = Page
statistics-results = Results
statistics-show = Page
statistics-size = Size
statistics-boards = Boards
statistics-copy-as-text = Copy as text
