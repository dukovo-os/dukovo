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
rights and where it came from, and with the time of what the app wrote. If
another program changes the file while that takes place, its work stays and the
app gets an error. An app that may only read gets an error when it writes. What
an app makes beside such a file under another name is docd's to keep until the
app ends and goes with it: to save under another name, an app asks for a place
by the chooser. A folder that was handed over is there with all in it, but for
links that lead out of it and for what programs keep in the person's home, such
as _~/.ssh_. What the desktop runs or goes by, such as its settings, can be
read there but not changed, by whatever name it is reached, and no work that
the app asks for moves it or puts anything in its place. Nor does the app hand
it on to be changed.

What an app has in its hands it keeps, over restarts too, until the person takes
it back in *settings*(1), on the page *Default apps*. That works at once,
but for what the app has open to read, and Settings says that it is done once it
is on the disk too. At most 1,000 files and folders are kept
for each app, and the one that was used longest ago goes first.

An app can have its files opened with other apps, by the desktop, while the
person works in one of its windows. For an app in the back nothing is opened.

What an app does through another program, as an AI client does through Atlas
(*actionsd*(8)), is held to what is in its own hands. It has a file opened with
itself only if it has that file already, and to change it only if it may change
it. Work for it that would put something into a folder or in the place of a file
that it has is refused whole. Work for an AI client, whether it is an app or
not, ends when the program that asked for it does.

An app that shows a file can ask docd to follow it, and hears when it may have
changed, whichever program did it, and when it was taken back. The kernel tells
an app only of what is done under _/documents_.

An app may give a file that it may change another name, move it into another
folder that it has, move it to the Trash and take it out again. No file is ever
replaced by that, and an app cannot change what a file is: a name keeps its
ending and gets no dot at its start. What the app has open goes on at the new
place. Such a move is a job like any other: it is in the list if it takes long,
and the person can undo it. The work that an app asks for goes through no link.

A confined app that asks for files to be opened has them opened only while
the person is in that app, and once a second at the most.

An app has a link opened by the app whose manifest names its scheme, which the
desktop starts with it. The link is at most 8192 bytes, with no line end,
space or invisible character, and is of no scheme that holds code or that is
the system's own, as _file_, _settings_, _manual_ and _tool_ are. An app sends one a
second at the most, and the desktop starts nothing unless the person is in
that app. Where no app has such links by itself and some could, docd names up to
8 of them to the desktop, which asks the person. The app that sent the link
hears nothing of that.

With a file, a link, a page or a file to show, a program gives docd the activation
token of the press that led to it, as DukUI does by itself. The desktop asks
the window server what it is worth. What a fresh press in the asking app led
to opens in front, and has the keyboard. Anything else opens behind the
person's work, and the taskbar shows it: without a token, with an old or a used
one, and with one of another app's.

The app that a link goes to can ask docd once who sent it: which app, whether a
press of the person's in that app led to it, and the AI client in whose name it
was sent, if any. The desktop starts the app with a number for that in the
variable _DUKUI_SENT_BY_. A number that docd does not know says only that the
link is not the person's.

A page of Settings, a page of the manual or a tool of the system is no link,
and has an ask of its own. A page of Settings is a word of the letters a to z,
digits and *-*, or two with a */* between them; a page of the
manual is a name and a section. Each is at most 64 bytes, and none can be taken
for an option or a path. A tool is one of those that only show something, by
its launcher's name: _monitor_. docd has the desktop start *settings*(1) or
*help*(1) on the page, or the tool with nothing said to it. The rule of links holds: an app
has one a second, and the desktop starts nothing unless the person is in it.

An app may have a file or folder in its hands shown to the person in the folder
around it. docd has the desktop open Atlas there, and tells the app neither where
that is nor what else is in it. The desktop does so only while the person works
in a window of that app, and docd passes on one file within two seconds, so that
no app covers the person's work with windows.

Files on their way from one program to another, by a drag or the clipboard, go
by a ticket: a word that nobody can guess, good for one use within 30 seconds
(ADR 1227).

# A FOLDER THAT AN APP WORKS IN

An app with the permission *files.in-place* (*manifest.json*(5)) may ask for a
folder at its own path, so that links, locks, watches and the other programs it
starts work there as anywhere else (ADR 1471). The person chooses it in the
window of the desktop, which says that what the app changes there can run later.

docd opens the folder from _/_ on, step by step and through no link, and gives
it to the *bundle run* that the app runs in. That checks it and lays it in the
app's view, to read and to change, without the sockets in it. The window closes
once it is there. It says why when it cannot be:

- the home folder, or one that holds keys, or files that programs start from
  or go by, as _~/.config_ does;
- a folder of the system's, of another person's or of another app's data;
- a path with a link in it, and a name with a character that cannot be seen;
- a folder on a drive under _/volumes_, or on another computer;
- a folder with a file in it that has a second name at one of those keys or
  files, or with more names than can be looked through: 400,000, or what takes
  longer than 30 seconds;
- one inside a folder that the app has to read alone, or around one that it
  has had since its start.

Inside a folder that the app may change already, it has the chosen one without
more. An app has at most 64. At its next start the app names the folder again,
and all of this is checked again, with nobody asked; a folder that was moved
meanwhile is gone. What is moved into the folder while the app runs, the app
has until it closes.

Taken back in Settings, a folder has the app closed with all that it started:
it is asked to end, and stopped after two seconds. Only then docd says that the
folder is taken back, and has it no more on the list of what the app holds. If
some of the app runs on after that, Settings says so, and the folder stays on
the list. So does one that the app gives back itself, until the app has closed.
What the app changed stays changed.

A file or folder in it that the app drags to itself is not handed to it a second
time, and goes with the folder. One that the person chooses for the app beside
the folder, or that the app hands to another one, is on the list for itself.

An app that works inside a folder can change everything in it. A person who
builds there, opens a terminal there or uses Git there may run what it wrote.

# GIT'S SETTINGS, FOR AN APP

An app that the person allowed *git.settings* (*manifest.json*(5)) is told
their name, email address and signing key from Git's settings, whether
commits are signed and the first branch's name, and what differs under the
conditions of *includeIf* (*gitdir:*, *gitdir/i:* and
*hasconfig:remote.\*.url:*). docd asks *bundled*(8) for each reading, so that
taking the permission back holds at once. No request changes the settings.

docd starts no *git*. It reads _~/.config/git/config_ and then
_~/.gitconfig_, and the files that they include, 10 deep, 64 files, 1 MiB each
and 4 MiB together, plain files alone. The app is told that the settings
cannot be read where Git would not take a file, where a file is included from
another person's home or from where Git is installed, and where releases of
Git differ over an include's path.

Nothing else of the files is told: no key that names a program, no helper or
header, no address but that of a condition, no path of an included file, and
of a signing key's file its path alone. A file counts toward the 64 and the
4 MiB as often as it is included. Left out, and counted in the answer, are

- a value over 1 KiB, an empty one, and one with a character that a person
  would not see;
- a signing key that is no path, key ID or public half of an SSH key;
- a rule under a condition of another kind, under a _gitdir:./_, which begins
  at a folder that is not told, or under one with a password or a query in its
  address;
- a rule in a file that is itself included under a condition;
- the rules past the first 64, and those past an answer of 64 KiB.

# SIGNING IN ELSEWHERE, FOR AN APP

An app that works with an account at another company asks docd to have the person
signed in there (ADR 1406). docd has the desktop open *sign-in-window*(1) over
the app's window, and gives the app the address at which the company's page went
back to it, or says that the person closed the window. The address has to be by
the app's ID as its scheme, or by a scheme whose links that app alone opens
(*bundle*(1), *default*). docd names the app in the window from what it knows of
who asked. An app has one such window at a time, and it closes when the app ends.

# EARLIER VERSIONS

When an app says so, docd keeps a copy of a document as it is on the disk (ADR
1250): before the first change since it was opened, when the person presses
Save, and when they go on after a pause. What the person leaves out of a
document, as when they take what another program wrote instead, the app gives to
docd, which keeps it as a version too. The app hears that there is a version
once the copy is written out, and one that is the same as the last is not kept
twice. docd lists them for the app and gives it one to read.

The versions of a file are on its own drive, in a folder that only the person
can look into and that no app is shown: in _~/.local/share/versions_ on the
drive of the home folder, and in _.Versions-NUMBER_ at the top of any other,
where NUMBER is that of the person's account. A file keeps its versions when it
is saved over, renamed or moved, by whichever program, and when it is thrown
away. docd takes them along when it moves the file to another drive. They go
when the file is deleted for good, and when the Trash is emptied.

Not all of them stay:

- every version of the last day,
- one for each hour of the last week, the last of the hour,
- one for each day of the last month,
- one for each week before that.

The versions of one document take ten times its size at the most, where a
small one counts as a megabyte, and are 10,000 at the most. If one more is too
many, the oldest of the app that keeps it go before those of other apps. Those
of one app, those that the computer made, and those that were found again (see
below) take 5 % of a drive at the most, or what *versions.percent* of
*documents.json*(5) says; the oldest go first, and the newest one of a document
is the last to go. That holds for versions that come from another drive as well.
A document that is larger than that has none.
How old a version is goes by a clock that *timed*(8) has set: while the clock is
wrong, none goes for its age.

Once a day docd looks through all versions. Those of an app go when it has not
been installed for 30 days, or at once when the person says so in
*settings*(1). With *versions.keep* of *documents.json*(5) *false* docd keeps
no new ones, and those that there are stay.

A document whose list is lost, as on a stick that was pulled out while it was
written, keeps its versions: docd makes the list again, also where it cannot be
written, as on a drive that is full. As long as docd runs, it remembers which
file they are of. After that nothing says so but their content: a program outside
a sandbox gets them for a file that holds what the last version does, and an app
in a sandbox does not. *settings*(1) counts those of which nobody knows the app,
and clears them, as those of an unknown app. On the drive of another computer
docd waits for a day before it takes a list for lost that it never saw. A drive
with so many versions that their lists would take more than 256 MB of memory is
not read, and the log says so.

# WHAT WAS NEVER SAVED

An app tells docd of what it has in its own keeping that was never saved as a
file: the title and a line about each. The person finds these in *settings*(1)
and can delete them there, also while the app is not running. The app hears of
it when it tells docd the next time, and deletes them then. docd notes 500 of
an app at the most.

# FILES OF THE SYSTEM'S

An app can ask that a file in its hands which the person may read but not change
gets another text, by an administrator's yes (ADR 1351). It names the file and
what that held when it read it, and never a path. docd looks at the file with
the person's own rights and passes the question on to *authd*(8), which looks
again itself, asks in its own words, and writes. A person who is no
administrator is told so with no prompt. Nobody is asked about

- a place that belongs to Dukovo itself (ADR 1235),
- a link, for which docd says where it leads,
- a file that has other names (hard links),
- what is no regular file, and
- a file or a text of more than 20 MB.

One such question is open at a time for each person. An app whose questions they
closed three times within 10 minutes is refused until that is over. An app that
ends, or waits no longer, takes its question along, which counts as closed.

docd keeps what the last 20 of these saves replaced, 60 MB at most, in its
memory alone, so that the app can take one back. That asks for an administrator
again. It is not among the acts of UNDO below, and gone once docd ends.

Before it saves, an app can have a text checked by the program that reads such a
file: *service check --input* _name_ (*service*(8)) or *sshd -t -f -* (*sshd*(8)).
The app says which, and never a command. The program gets the text on its
standard input and can reach nothing else. It has 5 seconds and says 64 KB
at the most: of a text that is wrong all over, the first mistakes. One check
runs at a time for each app, and 4 in all.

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
goes back, rights are set as they were. What was changed since stays, also a
folder with something in it that was, and docd says which. Undoing what an administrator allowed asks for an
administrator again.

# THE TRASH

Files are thrown away as freedesktop.org lays it out: into
_~/.local/share/Trash_, and on other drives into _.Trash-NUMBER_ at their
top. What was in _/shared_ goes into _.Trash-NUMBER_ there, which *authd*(8)
makes for each person, so that a file stays its owner's. Once a day docd deletes what has been there for as many days as
*trash.days* of *files.json*(5) says, 30 as built. The days count from when
docd first saw a file there, at its daily look or when the Trash was opened,
and only by a clock that *timed*(8) keeps: while the clock is set in another way,
or timed does not run, no day counts and nothing is deleted. Nor is anything
while there is a mistake in one of the files that *files.json*(5) is read from.

# AFTER A CRASH

A job that runs for more than 5 seconds is written down, with how far it is.
Where one was cut off, by a crash, a power cut or a sign-out, the person is
offered to go on with it at the next sign-in. Going on finds what is done
already. Leaving it takes away what was only half copied.

A file of an app's that had to be written in place, and was half written, gets
back what it held, unless somebody has changed it since. On a drive that is not
there that waits until docd starts with the drive in place, and the log says
where what it held is kept.

# FILES

_~/.local/state/files/jobs/_
	The records of jobs, a folder for each.

_~/.local/state/files/trash.json_
	Since when each file has been in the Trash.

_~/.local/state/files/handed_
	What each app has in its hands.

_~/.local/state/files/runs/_
	For each app that runs, what it writes until that is saved, and what the
	files held that are written in place.

_~/.local/state/files/copies/_
	Files that have no place of their own, as a picture that was dragged out
	of a page, for the apps they were handed to. They go when the app ends.

_~/.local/state/files/recent.json_
	The files used last.

_/system/state/files/NUMBER/pictures/_
	The small pictures of files.

_~/.local/state/files/ledgers/photos_
	The photos that were brought in from phones and cameras, a line for each,
	so that none is offered as new again, also after it was renamed, deleted
	or taken back. Without the file every photo is new.

_~/.local/state/files/drafts_
	What each app says that it has and that was never saved.

_~/.local/share/versions_, _.Versions-NUMBER_ at the top of a drive
	The earlier versions, a folder for each document: _index.json_, the
	list of them, and a file for each, by its number. A version can be
	copied from there by hand.

_~/.local/state/files/versions.json_
	Which apps with versions are gone, and since when.

# EXIT STATUS

0 when authd told it to end, 1 when it cannot serve, with the reason in the
log, and 2 for a mistake in the command line.

# SEE ALSO

*atlas*(1), *open*(1), *sign-in-window*(1), *file-job*(8), *file-worker*(8), *findd*(8),
*files.json*(5), *documents.json*(5), *authd*(8), *bundled*(8), *service*(8), *sshd*(8), *timed*(8)
