docd(8) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

docd - a person's file service, for their programs and apps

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

docd starts *findd*(8) too, which finds files for the person's programs, and
starts it again when it ended.

# FILES IN THE HANDS OF APPS

An app in a sandbox comes to docd by a socket of its own,
_/system/live/authd/files/NUMBER/apps_, the only one in its view. docd learns
from the kernel and *bundled*(8) which app it is, and answers it about nothing
but what the person put into its hands (ADR 1221): what they chose for it in
Atlas's chooser, opened with it, or dropped or pasted there.

It finds such a file at _/documents/7/NAME_, where 7 is a number that is that
app's alone, and reads and saves it there as any other file (ADR 1225). A new
version of a file is put in place of the old one whole, with the old one's
rights and where it came from. An app that may only read gets an error when it
writes. A folder that was handed over is there with all in it, but for links
that lead out of it and for what programs keep in the person's home, such as
_~/.ssh_. What the desktop runs or goes by, such as its settings, can be read
there but not changed.

What an app has in its hands it keeps, over restarts too, until the person takes
it back in *settings*(1), on the page *Default apps*. That works at once,
but for what the app has open to read. At most 1,000 files and folders are kept
for each app, and the one that was used longest ago goes first.

Files on their way from one program to another, by a drag or the clipboard, go
by a ticket: a word that nobody can guess, good for one use within 30 seconds
(ADR 1227).

# FILES USED LAST

docd notes which files were opened or saved, by whichever program, at most
1,000. The menu of an app's button on the taskbar shows its last ones. The list
stays on this computer. With *super_menu.show_recent* of *desktop.json*(5)
*false* docd notes nothing and forgets what it noted.

# SMALL PICTURES AND PREVIEWS

docd hands out small pictures of files, and what a preview shows of one. It
reads no file's inside itself: *file-worker*(8) does, a process for each file
that can reach nothing else (ADR 1229). As many run at once as the machine has
processors, but from two to eight, and at most half of them for files on another
computer. A file nobody looks at any more is not read.

The pictures of files on the drive that holds the system are kept in
_/system/state/files/NUMBER/pictures_, at most 512 MB, and the ones that were not
used for the longest time go first. *pictures* of *files.json*(5) says which
drives' files get them; *settings*(1) says how much room they take, on the page
*Storage*, and clears them. A photo on a phone or a camera has a small picture
there already: docd asks *phone-files*(8) for that and does not keep it.

# SHARED FOLDERS

What is put into a folder that has a default access list, as one that is shared
in Atlas has, gets the rights of that list, whether it is copied, moved or
unpacked. What moves within such a folder keeps its own, and so does what moves
out to a folder that has none (ADR 1264).

After each job that gave rights, or moved or deleted folders, docd tells
*authd*(8) which folders of the person's name other people in their access
lists, or groups that those people are in, and so it does at its start. Those
people find them under *Shared with me* in Atlas. A folder in one that is shared with the same people is not listed
beside it, and what is on a drive that is not plugged in stays listed.

# UNDO

docd keeps the last 100 acts while the person is signed in. An undo takes back
the last one: copies go to the Trash, what was moved, renamed or thrown away
goes back, rights are set as they were. What was changed since stays, and
docd says which. Undoing what an administrator allowed asks for an
administrator again.

# THE TRASH

Files are thrown away as freedesktop.org lays it out: into
_~/.local/share/Trash_, and on other drives into _.Trash-NUMBER_ at their
top. What was in _/shared_ goes into _.Trash-NUMBER_ there, which *authd*(8)
makes for each person, so that a file stays its owner's. Once a day docd deletes what has been there for as many days as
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

_~/.local/state/files/handed_
	What each app has in its hands.

_~/.local/state/files/recent.json_
	The files used last.

_/system/state/files/NUMBER/pictures/_
	The small pictures of files.

_~/.local/state/files/ledgers/photos_
	The photos that were brought in from phones and cameras, a line for each,
	so that none is offered as new again, also after it was renamed, deleted
	or taken back. Without the file every photo is new.

# EXIT STATUS

0 when authd told it to end, 1 when it cannot serve, with the reason in the
log, and 2 for a mistake in the command line.

# SEE ALSO

*atlas*(1), *open*(1), *file-job*(8), *file-worker*(8), *findd*(8),
*files.json*(5), *authd*(8), *bundled*(8), *timed*(8)
