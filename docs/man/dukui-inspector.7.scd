dukui-inspector(7) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

dukui-inspector - look inside a running DukUI app

# DESCRIPTION

The inspector is a window of the app itself, made of DukUI's controls,
which shows what one of the app's other windows is made of and what the
app does.

# OPENING

*Ctrl+Shift+I* opens it in a debug build, and in any build of an app run
with *DUKUI_INSPECT=1*, which also opens it with the first window. A
shipped app opened as usual has no way to it. *Ctrl+Shift+C* picks an
element: the next press on the window chooses it, and *Escape* picks none.

# PANELS

*Elements*
	The window's elements as its last view made them, each with where the
	app's code made it, its box, its widget's state and its inputs.

*Accessibility*
	The tree the screen reader keeps of the window, the accessibility rules
	its elements break, and how many announcements the app made.

*Commands*
	Each step the app took, with its time, the component or model that ran
	it, the command, what came with it and from whom, and what the chosen
	one changed. Under them is the line of time.

*Frames*
	The window's last frames, with the time their views, layout and drawing
	took, against the budget.

*State*
	The components, the models and which views read them, the running tasks
	and the thread pools, with the subscriptions.

*Memory*
	What DukUI keeps for the app and can make again, and what giving memory
	back at each level frees of it.

*Network*
	What the app asked *dukui::outbound* to send, and what was refused and
	why.

*Switches*
	The settings below.

# LINE OF TIME

The line at the foot of the Commands panel has one bar for each step the
app took since it started. Dragging along it, the arrow keys, *Page Up*,
*Page Down*, *Home* and *End* on it, and *Enter* on a step of the table go to
a step: a second window shows the app as it was after it. That is another
process of the same program, which plays the recording up to there and stands
still. The app that runs is not touched.

*Make a Test of This* has *dukovo*(1), where it runs the app, write a test
into the project that plays the recording up to the step. *Save* writes the
whole recording into a file, for *dukovo replay*. *Back to Now* closes the
second window.

A debug build is recorded from its start, in memory, unless
*DUKUI_RECORD=0* is set. A release build has no line of time, for its commands
are not built to be written down.

# SWITCHES

Each switch has the app show or run as if the system were set another way:
color scheme, text size, direction, test languages, reduced motion and
transparency, size class, idiom, power saving, network, DukUI version and
the features *system::supports* tells of. The system is not changed, and
each switch goes back when the inspector closes. A switch that cannot be
turned says why.

# PRIVACY

The panels keep what they show only while the inspector is open, and leave its
own window out. A recording stays in the app's memory until it is saved, and
holds no *Secret*. The file the second window plays is in the app's own data
folder and goes with it. A command is kept as its *Debug* text, cut short; a
*Secret* reads as _Secret(..)_, and other text in a command's arguments
shows as it is. The Network panel keeps an address without its user, query
and fragment. It does not see what an app sends without asking
*dukui::outbound*.

# SEE ALSO

*dukovo*(1), *dukui*(1), *dukui*(7), *dukui-commands*(5)
