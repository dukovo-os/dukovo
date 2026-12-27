zappers(6) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

zappers - Zenith Zappers, a shooter under a sky of constellations

# SYNOPSIS

*zappers*

# DESCRIPTION

zappers opens a window on the desktop (*desktop*(1)) and plays a shooter in
it. Drones fly in as the stars of a constellation and dive at your ship,
which moves freely in the lower part of the field; only its bright core can
be hit. A stage is cleared when the last drone is gone, and its figure then
stands in your sky, in gold if no ship was lost.

It is the bundle *org.dukovo.zappers* of the Dukovo catalog (*bundle*(1)).
It asks to show windows and for nothing else: it has no network and no
files but those in its own folder.

There are 20 stages, a boss on every fifth: the Lantern, the Loom, the
Orrery and the Zenith. A game starts after the last boss beaten, or at the
first star, and any stage reached can be played by itself. After the
twentieth comes Endless, a step harder each round. A game starts with three
ships; one more comes at 15,000 points and every 40,000 after that, up to
five.

Shooting a diving drone, or letting a shot pass close by, fills the Zap.
When it is full, it sends a bolt to the nearest drone and on from drone to
drone. A lost ship keeps half of it. Capsules give two or three shots at
once, quicker fire, a shield or another ship.

Help with playing slows the game, gives more ships, fires by itself or lets
nothing hit the ship. Games with help are never among the best scores, and
none are kept when nothing can hit. The game pauses by itself when the
window loses the keyboard or the computer sleeps.

# KEYS

The keys of the ship are kept by their place on the keyboard and can be
changed in Preferences.

[[ *Key*
:[ *What it does*
|  Arrows, W A S D
:  Fly.
|  Left Shift
:  Fly slowly while held.
|  Space, left button
:  Fire while held. Preferences can make it one press to start and one to stop.
|  X, right button
:  Sends the Zap.
|  Mouse
:  Flies the ship.
|  Finger
:  The ship goes with it and fires. A second finger sends the Zap.
|  P
:  Pauses and goes on.
|  Escape
:  Pauses; from a pause, goes home.
|  Enter
:  Presses the page's main button.
|  Ctrl+R
:  Starts again.
|  F1
:  Shows how to play.
|  F11
:  Fills the screen, or goes back.

# FILES

All of them are in _~/app-data/zappers_, the bundle's own folder, which other
programs do not reach.

_preferences.toml_
	The choices, the keys and the help with playing.

_results.toml_
	Your sky, best lists, counts and the last games.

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

0 when the window was closed. 1 if no window can be opened.

# SEE ALSO

*meander*(6), *rubble*(6), *mosaic*(6), *suits*(6), *desktop*(1), *bundle*(1), *dukovo-accessibility*(7)
