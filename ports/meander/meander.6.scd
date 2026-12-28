meander(6) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

meander - a snake game in a window of the desktop

# SYNOPSIS

*meander* [*--seed* _number_]

*meander* *--help* | *--version*

# DESCRIPTION

meander shows a window in the desktop (*desktop*(1)) and plays a snake
game in it. The snake moves one cell at a time and grows by one for
each piece of food it eats, worth 10 points. The game ends when its
head hits a wall or its own body. The head may move into the cell the
tail leaves on the same move. The first move waits for the first turning
key, so that nobody crashes while reaching for the keyboard. Up to two
turns wait for the next moves, so a quick turn up and then left is not
lost; a turn that would send the snake back onto itself is ignored.

It is the bundle *org.dukovo.meander* of the Dukovo catalog
(*bundle*(1)). Its command runs in the bundle's sandbox with one
permission, to show windows. It has no network and no files but its own
folder, where it keeps its best scores.

There are two ways to play, chosen in the menu the program opens on.

*Classic*
	One board and one snake. The speed starts at 6 moves a second
	(Relaxed), 9 (Normal) or 13 (Fast), and rises by one every 5 food,
	up to 10, 15 or 20. The edges are walls, which end the game, or wrap
	around, so that the snake comes back in on the other side; a dashed
	line marks an edge that can be crossed. The board is Small (20 by 14
	cells), Medium (28 by 20) or Large (40 by 28).

*Mazes*
	A run of ten mazes, played in order. Eating 12 food clears a maze
	and starts the next. A run has 3 tries: a crash costs one and starts
	the maze over from its start, and with none left the run ends. The
	speed starts as chosen and rises by one every 4 food. The score
	carries through the run: 10 points a food, 50 points times the
	maze's number for clearing it, and 500 more for clearing all ten.
	The run can start at any maze reached before.

The window follows the desktop's scheme, dark, light or high contrast,
and the cells stay whole pixels at any size of the window. The game
pauses by itself when the window loses the keyboard, is minimized, or
the window server is gone. A screen reader reads the menu as groups of
choices and is told of the start, each speed step, a crash and its
cause, a cleared maze, the final score and a new best.

# OPTIONS

*--seed* _number_
	Makes the food fall the same way in every game of the run, whatever
	the machine. The number is a whole number from 0.

*--help*
	Says how meander is used.

*--version*
	Says which version of the bundle this is.

# KEYS

In the menu, *Up* and *Down* move between the rows, *Left* and *Right*
change the choice in the row, and *Enter* plays; on *Quit* it ends the
program. The mouse works the menu too: a click on a choice chooses it,
on *Play* plays and on *Quit* quits.

In a game:

*Arrow keys*, *W A S D*, *number pad 8 4 6 2*
	Turn the snake. The keys are read by their place on the keyboard, so
	W A S D are under the same fingers on a French or a German layout.

*Space*
	Pauses, and goes on.

*Esc*
	Pauses; in a pause, goes back to the menu, keeping the score if it
	is a best.

*L*
	Says where the food is, as "Food 4 right, 2 up. Wall 6 ahead.",
	through the screen reader.

*F11*
	Fills the screen, or goes back to the window.

On the card that ends a game, a try or a maze, *Enter* does what its
first button says (play again, try again, next level) and *Esc* goes
back to the menu. The buttons can be clicked as well.

The close button and *Alt+F4* close the window, and so do SIGINT and
SIGTERM; the scores are saved first.

# SCORES AND CHOICES

meander keeps what it remembers in
_~/app-data/meander/scores.json_: a best score for each of
the 18 combinations of speed, edges and board in Classic, a best score
for each speed in Mazes, the furthest maze reached, and the choices the
menu last had, which are the choices it opens on.

Each save reads the file again before it writes it, and keeps the
higher of each score and of the furthest maze, so two copies of meander
running at once lose nothing. A save writes a new file and renames it
over the old one, so a file is whole or not changed. The choices are
those of the copy that saves last.

A file that cannot be read is renamed to _scores.json.bad_ beside it,
meander says so once on its standard error, and it starts with no
scores. If the scores seem to have vanished, look for that file.

# ENVIRONMENT

*WAYLAND_DISPLAY*
	The desktop's socket, which the desktop sets for a program of a
	bundle that has the permission to show windows (*desktop*(1)).

*HOME*
	The folder the scores are kept in: the bundle's own folder, which
	meander finds at _~/app-data/meander_. The system keeps it at
	_/users/.app-data/NUMBER/meander_, for the person of that number, out
	of other programs' reach (*radix-files*(7)).

# FILES

_~/app-data/meander/scores.json_
	The scores and the last choices.

_~/app-data/meander/scores.json.bad_
	A scores file that could not be read.

_/system/resources/fonts/_
	The typefaces the words are written in. Where they are not
	installed, the consoles' letters are used.

# EXIT STATUS

0 when the window was closed or the program quit from its menu. 1, with
the reason on standard error, if there is no desktop to show a window
in, the window server went and none came in its place, or there is no
folder to keep the scores in. 2 for an option meander does not know.

# EXAMPLES

Install it, and start the desktop with it:

```
bundle install meander
desktop meander
```

A game in which the food falls the same way every time:

```
meander --seed 7
```

# SEE ALSO

*rubble*(6), *zappers*(6), *mosaic*(6), *suits*(6), *desktop*(1), *bundle*(1), *dukovo-accessibility*(7)
