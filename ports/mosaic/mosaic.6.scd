mosaic(6) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

mosaic - Mine Mosaic, a mine-finding puzzle in a window of the desktop

# SYNOPSIS

*mosaic* [*--seed* _number_]

*mosaic* *--help* | *--version*

# DESCRIPTION

mosaic shows a window in the desktop (*desktop*(1)) and plays a
mine-finding puzzle in it. A board of tiles hides mines. Uncover every
tile that holds none. An open tile shows how many of the tiles around it
hold a mine, and a flag marks a tile you know to hold one. Uncovering a
mine ends the game.

It is the bundle *org.dukovo.mosaic* of the Dukovo catalog
(*bundle*(1)). Its command runs in the bundle's sandbox with one
permission, to show windows. It has no network and no files but its own
folder, where it keeps its times.

The sizes are Small (9 by 9 tiles, 10 mines), Medium (16 by 16, 40
mines), Large (30 by 16, 99 mines) and Custom, a width of 8 to 40, a
height of 8 to 24 and a number of mines of your own.

There are two kinds of board. *Classic* lays its mines at random after
your first uncover, never on the first tile or the tiles around it, so
that the first uncover opens a region. *No-guess*, the kind a new player
gets, is laid the same way and then checked: the game plays it through
with logic alone, from that first region, and lays it again until logic
finishes it. It promises that every board can be cleared without a
guess, by the numbers and the count of mines left. It does not promise
that the logic is easy. Custom boards of No-guess have fewer mines than
Classic ones can have, and the menu stops at what a board can hold.

A game ends when every safe tile is open, with the time on a card, or
when a mine is uncovered. A lost game can be tried again on the same
board, which opens its first region again. Such a replay keeps no time.

# OPTIONS

*--seed* _number_
	Lays the boards the same way in every game of the run, whatever the
	machine. The number is a whole number from 0.

*--help*
	Says how mosaic is used.

*--version*
	Says which version of the bundle this is.

# CONTROLS

The game plays with a mouse, with the keyboard alone, or with both at
once. The keyboard has a cursor, a ring on one tile, which the mouse
moves too.

*Move the cursor*
	The arrow keys, or *W*, *A*, *S* and *D*. *Home* and *End* go to the
	ends of the row.

*Uncover*
	*Space* or *Enter*, or a left click. On an open number, it clears
	the tiles around it that are not flagged, if as many tiles around it
	are flagged as it counts. A wrong flag then loses the game.

*Flag*
	*F*, or a right click.

*Clear around a number*
	A middle click.

*New board*
	*N*.

*Pause, and go on*
	*P*; or the *Go on* button of the Paused card. The board is covered
	while paused and the clock stops.

*Menu, and back*
	*Esc*, or the *Menu* button in the strip.

*Full screen, and back*
	*F11*.

The keys are read by their place on the keyboard, so *W*, *A*, *S* and
*D* are under the same fingers on a French or a German layout.

The menu has Size, with Wide, High and Mines under it for Custom, Boards
(Classic or No-guess) and Effects (Full or Calm), then the best times
for the chosen size and kind, then *New board* and *Quit*. *Up* and
*Down* pick a row, *Left* and *Right* change it, and with *Shift* held
they change Custom's numbers by ten. *Home* and *End* take such a number
to its least and its most. Changing the size or the kind starts a new
board; changing Custom's numbers does so when the menu closes. A row's
choices can be clicked as well.

Each card shows with the keyboard on its first button. *Left*, *Right*
and *Tab* move it between the card's buttons, and *Enter* or *Space*
presses the one that has it. On the Paused card, *P* and *Esc* go on. On
the other cards, *Esc* opens the menu. The buttons can be clicked as
well.

The close button and *Alt+F4* close the window, and so do SIGINT and
SIGTERM; the times are saved first. The game pauses by itself when the
window loses the keyboard, is minimized, or the window server is gone.

The window follows the desktop's scheme, dark, light or high contrast.
It opens at the size that fits the last board, with 28 units to a tile;
in a larger window the tiles grow, and in a smaller one they shrink to
20 units at the least. High contrast draws with whole colors only: no
gloss, no gradients. Effects *Full* lifts the tiles an uncover opens
away from the click, and sends one soft band of light across a cleared
board, each in under a second; *Calm* shows neither. A screen reader
reads the menu as groups of choices, and is told the tile under the
cursor as it moves, how many tiles an uncover opened, the mines left
after a flag, a pause, a loss, and a win with its time. It is never told
what a hidden tile holds.

# TIMES AND CHOICES

mosaic keeps what it remembers in
_~/app-data/mosaic/scores.json_: for each of Small, Medium
and Large, in each kind of board, the five best times with their dates,
and the games won and played, and the choices the menu last had, which
are the choices it opens on. Custom boards keep no times.

The clock counts from the first uncover and stops while the game is
paused, won or lost. A board tried again keeps no time, and is not
counted as another game.

Each save reads the file again before it writes it, and keeps the union
of the two lists of times, five at most, and the higher of each count,
so two copies of mosaic running at once lose nothing. A save writes a
new file and renames it over the old one, so a file is whole or not
changed. The choices are those of the copy that saves last.

A file that cannot be read is renamed to _scores.json.bad_ beside it,
mosaic says so once on its standard error, and it starts with no times.
If the times seem to have vanished, look for that file. A save that
fails is also said once, and the game goes on.

# ENVIRONMENT

*WAYLAND_DISPLAY*
	The desktop's socket, which the desktop sets for a program of a
	bundle that has the permission to show windows (*desktop*(1)).

*HOME*
	The folder the times are kept in: the bundle's own folder, which
	mosaic finds at _~/app-data/mosaic_. The system keeps it at
	_/users/.app-data/NUMBER/mosaic_, for the person of that number, out
	of other programs' reach (*radix-files*(7)).

# EXIT STATUS

0 when the window was closed or the program quit from its menu. 1, with
the reason on standard error, if there is no desktop to show a window
in, the window server went and none came in its place, or there is no
folder to keep the times in. 2 for an option mosaic does not know.

# SEE ALSO

*meander*(6), *rubble*(6), *zappers*(6), *suits*(6), *desktop*(1), *bundle*(1), *dukovo-accessibility*(7)
