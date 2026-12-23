settings(1) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

settings - set how the desktop looks and works

# SYNOPSIS

*settings* [_page_]

*settings* *added-by-you* _program_

*settings* *--list* | *--search-list*

# DESCRIPTION

settings shows a window in the desktop (*desktop*(1)) with the settings
of your account, a page for each part of the desktop. The pages are in
the tree on the left, and the page that is chosen is on the right.

It opens on the page you used last, or on _page_, by its ID. There is
one window: started again with a page while it is open, the window that
is there goes to that page and comes to the front.

It is a program of the system, _/system/commands/settings_, and is
updated with it. The desktop knows its window as the app
*org.dukovo.settings*.

# CHANGES

A change shows at once, and is written to your own file,
_~/.config/desktop.json_ or _~/.config/windowd.json_. What else is in
the file stays as it is, and another program may write it at the same
time. What another program changes shows in the window.

A slider is written once it has rested for a fifth of a second. If a
change cannot be written, the window says why, and the row goes back to
what the file has.

A setting that the system's file lists as fixed is dimmed: "Set by this
computer's administrator". A setting that does nothing with the others
as they are is dimmed as well and says why.

*Put this page back as it was built*, at the foot of each page, takes
the page's settings out of your file, so that the system's hold again.
What you made yourself, such as the apps that you pinned and the folders
that you added, stays, unless you tick *and the pins too*. *Undo* is
there until you leave the page or change something else.

# SEARCH

The box at the top right finds a row by its label and by other words for
it. *Down* goes to what was found and *Enter* opens it: the page scrolls
to the row, which is lit for a moment.

# KEYS

*Ctrl+F*
	Go to the search box.

*Alt+Left*, *Alt+Right*
	Go back to the page before, and forward again.

*Page Up*, *Page Down*, *Home*, *End*
	On a slider: five steps more or less, the least and the most.

*Alt+Up*, *Alt+Down*
	In the list of places: move the place up or down.

# OPTIONS

*--list*
	Print the ID and the title of each page, a line each, and exit.

*--search-list*
	Print what the search finds, as JSON, and exit. The desktop's own
	search reads it from _/system/resources/settings/search.json_: a
	list with an object for each page: its _id_, its _title_, the _group_
	it is in, and the _words_ that find it or one of its rows.

# PAGES

*clipboard*
	Whether the desktop keeps what was copied, to be pasted again, and for
	how many hours.

*power*
	When the screen locks and, for everyone who uses the computer, when
	the screens turn off and it sleeps, and what its lid, its power
	button and an almost empty battery do. A change of those asks for an
	administrator's password.

*wallpaper*
	The picture behind the windows: one of the Dukovo pictures, one of
	your own or a color, how it fits, with several screens one picture
	across them or one for each, and a slide show.

*colors*
	Dark, light or high contrast, the window color and its strength,
	transparency, the size of bars and words, and motion.

*taskbar*
	Where the taskbar is, how it looks, how it shows windows and what is
	at its end.

*super-menu*
	What the Super menu shows, its power button, and the places on its
	left.

*mouse*
	The pointer's speed, double press, size, color and main button, and
	what the touchpad and the pointing stick do, on a computer that has
	one.

*keyboard*
	The computer's keyboard layout, which asks for an administrator to
	change, how a held key repeats, and the keys worth knowing.

*shortcuts*
	Every key of the desktop's by what it does, the keys that open what
	you chose, and those you allowed apps. Press a key, then the new ones:
	*Escape* keeps what it had, and *Backspace* leaves none. Keys that
	something has already are said with what has them, and "Use it here
	instead" gives them here and takes them there. "As built" puts a changed
	one back. "Add a shortcut..." has a key open an app, one of its tasks, a
	program of your own or a page of Settings. What cannot be changed says
	so (*windowd.json*(5), *keys*).

*startup-apps*
	What starts when you sign in: each app with a switch, how long it
	took to show its first window last, and a button that removes it.
	"Add an app..." lists the apps, with a search. An app cannot add
	itself. "Open my apps again" starts, at a sign-in, what had windows
	when you signed out (*desktop*(1)).

*added-by-you*
	Your own programs and scripts (*launchers*(5)). A press on a row
	opens it: name, command, folder, icon, whether it runs in a terminal
	window, whether it starts when you sign in and whether it is on the
	taskbar, "Try it" and "Remove", which can be undone for ten
	seconds. The command is split into words as *nukesh*(1) splits them,
	and nothing is run through a shell. A change is written once the
	program has a name and a command that is there. With the ID of a
	program, the name of its file without _.json_, its row is open.

*date-and-time*
	The time zone, and whether the clock is set over the network, which
	ask for an administrator's password; then the hours of the clock, the
	order of a date and the day the week starts on.

*accessibility*
	The size of bars and words, contrast, transparency and motion, the
	color filter, the magnifier, the screen reader, and sticky, slow and
	mouse keys. The first four are those of *colors*; putting this page
	back leaves them. The reader's voice and speed are the computer's:
	saving them asks for an administrator's password.

# FILES

_~/.config/desktop.json_, _~/.config/windowd.json_
	Your settings, which settings writes.

_/system/settings/desktop.json_, _/system/settings/windowd.json_
	The system's, which yours are laid over, with the keys that are fixed.

_/system/resources/settings/search.json_
	What *--search-list* prints, as the system was built.

# EXIT STATUS

0 on success, 1 if the window cannot open, and 2 if the command line is
wrong.

# SEE ALSO

*desktop*(1), *elevate*(8), *reader*(1), *session*(1), *desktop.json*(5),
*windowd.json*(5)
