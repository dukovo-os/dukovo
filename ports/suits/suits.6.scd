suits(6) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

suits - Suit Yourself, five solitaires with one deck

# SYNOPSIS

*suits*

# DESCRIPTION

suits opens a window on the desktop (*desktop*(1)) and plays solitaire in it.

It is the bundle *org.dukovo.suits* of the Dukovo catalog (*bundle*(1)).
It asks to show windows and for nothing else: it has no network and no
files but those in its own folder.

*Klondike*
	Turns one card or three. Deals that can be won, the first choice, or
	any deal. Standard points, or none.

*Spider*
	One, two or four suits.

*FreeCell*
	Deals 1 to 999,999, the same everywhere, with four, three or two
	cells.

*TriPeaks*
	King and ace may join up, or not.

*Pyramid*
	One pass through the stock, three or any number.

Each keeps its own game under way. There is a deal of the day, and a missed
one can be made up for a week. Cards are dragged, or pressed once to go to their best place. The
way back is a line of the whole game under the table: any moment of it can
be shown and gone back to. When no move is left that changes anything, the
game says so and offers the last moment it can be won from. *Hint* shows a
move. Games in which such help was taken are listed apart. There are four
cloths, four backs and two or four colors of suits. While another window has
the keyboard the clock stands.

# KEYS

[[ *Key*
:[ *What it does*
|  Arrows, number pad
:  Go from card to card.
|  Home, End
:  The first and last card of the row.
|  Enter, a press
:  Sends the card to its best place.
|  Space
:  Picks the card up; again, lays it down.
|  Escape
:  Puts the held cards back, leaves the way back, or goes home.
|  Ctrl+Z
:  Undo.
|  Ctrl+Y, Ctrl+Shift+Z
:  Redo.
|  H
:  Shows a move.
|  B
:  The way back; then Left and Right go through the moves.
|  Ctrl+R
:  Starts the deal again.
|  F1
:  Shows how each solitaire is played.
|  F11
:  Fills the screen, or goes back.

# FILES

All of them are in _~/app-data/suits_, the bundle's own folder, which other
programs do not reach.

_preferences.toml_
	The choices and the look.

_results.toml_
	Counts, days and the last games.

_results.yesterday.toml_
	The results before the day's first change.

_under-way.toml_
	The games under way.

_turn.lock_
	Held locked while a game is played, so that it is in one place at a time.

_stats.json_
	The counts of the earlier version, read once.

A file is written whole. A damaged one is put aside under a name that
says so, such as _results.damaged.toml_, and the game says it.

# EXIT STATUS

0 when the window was closed. 1 if no window can be opened.

# SEE ALSO

*meander*(6), *rubble*(6), *zappers*(6), *mosaic*(6), *desktop*(1), *bundle*(1), *dukovo-accessibility*(7)
