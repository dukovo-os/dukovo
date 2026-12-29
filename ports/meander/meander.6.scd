meander(6) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

meander - Meander, a snake game in a garden at night

# SYNOPSIS

*meander*

*meander* [*--text*] [*--plain*] [*--seed* _number_]

*meander* *--help* | *--version*

# DESCRIPTION

meander leads a snake through a garden: the snake grows with each berry, a
flower opens where it ate, and the game ends when it hits a wall or a
body. Without an option it opens a window on the desktop (*desktop*(1)).
With any option, or where no window can open, it plays in the terminal.
Both have the same choices, results and game under way, and a game is in
one place at a time.

It is the bundle *org.dukovo.meander* of the Dukovo catalog (*bundle*(1)).
It asks to show windows and for nothing else: it has no network and no
files but those in its own folder and the pictures you save.

*Classic*
	One garden for as long as you last: small, medium or large, with
	walls or edges that wrap around, at three speeds, which rise every
	five berries. After every fifth berry a golden one comes for a
	short while, worth more the sooner it is eaten.

*Mazes*
	Twenty, in four gardens of five: hedges; water with bridges; gates
	and one-way turnstiles; and night, where only what lies near a light
	shows. Any maze reached can be started.

*Today's garden*
	The same one for everybody, set by the date. A missed day can be
	made up for a week.

*Two players*
	Two snakes at one keyboard, best of three rounds.

Help with playing makes the game slower, gives a maze more tries, lets
walled sides lead round or holds the snake before a crash. Games played
with help are listed apart from the best ones. The window pauses by itself
when it loses the keyboard; the snake then waits for the next turn.

# OPTIONS

*--text*
	Plays in the terminal, also on a console or over SSH. The terminal
	must be at least 58 columns wide, and larger for a larger garden.

*--plain*
	Plays in lines that are typed and printed, for a screen reader or a
	terminal that cannot move its cursor.

*--seed* _number_
	Lays the berries of games in the terminal the same way every time.

*--help*
	Says how meander is used.

*--version*
	Says which version it is.

# KEYS

In the window. The keys that steer are kept by their place on the keyboard
and can be changed in Preferences.

[[ *Key*
:[ *What it does*
|  Arrows, W A S D, number pad 8 4 6 2
:  Turn the snake. For two, W A S D turn Leaf and the arrows River.
|  A press in the garden
:  Turns the snake toward the pointer.
|  Space, P
:  Pause and go on.
|  L
:  Says where the berry is and what is ahead.
|  Escape
:  Goes home; the game is kept.
|  Enter
:  Presses the page's main button.
|  Ctrl+R
:  Starts again.
|  Ctrl+S
:  Saves the garden as a picture.
|  F1
:  Shows how to play.
|  F11
:  Fills the screen, or goes back.

In a terminal:

[[ *Key*
:[ *What it does*
|  Arrows, w a s d, 8 4 6 2
:  Turn. For two, w a s d turn Leaf and the arrows River.
|  Space
:  Pauses and goes on.
|  l
:  Says where the berry is and what is ahead.
|  Enter
:  Starts, goes on, plays again.
|  Escape
:  Goes home; the game is kept.
|  s
:  On the home page, the statistics.
|  ?
:  Shows the keys.
|  q
:  On the home page, ends the program. So does Ctrl+C anywhere.

With *--plain* the commands are *up*, *down*, *left*, *right* (a number
after one moves that far), an empty line, *where*, *status*, *go*, *new*
(*new classic*, *new mazes*, *new today*), *pause*, *statistics*, *help*
and *quit*.

# ENVIRONMENT

*NO_COLOR*
	Set and not empty, the game in a terminal is drawn without color.

*TERM*
	With *dumb*, only *--plain* plays.

# FILES

All of them are in _~/app-data/meander_, the bundle's own folder, which other
programs do not reach.

_preferences.toml_
	The choices, the keys and the help with playing.

_results.toml_
	Best lists, days, counts and the last games.

_results.yesterday.toml_
	The results before the day's first change.

_under-way.toml_
	The game under way.

_turn.lock_
	Held locked while a game is played, so that it is in one place at a time.

_turn.asked_
	A request that the holder of the lock let go.

_scores.json_
	The best scores of the earlier version, read once.

A file is written whole. A damaged one is put aside under a name that
says so, such as _results.damaged.toml_, and the game says it.

# EXIT STATUS

0 after the game is left. 1 when it cannot run, with the reason on
standard error. 2 for an option meander does not take.

# EXAMPLES

Install it and play in the desktop, or over SSH:

```
bundle install meander
desktop meander
meander --text
```

# SEE ALSO

*rubble*(6), *zappers*(6), *mosaic*(6), *suits*(6), *desktop*(1), *bundle*(1), *dukovo-accessibility*(7)
