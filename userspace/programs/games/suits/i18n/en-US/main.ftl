# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

app-name = Suit Yourself

## The deck

back-tide = Tide
back-ember = Ember
back-slate = Slate
back-fern = Fern
cloth-tide = Tide
cloth-pine = Pine
cloth-plum = Plum
cloth-walnut = Walnut

none = –
motto = Five solitaires and one good deck.

## The solitaires and their choices

kind-klondike = Klondike
kind-spider = Spider
kind-free-cell = FreeCell
kind-tri-peaks = TriPeaks
kind-pyramid = Pyramid
about-klondike = Build down in turn red and black. Free the aces.
about-spider = Eight runs, king to ace.
about-free-cell = Every card open. Four cells to think with.
about-tri-peaks = One up or one down. Clear three peaks.
about-pyramid = Pairs that make thirteen.

draw-one = One card
draw-three = Three cards
deals-winnable = Can be won
deals-any = Any deal
score-standard = Standard
score-none = None
spider-suits-one = One
spider-suits-two = Two
spider-suits-four = Four
cells-four = Four
cells-three = Three
cells-two = Two
around-joins-up = Joins up
around-ends = Doesn’t
passes-one = One
passes-three = Three
passes-unlimited = Any number

choice-klondike-three = { $game } · draw three
choice-spider-one = { $game } · one suit
choice-spider-two = { $game } · two suits
choice-spider-four = { $game } · four suits
whole-choice = { $game } · { $choices }

# The rows of the statistics, one for each way a solitaire was played.
row-klondike = { $draw }, { $deals }
row-klondike-pointless = { $draw }, { $deals }, no score
row-draw-one = Draw one
row-draw-three = Draw three
row-winnable = can be won
row-any = any deal
row-suits-one = One suit
row-suits-two = Two suits
row-suits-four = Four suits
row-cells = { $cells } cells
row-joins-up = King and ace join up
row-ends = King and ace apart
row-passes-one = Once through the stock
row-passes-three = Three times through the stock
row-passes-any = Any number of times through the stock

## Home

under-way = Under way
won-so-far = Won { $won } of { $played }
way-said = { $about } { $record }
backs = Backs
cloth = Cloth
deals-winnable-about = Every one of these deals has a way to win. It was found before the cards were dealt.
deals-any-about = The cards as they fall. Some of these deals have no way to win.
suits-about = Four suits are the hardest. A run only moves together in one suit.
deal-won = You have won deal { $number }.
deal-not-won = Deal { $number } has not been won by you yet.
around-about = Whether an ace goes on a king and a king on an ace.
passes-about = How often you may go through the stock.

## The strip over the table

score = Score
moves = Moves
time = Time
runs = Runs
deal = Deal
left = Left
run = Run
pairs = Pairs
passes-left = Passes left
some-of = { $count } of { $of }
game-menu = Game
card-menu = Card
key-undo = Ctrl Z
key-hint = H
key-way-back = B
with-help = Played with help
table-of = { $game }. The table.

## What lies over the table

way-back = The way back
way-back-about = Move along the line, let go anywhere, and play on from there.
way-back-close = Close
way-moment = Moment of the game
lost = There is no way to win from here
lost-looking = Looking for the last move from which there was one…
last-chance = There still was one at move { $moves }, before the { $card } moved.
last-chance-stock = There still was one at move { $moves }, before the stock was turned.
last-chance-unsure = I found one at move { $moves }. There may be a later one.
last-chance-none = I couldn’t find one from an earlier move either, but there may be one.
dealt = Dealt
move-at = Move { $moves }
move-of = Move { $moves } of { $of }
won = You won
won-fastest = Your fastest win
won-shortest = Your fewest moves
won-day = Today’s deal of { $day }
helped-about = Played with help, so it is not counted in the statistics.
fastest-before = Fastest until now
fewest-before = Fewest until now
go-on-after = Go on
go-on-game = Go on · { $game }, move { $moves }
not-kept = Your games can’t be kept
not-kept-about = { $why } What you play is gone when you close the window.
elsewhere-about = Suit Yourself is open on another screen and keeps the games there. What you play here is gone when you close the window.
statistics-elsewhere = Suit Yourself is open on another screen and keeps the statistics there.
looking = Looking for a deal
looking-about = This one takes a little longer. Every deal it finds has a way to win.
replace-ask = Leave the game under way?
replace-keep = Go on with it
replace-ask-detail = It has { $moves ->
    [one] 1 move
   *[other] { $moves } moves
} and { $minutes ->
    [one] 1 minute
   *[other] { $minutes } minutes
}. A new game takes its place.
game-under-way = A game of more than a minute is under way. Use replace-game to give it up.
no-deal-found = No deal was found. Try again.
no-move = No move was made yet.
no-move-after = No move was taken back.
game-waits = The game waits on the home page. Go on with it first.
no-game = No game is under way.
no-card = No card is chosen.
not-all-open = Not every card is open yet.
no-notice = There is no notice.
is-home = This is the home page.
no-such-deal = FreeCell has the deals 1 to 999,999.
no-such-number = No move has this number. The query moves lists them.

## Cards, piles and moves: the reader, the strip and AI clients say these.

card = { $rank ->
   *[1] Ace
    [2] Two
    [3] Three
    [4] Four
    [5] Five
    [6] Six
    [7] Seven
    [8] Eight
    [9] Nine
    [10] Ten
    [11] Jack
    [12] Queen
    [13] King
} of { $suit ->
   *[spades] spades
    [hearts] hearts
    [diamonds] diamonds
    [clubs] clubs
}
card-within = { $rank ->
   *[1] ace
    [2] two
    [3] three
    [4] four
    [5] five
    [6] six
    [7] seven
    [8] eight
    [9] nine
    [10] ten
    [11] jack
    [12] queen
    [13] king
} of { $suit ->
   *[spades] spades
    [hearts] hearts
    [diamonds] diamonds
    [clubs] clubs
}
pile-stock = stock
pile-waste = turned cards
pile-away = cards away
pile-run = run { $number }
pile-foundation = foundation of { $suit ->
   *[spades] spades
    [hearts] hearts
    [diamonds] diamonds
    [clubs] clubs
}
pile-cell = cell { $number }
pile-place = row { $row }, card { $place }
pile-column = pile { $number }

move-pair = { $card } and { $other } off
move-unseen = A move of cards that are covered
move-away = { $card } off
# $more is how many cards lie on the first one and go with it.
move-carry = { $more ->
    [0] { $card } from { $from } to { $to }
    [one] { $card } and 1 more from { $from } to { $to }
   *[other] { $card } and { $more } more from { $from } to { $to }
}
move-row = Deal one card on each pile
move-turn-over = Turn the cards over to be the stock again
move-turn-three = Turn three cards
move-turn-one = Turn a card

why-no-such-move = That can’t be moved there.
why-over = The game is won.
why-empty = There is no card here.
why-face-down = This card is face down.
why-not-a-run-suit = Only cards of one suit in a row move together.
why-not-a-run = Only cards in turn red and black, each one lower, move together.
why-wrong-color = Red goes on black, and black on red.
why-wrong-rank = Only the next lower card goes on this one.
why-only-king = Only a king goes on an empty pile.
why-not-next-up = The foundation takes its suit from the ace up.
why-cell-taken = A cell holds one card.
why-too-many = { $room ->
    [one] There is room to move 1 card at a time now.
   *[other] There is room to move { $room } cards at a time now.
}
why-empty-column = Fill every empty pile before you deal a row.
why-stock-empty = The stock is empty.
why-covered = Other cards lie on this one.
why-not-adjacent = Only a card one higher or one lower goes.
why-not-thirteen = The two cards have to make thirteen.
why-too-long = The game is too long to go on.
no-place = It has no place to go now.

face-down = Face down
face-down-at = { $count ->
    [one] 1 card face down, { $pile }
   *[other] { $count } cards face down, { $pile }
}
card-on = { $card }, on { $under }, { $pile }
card-at = { $card }, { $pile }
card-covered = { $card }, covered, { $pile }
empty-at = Empty, { $pile }
holds = { $pile }: { $cards }
holds-covered = { $pile }: { $cards }, covered
holds-nothing = { $pile }: empty
some-face-down = { $count } face down

say-dealt = { $game } is dealt.
say-turned = { $card } turned up, { $pile }.
say-moment = { $moves ->
    [0] As it was dealt.
   *[other] Move { $moves }.
}
say-held-over = Held over { $pile }.
say-moves = { $moves ->
    [one] 1 move made.
   *[other] { $moves } moves made.
}
say-points = Score { $points }.
say-runs = { $runs } of 8 runs done.
say-left = { $left ->
    [one] 1 card left.
   *[other] { $left } cards left.
}
say-passes = { $left ->
    [0] The turned cards don’t become the stock again.
    [one] The turned cards become the stock 1 more time.
   *[other] The turned cards become the stock { $left } more times.
}
say-won = The game is won.
hint-sensible = Try: { $mv }.
hint-none = No move helps from here.
hint-late = The cards were moved while the hint was looked for.

say-aside-results = Your statistics could not be read
say-aside-games = Your games under way could not be read
say-aside-file = The file is damaged. It was put aside as “{ $file }”.
say-aside-yesterday = The file is damaged. It was put aside as “{ $file }”, and yesterday’s copy is in use.

## The month of today’s deals

days-window = Today’s deal – { app-name }
days-so-far = { $won } of the { $of ->
    [one] 1 day so far.
   *[other] { $of } days so far.
}
month-to-come = This month is still to come.
day-is-to-come = This day is still to come.
day-too-long-ago = A missed day can be made up for a week.
day-deal = { $game }, deal { $number }
day-to-come = { $game }. Still to come.
day-not-played = { $game }. Not played yet.
day-won = { $game }. Won.
day-not-won = { $game }. Not won yet.

## Statistics

statistics-window = Statistics – { app-name }
count-played = played
count-won = won
count-won-share = won, { $share }
count-best-streak = best run of wins
count-streak = wins in a row now
last-games = { $games ->
    [one] The last game
   *[other] The last { $games } games
}
last-games-about = { $won } of the last { $games } games were won. { $newest }
newest-won = The newest was won.
newest-lost = The newest was not.
won-letter = W
played-as = Kind
won-of = Won
fastest = Fastest
fewest = Fewest moves
helped-games = { $games ->
    [one] 1 more game was played with help and is not counted here.
   *[other] { $games } more games were played with help and are not counted here.
}
no-games = No game has ended yet.
copied = The numbers are on the clipboard.

## Preferences

settings-window = Preferences – { app-name }
settings-title = Playing and look
tells-lost-about = Otherwise only when no move is left.
finishes-about = When every card is open.
effects-as-computer = As the computer
effects-full = Full
effects-calm = Calm
effects-about = With Calm the cards are at once where they go.

## How to play

learn-title = How to play
learn-window = How to play – { app-name }
learn-keys = Click a card to send it to its best place, or drag it. With the keys: the arrows go from card to card, Enter sends one, and Space picks it up and lays it down.
learn-klondike-build = Build the piles down, in turn red and black. A whole row moves together.
learn-klondike-aces = Free the aces. Each suit goes up from its ace to its king, and all four win.
learn-klondike-kings = Only a king goes on an empty pile.
learn-klondike-stock = Nothing left to move? Turn the stock.
learn-spider-build = Build the piles down, in any suits.
learn-spider-together = Only cards of one suit in a row move together.
learn-spider-runs = A whole suit from king to ace goes away. Eight of them win.
learn-spider-rows = The stock deals a card on each pile, once none is empty.
learn-free-cell-open = Every card is open. Build down, in turn red and black.
learn-free-cell-cells = A cell holds any one card for a while.
learn-free-cell-many = The more cells and piles are empty, the more cards move together.
learn-free-cell-aces = Each suit goes up from its ace. All four win.
learn-tri-peaks-next = Take cards one higher or one lower than the turned one. The colors don’t matter.
learn-tri-peaks-free = A card is free once nothing lies on it. Clear all three peaks to win.
learn-tri-peaks-stock = Nothing fits? Turn a card. The longer your run without one, the better.
learn-pyramid-pairs = Take off two free cards that make thirteen. A jack is 11, a queen 12.
learn-pyramid-kings = A king is thirteen alone.
learn-pyramid-free = A card is free once nothing lies on it. Clear the pyramid to win.
learn-pyramid-stock = The turned card pairs up, too.

## Commands of the window

suits-new-game = New deal
suits-replace-game = New deal
    .title = Give up the game under way and deal a new one
    .card = { $value ->
        [none] Suit Yourself gives up the game under way and deals a new one of the solitaire that shows.
       *[other] Suit Yourself gives up the game under way and deals a new one. Solitaire: { $value }
    }
suits-replace = New game
suits-go-on = Go on
suits-go-on-with = Go on · move { $moves }
    .title = Go on with the game under way
suits-go-home = Home
suits-start-again = Start again
suits-play-today = Today’s deal
suits-move = Play a move
suits-undo = Undo
suits-redo = Redo
suits-go-back-to = Go to a moment of the game
suits-go-back-there = Go back to move { $moment }
    .title = Go back to the last way to win
suits-play-on = Keep playing
suits-hint = Hint
suits-way-back = The way back
suits-finish = Finish
suits-send-on = Send it to its best place
suits-pick-up = Pick it up
suits-show-where = Show where it can go
suits-show-days = Today’s deals…
suits-show-statistics = Statistics…
suits-how-to-play = How to play
suits-show-preferences = Preferences…
suits-understood = Go on after the notice

preferences-kind = Solitaire
preferences-draw = Draw
preferences-deals = Deals
preferences-score = Score
preferences-suits = Suits
preferences-deal = Deal
preferences-any-deal = Any
preferences-cells = Cells
preferences-around = King to ace
preferences-passes = Passes
preferences-back = Backs
preferences-cloth = Cloth
preferences-set-choices = Set the choices for the next game
preferences-four-colors = Four colors
preferences-one-click = One click sends a card to its best place
preferences-tells-lost = Tell me as soon as a game can’t be won
preferences-finishes = Finish by itself
preferences-effects = Effects

book-start-over = Start over…
    .title = Empty all statistics of Suit Yourself
    .confirm = Start the statistics over? The counts, the runs of wins and the days go.
    .card = Suit Yourself empties its statistics: the counts, the runs of wins and the days.
book-holds-games = Games
book-holds-days = Days
wins-of = { $won } of { $played } won
book-query-statistics = The games played and won of each solitaire
suits-query-status = How the game under way stands
suits-query-table = The cards that lie open on the table
suits-query-moves = The moves allowed now

days-choose = Day
days-play = Play
guide-show = Solitaire
statistics-results = Results
statistics-show = Solitaire
statistics-copy-as-text = Copy as text
