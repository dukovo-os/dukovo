zappers(6) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

zappers - Zenith Zappers, a shooter in a window of the desktop

# SYNOPSIS

*zappers* [*--seed* _number_]

*zappers* *--help* | *--version*

# DESCRIPTION

zappers shows a window in the desktop (*desktop*(1)) and plays a vertical
shooter in it. A ship runs along the bottom of the field and fires bolts
upward. Drones fly in from above in waves, take their places in a
formation and dive at the ship from it; a stage is cleared when every
drone is down. A drone or a shot that touches the ship's core costs a
life, and the ship comes back protected for two seconds. A game starts with 3 lives, and a life more
comes at 15,000 points and then every 40,000, up to 5.

It is the bundle *org.dukovo.zappers* of the Dukovo catalog
(*bundle*(1)). Its command runs in the bundle's sandbox with one
permission, to show windows. It has no network and no files but its own
folder, where it keeps its scores.

There are 20 stages, each with its own name and formation. After the
20th they come round again, a step harder each round for two rounds. A
stage cleared pays a bonus for its accuracy, and a stage cleared without
losing a life pays another. A game can start at stage 1, or at
the stage after a boss already beaten at the chosen speed: 6, 11 or 16.
The speed (Relaxed, Normal, Fast) sets how fast the drones fly and shoot.

## Drones

*Dart*
	A chevron that dives fast and nearly straight, with one shot.

*Kite*
	A diamond with a tail that weaves as it dives, with two shots.

*Seed*
	A pod, from stage 11, that splits into two Darts when it is shot down.

*Prism*
	A hexagon that takes two hits, showing a frame at first and a crack
	after the first hit. It stops halfway down its dive to fire a fan of
	three shots.

A drone shot down while diving scores twice what it scores in the
formation.

## Capsules

A downed drone sometimes drops a capsule, and at most 2 fall at once. The
ship catches one for its effect, for 50 points; a missed one is gone.

*Twin shot*, *Fan shot* and *Rapid fire*
	Two bolts side by side, three in a fan, or a faster fire, each for a
	time shown as a bar in the status strip.

*Shield*
	One hit does no harm.

*Extra life*
	One more life, to 5 at most.

## Bosses

Stages 5, 10, 15 and 20 are bosses: the Lantern, the Loom, the Orrery and
the Zenith. Each is made of parts that are shot down one by one, and a
part about to fire brightens steadily first, so that it can be seen
coming. The status strip shows the boss's name, a bar for its strength
and a notch for each part. Losing a part is said to a screen reader, and
the beaten boss opens the next stage to start at.

# OPTIONS

*--seed* _number_
	Makes the drones' paths and the capsules drop the same way in
	every game of the run, whatever the machine. The number is a whole
	number from 0.

*--help*
	Says how zappers is used.

*--version*
	Says which version of the bundle this is.

# CONTROLS

*Move the ship*
	*Left* and *Right*, or *A* and *D*; or, while the pointer is held,
	move the mouse or touchpad. Hold *Shift* for slow, fine moves.

*Fire*
	Hold *Space*, or the mouse button.

*Pause, and go on*
	*P* or *Esc*; or the *Go on* button of the Paused card.

*Full screen, and back*
	*F11*.

*In the menu*
	Click a row or a choice. *Up* and *Down* pick a row, *Left* and
	*Right* change it, and *Enter* plays.

The keys are read by their place on the keyboard. While a stage is in
play, the pointer is held inside the window and hidden, and the ship
follows the mouse's own motion, so a fast swipe never leaves the window.
Pausing, a card, the menu, or another window taking the keyboard lets the
pointer go. The game pauses by itself when the window loses the keyboard,
is minimized, the pointer is taken from it while in play, or the window
server is gone.

The menu has *Play*, Start at, Speed, Effects (Full or Calm: Calm has no
bursts of shards and keeps the stars still) and *Quit*, with the best
score and the furthest stage for the chosen speed under them. Each card
shows with the keyboard on its first button; *Left*, *Right* and *Tab*
move between its buttons, and *Enter* or *Space* presses one. The window
follows the desktop's scheme; high contrast draws with whole colors only.

# SCORES AND CHOICES

zappers keeps what it remembers in
_~/app-data/zappers/scores.json_: for each speed the best
score and the furthest stage reached, and the choices the menu last had.
Each save reads the file again and keeps the higher of each, so two
copies running at once lose nothing; a save writes a new file and renames
it over the old. A file that cannot be read is renamed to
_scores.json.bad_ beside it, and zappers says so once on its standard
error and starts with no scores.

# ENVIRONMENT

*WAYLAND_DISPLAY*
	The desktop's socket, which the desktop sets for a program of a
	bundle that has the permission to show windows (*desktop*(1)).

*HOME*
	The folder the scores are kept in: the bundle's own folder, which
	zappers finds at _~/app-data/zappers_. The system keeps it at
	_/users/.app-data/NUMBER/zappers_, for the person of that number, out
	of other programs' reach (*radix-files*(7)).

# EXIT STATUS

0 when the window was closed or the program quit from its menu. 1, with
the reason on standard error, if there is no desktop to show a window in,
the window server went and none came in its place, or there is no folder
to keep the scores in. 2 for an option zappers does not know.

# SEE ALSO

*meander*(6), *rubble*(6), *mosaic*(6), *suits*(6), *desktop*(1), *bundle*(1), *dukovo-accessibility*(7)
