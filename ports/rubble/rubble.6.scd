rubble(6) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

rubble - Rubble Rebound, a brick-breaker whose walls stand on something

# SYNOPSIS

*rubble* [_file_...]

# DESCRIPTION

rubble opens a window on the desktop (*desktop*(1)) and plays a
brick-breaker in it. A brick holds while a chain of bricks, edge to edge,
joins it to the top, a side or an iron brick. What is cut loose comes down
as one piece and counts more the larger it is. Each _file_ is a wall that
is added to your own.

It is the bundle *org.dukovo.rubble* of the Dukovo catalog (*bundle*(1)).
It asks to show windows and for nothing else: it has no network and no
files but those in its own folder and those you open or save.

*The journey*
	24 levels in four places: Quarry, Old Town, Glassworks and Summit.
	Any level reached can be started by itself.

*Your walls*
	Walls you build, open or were given. Each has a best score of its
	own; they do not count for the journey.

Clay and sandstone break at one hit, stone and mossy stone at two, glass
lets the ball fly on, and iron never breaks. Capsules fall from broken
bricks: a wider paddle, a slower ball, three balls, a ball that sticks to
the paddle, or a life. A game starts with three lives, and every 10,000
points bring another, up to five. There are three speeds. Help with playing
slows the game, gives more lives, a solid ground or a wider paddle; such
games are listed apart. The game pauses by itself when the window loses the
keyboard or the computer sleeps.

# KEYS

The keys that move the paddle are kept by their place on the keyboard and
can be changed in Preferences.

[[ *Key*
:[ *What it does*
|  Mouse, finger
:  Moves the paddle. A press sends the ball.
|  Left, Right, A, D
:  Move the paddle. With Shift, in small steps.
|  Space, Up
:  Send the ball.
|  P
:  Pauses and goes on.
|  Escape
:  Goes home; the game is kept.
|  Enter
:  Presses the page's main button.
|  Ctrl+R
:  Starts the level or wall again.
|  Ctrl+O
:  Opens wall files.
|  F1
:  Shows how to play.
|  F11
:  Fills the screen, or goes back.

On Your walls, F2 changes the chosen wall, Ctrl+S saves it as a file and
Delete takes it out; Undo brings it back.

In the builder:

[[ *Key*
:[ *What it does*
|  Arrows
:  Go from place to place.
|  Space, a press
:  Lays a brick.
|  Delete, a right press
:  Takes it away.
|  1 to 6
:  Choose the material.
|  M
:  Draws both sides at once.
|  H
:  Shows what holds.
|  Ctrl+Z, Ctrl+Y
:  Undo, redo.
|  F2
:  Names the wall.
|  F5
:  Tries the wall at once.
|  Ctrl+S
:  Saves it as a file.

# WALL FILES

A wall is a text file that ends in _.rubble_, of at most 8 KiB:

```
rubble 1
name: First Arch
place: Quarry

....cccccccc....
....cs....sc....
....ii....ii....
```

After the version, the name (up to 40 letters), the place and an empty line
come up to 14 rows of 16 letters: *c* clay, *s* sandstone, *t* stone, *m*
mossy stone, *g* glass, *i* iron and *.* for no brick. A wall can be saved
while it has a fault, but not played. A file that is not a wall is refused
with the line that is wrong.

# FILES

All of them are in _~/app-data/rubble_, the bundle's own folder, which other
programs do not reach.

_preferences.toml_
	The choices, the keys and the help with playing.

_results.toml_
	Best lists, levels, counts and the last games.

_results.yesterday.toml_
	The results before the day's first change.

_under-way.toml_
	The game under way.

_walls/\*.rubble_
	Your walls, one each, up to 500.

_turn.lock_
	Held locked while a game is played, so that it is in one place at a time.

_turn.asked_
	A request that the holder of the lock let go.

_scores.json_
	The best scores of the earlier version, read once.

A file is written whole. A damaged one is put aside under a name that
says so, such as _results.damaged.toml_, and the game says it.

# EXIT STATUS

0 when the window was closed. 1 if no window can be opened.

# SEE ALSO

*meander*(6), *zappers*(6), *mosaic*(6), *suits*(6), *desktop*(1), *bundle*(1), *dukovo-accessibility*(7)
