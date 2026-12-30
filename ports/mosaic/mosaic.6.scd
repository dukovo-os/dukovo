mosaic(6) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

mosaic - Mine Mosaic, find the mines and uncover a picture

# SYNOPSIS

*mosaic*

# DESCRIPTION

mosaic opens a window on the desktop (*desktop*(1)) with a board of tiles
that hides mines. An open tile shows how many of the eight around it have a
mine. Open every tile that has none, and the picture under the board is
yours; there are 24.

It is the bundle *org.dukovo.mosaic* of the Dukovo catalog (*bundle*(1)).
It asks to show windows and for nothing else: it has no network and no
files but those in its own folder and the pictures you save.

Boards are small (9 by 9, 10 mines), medium (16 by 16, 40), large (30 by
16, 99) or your own size, 5 to 40 across and 5 to 24 down, with a tenth to a
quarter of the tiles mines. *Never a guess*, the first choice, lays a board
that can be cleared by reasoning; *Any board* lays the mines by chance. The
first press opens a clearing.

After a loss, *Why?* shows the safe tile that could have been known and how,
or says that it was bad luck, and *Go on anyway* plays on without a time.
*Today's board* is the same for everybody, and a missed day can be made up
for a week. While another window has the keyboard the clock stands, and
nothing is covered.

# KEYS

The keys that open, flag and go to the next closed tile can be changed in
Preferences.

[[ *Key*
:[ *What it does*
|  Arrows
:  Move the ring. With Ctrl, to the edge.
|  Home, End
:  The ends of the row; with Ctrl, the corners.
|  Space, Enter, a press
:  Opens the tile. On a number with all its flags, opens the rest around it.
|  F, a right press, a long press
:  Flags the tile. F before the ring shows swaps press and right press (flag mode).
|  N, Shift+N
:  The next or earlier closed tile beside an open one.
|  +, -, Ctrl with the wheel
:  Larger or smaller tiles.
|  P
:  Covers the board and stops the clock.
|  Escape
:  Goes home; the board is kept.
|  Ctrl+R
:  Starts this board again.
|  Ctrl+S
:  Saves the picture of a cleared board.
|  F1
:  Shows how to play.
|  F11
:  Fills the screen, or goes back.

# FILES

All of them are in _~/app-data/mosaic_, the bundle's own folder, which other
programs do not reach.

_preferences.toml_
	The choices and the keys.

_results.toml_
	Best times, counts, pictures, days and the last games.

_results.yesterday.toml_
	The results before the day's first change.

_under-way.toml_
	The board under way.

_turn.lock_
	Held locked while a game is played, so that it is in one place at a time.

_turn.asked_
	A request that the holder of the lock let go.

_scores.json_
	The times and counts of the earlier version, read once.

A file is written whole. A damaged one is put aside under a name that
says so, such as _results.damaged.toml_, and the game says it.

# EXIT STATUS

0 when the window was closed. 1 if no window can be opened.

# SEE ALSO

*meander*(6), *rubble*(6), *zappers*(6), *suits*(6), *desktop*(1), *bundle*(1), *dukovo-accessibility*(7)
