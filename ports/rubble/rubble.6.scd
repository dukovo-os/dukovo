rubble(6) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

rubble - Rubble Rebound, a brick-breaker in a window of the desktop

# SYNOPSIS

*rubble* [*--seed* _number_]

*rubble* *--help* | *--version*

# DESCRIPTION

rubble shows a window in the desktop (*desktop*(1)) and plays a
brick-breaker in it. A paddle runs along the bottom of the field, a ball
bounces off the walls, the bricks and the paddle, and a level is cleared
when every brick that can break is gone. A ball that gets past the paddle
costs a life. Each life starts with the ball resting on the paddle, and
it waits there until it is launched, so that nobody loses a life while
reaching for the mouse.

It is the bundle *org.dukovo.rubble* of the Dukovo catalog
(*bundle*(1)). Its command runs in the bundle's sandbox with one
permission, to show windows. It has no network and no files but its own
folder, where it keeps its best scores.

Where the ball meets the paddle sets its angle: straight up at the
middle, and up to 60 degrees to either side at the ends. The ball never
travels flatter than 20 degrees from level. Its speed rises by 4% every
8 paddle hits, up to twice the speed it started at, and starts over with
each life and each level. The speed chosen in the menu sets where it
starts: 300 units a second (Relaxed), 380 (Normal) or 460 (Fast). The
field is 728 units wide and 560 high, and is scaled to fill the window.

A game starts with 3 lives, and a life more comes at every 10,000
points, up to 5. A brick that is hit scores 10 points, a cleared level
its number times 100, a caught capsule 50, and each life left when the
last level falls 50.

## Levels

There are 20 levels, in four sets of five that each bring in one idea.

*Foundations* (1 to 5)
	Plain bricks in shapes: an arch, a diamond, steps, a wave, a ring.

*Masonry* (6 to 10)
	Tough bricks, which take two hits, and hard ones, which take three.
	They show their strength by frames inside their edge and by cracks
	after each hit, never by color alone.

*Ironwork* (11 to 15)
	Steel bricks, which never break and do not count toward clearing a
	level. They turn the ball and make gaps to aim through.

*Rubble* (16 to 20)
	Everything together, in denser walls, with bricks that always drop a
	capsule.

Each level has two colors of its own, and its bricks blend from one to
the other across the wall. A game can start at any level already
reached at the chosen speed, with 3 lives and no score carried in.

## Capsules

A brick that breaks drops a capsule 1 time in 7, and a capsule brick
always does. At most 2 capsules fall at once. The paddle catches one for
its effect; a missed one is gone.

*Wide*
	The paddle is half again as wide for 20 seconds.

*Easy*
	The ball slows to 70% of its speed for 15 seconds.

*Triple*
	Each ball in play splits into three, to 9 balls at most.

*Catch*
	For 20 seconds the ball rests on the paddle where it lands, until it
	is launched again.

*Life*
	One more life, to 5 at most.

The timed effects show as bars that run down in the status strip.
Catching the same capsule again starts its time over. Losing a life ends
every effect.

# OPTIONS

*--seed* _number_
	Makes the capsules drop the same way in every game of the run,
	whatever the machine. The number is a whole number from 0.

*--help*
	Says how rubble is used.

*--version*
	Says which version of the bundle this is.

# CONTROLS

The game plays with a mouse or a touchpad, with the keyboard alone, or
with both at once.

*Move the paddle*
	Move the mouse or touchpad left and right, or press *Left* and
	*Right*, or *A* and *D*. Hold *Shift* for slow, fine moves.

*Launch, or send on a caught ball*
	Click, or press *Space*.

*Pause, and go on*
	*P* or *Esc*; or the *Go on* button of the Paused card.

*Full screen, and back*
	*F11*.

*In the menu*
	Click a row or a choice. *Up* and *Down* pick a row, *Left* and
	*Right* change it, and *Enter* plays.

The keys are read by their place on the keyboard, so *A* and *D* are
under the same fingers on a French or a German layout. The keyboard
paddle reaches 900 units a second in an eighth of a second and stops the
moment its key comes up, so short taps make small moves.

While a ball is in play, the pointer is held inside the window and
hidden, and the paddle follows the mouse's own motion, so a fast swipe
never leaves the window. Pausing, the menu, or another window taking the
keyboard lets the pointer go.

The menu has Start at (a click on it goes to the next level reached),
Speed (Relaxed, Normal, Fast), Shards (On or Off, for the bursts of
shards when a brick breaks), *Play* and *Quit*, with the best score and
the furthest level for the chosen speed under them. On *Quit* *Enter*
ends the program.

Each card shows with the keyboard on its first button. *Left*, *Right*
and *Tab* move it between the card's two buttons, and *Enter* or *Space*
presses the one that has it. On the Paused card, *P* and *Esc* go on. On
the card of a cleared level or of a game that ended, *Esc* goes back to
the menu. The buttons can be clicked as well. After the last level, a card
with *Finish* shows before the final score.

The close button and *Alt+F4* close the window, and so do SIGINT and
SIGTERM; the scores are saved first. The game pauses by itself when the
window loses the keyboard, is minimized, the pointer is taken from it
while a ball is in play, or the window server is gone.

The window follows the desktop's scheme, dark, light or high contrast.
High contrast draws with whole colors only: no glow, no gradients and no
fading shards. A screen reader reads the menu as groups of choices, and
is told of each level's start and name, a pause, a life lost and the
lives left, a capsule caught, a cleared level, the final score and a new
best; it is not told of every brick.

# SCORES AND CHOICES

rubble keeps what it remembers in
_~/app-data/rubble/scores.json_: for each speed the best
score and the furthest level reached, and the choices the menu last
had, which are the choices it opens on.

Each save reads the file again before it writes it, and keeps the
higher of each score and of each furthest level, so two copies of rubble
running at once lose nothing. A save writes a new file and renames it
over the old one, so a file is whole or not changed. The choices are
those of the copy that saves last.

A file that cannot be read is renamed to _scores.json.bad_ beside it,
rubble says so once on its standard error, and it starts with no scores.
If the scores seem to have vanished, look for that file. A save that
fails is also said once, and the game goes on.

# ENVIRONMENT

*WAYLAND_DISPLAY*
	The desktop's socket, which the desktop sets for a program of a
	bundle that has the permission to show windows (*desktop*(1)).

*HOME*
	The folder the scores are kept in: the bundle's own folder, which
	rubble finds at _~/app-data/rubble_. The system keeps it at
	_/users/.app-data/NUMBER/rubble_, for the person of that number, out
	of other programs' reach (*radix-files*(7)).

# FILES

_~/app-data/rubble/scores.json_
	The scores and the last choices.

_~/app-data/rubble/scores.json.bad_
	A scores file that could not be read.

_/system/resources/fonts/_
	The typefaces the words are written in. Where they are not
	installed, the consoles' letters are used.

# EXIT STATUS

0 when the window was closed or the program quit from its menu. 1, with
the reason on standard error, if there is no desktop to show a window
in, the window server went and none came in its place, or there is no
folder to keep the scores in. 2 for an option rubble does not know.

# EXAMPLES

Install it, and start the desktop with it:

```
bundle install rubble
desktop rubble
```

A game in which the capsules drop the same way every time:

```
rubble --seed 7
```

# SEE ALSO

*meander*(6), *zappers*(6), *mosaic*(6), *suits*(6), *desktop*(1), *bundle*(1), *dukovo-accessibility*(7)
