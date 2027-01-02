dukovo-terminal-pane(7) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

dukovo-terminal-pane - the system's Terminal in a place of an app's window

# DESCRIPTION

An app that works with a folder often wants a shell beside its own content.
With the Wayland protocol *dukovo_terminal_pane_v1* it names a place in its
window, and the window server, *windowd*(1), lays the system's *terminal*(1)
into it (ADR 1476). The Terminal is the person's: it is started as from the
menu, outside the app's sandbox, and the window server draws its title bar and
its edge.

The app says where the Terminal stands and which folder it starts in, and may
put a line at the prompt, which the person runs or does not (ADR 1479). It is
not told what shows there, what is typed there, which commands run or how they
end. Nothing that it asks for gives the Terminal the keyboard or takes it away.

A program that is a bundle's may bind the protocol, and needs the permission
*terminal* (*dukovo-permissions*(7)). A program built with the UI kit uses
*terminal_pane* and has nothing to do with what follows. This page is for
whoever writes a toolkit, and for the person who wants to know what an app may
and may not do.

# THE PROTOCOL

The protocol's file is _dukovo-terminal-pane-v1.xml_ of the window protocols.
The program binds *dukovo_terminal_panes_v1*, version 1, and keeps the object
for as long as it has panes. Its request *pane*(id, surface) makes a pane of the
window whose own surface this is. A program has 16 panes at most; one more is
the error *too_many*, which ends its connection. An app has 16 Terminals in its
windows at most, over all its programs. At most one pane of a window shows at a
time: the one whose place was named last.

The requests of a pane are

*open*(folder, directory, serial)
	Start a Terminal whose shell is in this folder. _folder_ is its path,
	absolute and at most 1024 bytes, and _directory_ a descriptor of the
	folder itself. A Terminal opens only where both are the same folder, and
	where no part of the path is a link or has a character that is not seen.
	A pane that has a Terminal keeps it.

*place*(x, y, width, height)
	Where it shows, from the corner of the window's geometry in its
	surface's own coordinates. It counts from the next commit of the window's
	surface on. What is outside the window's content is left out. Where less
	than 320 by 120 is left, and with a place of 0 by 0, the Terminal is put
	away, and what runs in it goes on.

*line*(number, text, serial)
	Put a line of at most 1024 bytes at the prompt of the tab in front.
	Nothing runs. Each request is answered once, with its _number_. One line
	is under way at a time.

*take_back*(serial)
	Bring the Terminal back from a window of its own.

*destroy*
	Let go of the Terminal. One in which something runs goes on in a window
	of its own. Any other ends.

A folder or a line that is empty, too long or not UTF-8 is the error *bad_text*,
and a place with a width or a height below zero the error *bad_place*. Each ends
the program's connection.

# WHAT LEADS TO IT

*open*, *line* and *take_back* answer something that the person did in the app. A
request names the serial of a key or button event that the app was sent in the
last second, and each serial is good for one request. The serial 0 names what
reached the app as no such event: the person's yes to the permission a few
seconds ago, or an act of their screen reader in the app in the last second. That
too is good for one request. Without any of these the answer is *not_now*.

# WHAT THE PROGRAM IS TOLD

*state*(state)
	What there is of the Terminal now, as a number:
	*0* there is none, or it ended;
	*1* it starts;
	*2* it shows in its place;
	*3* it goes on and does not show, as its place is too small or none;
	*4* the person gave it a window of its own;
	*5* not now: nothing the person did led to this, another one starts, or
	the app has the most;
	*6* the app has not the permission;
	*7* the folder is not one that a Terminal opens in;
	*8* the system could not start it.
	A number of a later version means the same as *8*.

*answer*(number, answer)
	What became of a line:
	*0* it is at the prompt, and Enter runs it;
	*1* a command runs, or the person types;
	*2* the shell does not take this line (*nukesh*(1));
	*3* what runs in the tab takes no lines;
	*4* not now: nothing the person did led to this, or no Terminal shows
	whole on the screens.
	A number of a later version means the same as *4*.

*command_ended*
	A command ended, so the app may look again at what it shows of the folder.
	Which command it was and how it ended is not said, and several that end
	within a second may be one event.

*closed_by_person*
	The person put the pane away, by a key or by a button of its title bar.
	What runs in it goes on. It does not show again until the program has named
	a place of 0 by 0, which says that it heard of this, and then another.

# SEE ALSO

*windowd*(1), *A TERMINAL IN AN APP'S WINDOW*, *terminal*(1), *nukesh*(1),
*dukovo-permissions*(7), *manifest.json*(5)
