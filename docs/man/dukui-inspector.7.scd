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
	Each command that ran, the newest first, how it came, how long it ran,
	and the views it built again, each with why.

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

# SWITCHES

Each switch has the app show or run as if the system were set another way:
color scheme, text size, direction, test languages, reduced motion and
transparency, size class, idiom, power saving, network, DukUI version and
the features *system::supports* tells of. The system is not changed, and
each switch goes back when the inspector closes. A switch that cannot be
turned says why.

# PRIVACY

The inspector records only while it is open, and leaves its own window out
of the record. A command is kept as its *Debug* text, cut short; a
*Secret* reads as _Secret(..)_, and other text in a command's arguments
shows as it is. The Network panel keeps an address without its user, query
and fragment. It does not see what an app sends without asking
*dukui::outbound*.

# SEE ALSO

*dukui*(1), *dukui*(7), *dukui-commands*(5)
