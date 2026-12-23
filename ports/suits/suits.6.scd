suits(6) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

suits - Suit Yourself, five solitaire games in a window of the desktop

# SYNOPSIS

*suits* [*--seed* _number_]

*suits* *--help* | *--version*

# DESCRIPTION

suits shows a window in the desktop (*desktop*(1)) and plays five
solitaire games in it. The menu has a tile for each game with its
statistics, the choices of the game picked, and the choices all games
share: the card back (Tide, Ember or Slate), a four-color deck, and
animations on or off.

*Klondike*
	Seven columns build down in alternating colors, and only a king goes
	to an empty column. The stock turns one or three cards at a time to
	the waste, and takes the waste back when it is empty. Four
	foundations build up by suit from the ace. Winnable deals only, on
	by default, makes a game one that can be won: a deal is shuffled
	again until a search finds a win. The score is 10 for a card to a
	foundation, with smaller points for other moves, or none at all. A
	win after more than 30 seconds adds 700,000 divided by the seconds.

*Spider*
	Ten columns of two decks, with one, two or four suits. A column
	builds down whatever the suit, and only a run of one suit moves
	together. The stock deals a row, one card to each column, when no
	column is empty. A run from king to ace leaves the table.

*FreeCell*
	Eight columns, all face up, with four, three or two free cells. A
	column builds down in alternating colors, and any card may go to an
	empty column. Every deal has a number from 1 to 1,000,000, and the
	same number is the same deal everywhere. The number is chosen in
	the menu with *Left* and *Right* or its *Less* and *More* choices.

*TriPeaks*
	Twenty-eight cards in three overlapping peaks of 3, 6, 9 and 10
	cards a row. A card is free when no card lies over it, and the
	bottom row starts face up. A free card goes to the waste when its
	rank is one above or below the waste's top card; the choice *Wrap
	king and ace*, on by default, makes a king and an ace neighbors.
	The stock turns one card to the waste and is not dealt again. Each
	card played scores the length of the run since the stock was last
	turned, 1, 2, 3 and so on, a peak's top card adds 15, and the third
	adds 30 more. It is won when the peaks are cleared and lost when no
	card can be played and the stock is empty.

*Pyramid*
	Twenty-eight cards face up in a pyramid of seven rows. Two free
	cards, with no card over them, whose values add up to 13 (ace 1,
	jack 11, queen 12) are removed together, and a free king alone. The
	top card of the waste is free too. The stock turns one card to the
	waste, and the waste goes back to the stock when it is empty, as
	often as the choice *Passes* allows: one, three (the default) or
	unlimited. A pair or a king scores 5, a row cleared 25, and the
	whole pyramid 500. It is won when the pyramid is cleared and lost
	when no move can help.

When every card is face up and the stock is empty in Klondike, Spider
or FreeCell, the rest goes to the foundations by itself. On a win the
four kings rise and line up in those games, and a card shows the time,
the moves, the score, the streak and any new best. Any key skips the
kings.

It is the bundle *org.dukovo.suits* of the Dukovo catalog (*bundle*(1)).
Its command runs in the bundle's sandbox with one permission, to show
windows. It has no network and no files but its own folder.

# OPTIONS

*--seed* _number_
	Shuffles the first deal from this number, so that it is the same
	on every machine. The number is a whole number from 0.

*--help*
	Says how suits is used.

*--version*
	Says which version of the bundle this is.

# CONTROLS

*Move the cursor*
	The arrows, or *Home* and *End*. *Up* and *Down* in a column choose
	how many face-up cards to take.

*Pick up, and put down*
	*Space*. While cards are held, the piles that take them are
	outlined and the cursor goes between those piles only. In TriPeaks
	*Space* or *Enter* plays the card at the cursor to the waste. In
	Pyramid they hold the card, a second card that makes 13 takes both,
	a king is taken at once, and *Esc* lets go of the card.

*Move with the mouse*
	Drag the cards, or click a card and then a pile.

*Send a card to its foundation*
	*Enter*, a double click, or the right button.

*Turn the stock, or deal a row*
	*S*, or a click on the stock.

*Undo and redo*
	*Ctrl+Z* and *Ctrl+Y*, or the strip's buttons.

*Hint*
	*H*. It says the move and puts the cursor on it.

*New deal, and restart this deal*
	*Ctrl+N* and *Ctrl+R*. Each asks first when the game has moves.

*Read the table*
	*T* the table, *F* the foundations, *W* the waste or the free cells.

*Pause, the menu, full screen*
	*P*, *Esc* and *F11*.

The timer in the strip and the move count wait while the game is paused.
The game pauses by itself when the window loses the keyboard or is
minimized. High contrast draws with whole colors only. A screen reader
hears the cursor's pile, each move and each hint, and the name of every
card that is face up; a face-down card is only counted.

# FILES

_~/app-data/suits/stats.json_
	The statistics for each game and choice (played, won, the streaks,
	the best time and the fewest moves) and the choices the menu last
	had. A save keeps the larger counts and the better bests of this
	file and what it finds there.

_~/app-data/suits/game.json_
	The game under way: its deal, the moves made, the moves that can be
	redone and the time so far. It is written when the window closes,
	loses the keyboard or goes to the menu, emptied when the game ends,
	and played again through the rules at the start. The copy saved last
	is kept.

A file that cannot be read is renamed with *.bad* added, suits says so
once on its standard error, and it starts afresh.

# ENVIRONMENT

*WAYLAND_DISPLAY*
	The desktop's socket, which the desktop sets for a program of a
	bundle that has the permission to show windows (*desktop*(1)).

*HOME*
	The bundle's own folder, which suits finds at _~/app-data/suits_.
	The system keeps it at _/users/.app-data/NUMBER/suits_, for the
	person of that number, out of other programs' reach
	(*radix-files*(7)).

# EXIT STATUS

0 when the window was closed or the program quit from its menu. 1, with
the reason on standard error, if there is no desktop to show a window
in or no folder to keep the files in. 2 for an option suits does not
know.

# SEE ALSO

*meander*(6), *rubble*(6), *zappers*(6), *mosaic*(6), *desktop*(1), *bundle*(1), *dukovo-accessibility*(7)
