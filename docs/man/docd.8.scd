docd(8) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

docd - a person's file service

# SYNOPSIS

*docd*

# DESCRIPTION

docd copies, moves and deletes files for a person's programs, keeps the list
of that work and undoes it (ADR 1220). Atlas and the desktop ask it, so that
work goes on when the window that asked for it is closed, and what was done in
one window can be undone in another.

*authd*(8) starts it as the person, at the first connection of one of their
programs to _/system/live/authd/files/NUMBER/files_, where NUMBER is their
account's, and tells it to end when they have signed out everywhere. It is
not started by hand.

Each piece of work is a process of its own, *file-job*(8), so *ps*(1) shows
them. Jobs on different disks run side by side. Of those that share a disk the
one asked for first goes first; another begins at once all the same and is
paused after a second, so that a small job never waits for a large one. 32
run at once at the most.

# UNDO

docd keeps the last 100 acts while the person is signed in. An undo takes back
the last one: copies go to the Trash, what was moved, renamed or thrown away
goes back, rights are set as they were. What was changed since stays, and
docd says which. Undoing what an administrator allowed asks for an
administrator again.

# THE TRASH

Files are thrown away as freedesktop.org lays it out: into
_~/.local/share/Trash_, and on other drives into _.Trash-NUMBER_ at their
top. Once a day docd deletes what has been there for as many days as
*trash.days* of *files.json*(5) says, 30 as built. The days count from when
docd first saw a file there, at its daily look or when the Trash was opened,
and only by a clock that *timed*(8) has set.

# AFTER A CRASH

A job that runs for more than 5 seconds is written down, with how far it is.
Where one was cut off, by a crash, a power cut or a sign-out, the person is
offered to go on with it at the next sign-in. Going on finds what is done
already. Leaving it takes away what was only half copied.

# FILES

_~/.local/state/files/jobs/_
	The records of jobs, a folder for each.

_~/.local/state/files/trash.json_
	Since when each file has been in the Trash.

_~/.local/state/files/ledgers/photos_
	The photos that were brought in from phones and cameras, a line for each,
	so that none is offered as new again, also after it was renamed, deleted
	or taken back. Without the file every photo is new.

# EXIT STATUS

0 when authd told it to end, 1 when it cannot serve, with the reason in the
log, and 2 for a mistake in the command line.

# SEE ALSO

*file-job*(8), *files.json*(5), *authd*(8), *timed*(8)
