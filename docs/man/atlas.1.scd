atlas(1) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

atlas - your files and folders, in a window of the desktop

# SYNOPSIS

*atlas* [_place_...]

# DESCRIPTION

Atlas is the file manager of the desktop (*desktop*(1)). It shows what
folders and drives hold, and copies, moves, renames and throws away
files. docd(8) does that work, so it goes on when a window is closed,
and it can be undone.

It is a program of the system, _/system/commands/atlas_, in every
Dukovo, and runs with your access. The desktop lists it as _Atlas_, with
a task for a new window. However often it is started, one process has all
your windows.

With no _place_, Atlas opens a new window at your home folder, or where
_open_at_ of *files.json*(5) says.

A _place_ is one of these:

_folder_
	Opens it.
_file_
	Opens the folder it is in, with the file chosen. A file that is not
	there is handled the same way.

With several of them, the first shows in the new window, and the rest open
in tabs, or in windows of their own, as _new_in_ of *files.json*(5) says.
While Atlas runs, they go to it in the same way, and a folder that its
window has open already shows in the tab it has.

Atlas comes back after a sign out with its windows, their tabs and the two
halves of each.

These have a new window of their own each time:

*atlas://home*
	Your home folder.
*atlas://computer*
	The drives of this computer.
*atlas://trash*
	The Trash.
*atlas://empty-trash*
	The Trash, with the question whether to empty it.
*atlas://recent*
	The files used last.
*atlas://search?*_WORDS_
	A search for _WORDS_ in every place. A space in them is _%20_.
*atlas://network*
	The computers on the network and the places on them.
*atlas://connect*
	The same, with the window that connects to another one.
*atlas://work*
	The window with the work under way, which comes forward if it is
	open.

With *atlas://by-size* beside them, folders open with the largest first, with
*atlas://preview* files show in one window of the preview, and with
*atlas://bring-in* beside the folder of a phone, _/phones/NAME_, the window that
brings in its photos opens.
*atlas://choose/*_N_, *atlas://names/*_N_, *atlas://following/*_N_ and
*atlas://do/*... are for the desktop, which opens the chooser of files and what
*docd*(8) has to ask the person by them. *atlas://asked/*_N_ is the link that the
desktop has put into _$XDG_RUNTIME_DIR/atlas-asked/N_.

Atlas has no options. An argument that begins with _-_ is passed over, up
to a _--_, after which every argument is a _place_.

# OPENING FILES

A file opens with the app that is chosen for its kind (*open*(1)): by the person
in _Open with_, or in *settings*(1) on the page _Default apps_, else by an
administrator for everyone. Until somebody chooses, texts open in
*text-editor*(1), pictures and archives in the preview, where the arrow keys go
on to the next file of the folder, and other kinds in the first app that was
installed for them. The app is handed
that file and nothing else of yours. Where no app opens the kind, Atlas says so
and offers what there is to do. Programs never start by a double
press: a window says what the program is and where it came from, and has it
started. A file that ends in _.dkv_ is an app, and opens the window that
installs it.

An app can add lines to the menu of files, such as _Count words_ (*file_actions*
in *manifest.json*(5)). One is there where it is for every file chosen, and
hands the app those files and nothing else. The app's name stands beside its
line. A line can also be for folders that
hold a certain entry, and for files in them: Atlas looks whether the entry is
there, in the folder and those above it up to your home or the drive, and not
into it. Folders on other computers and on phones have no such line.

A folder that Git keeps the history of shows the branch it is on beside its
name in Details and List, in its tip, and in the details at the foot of the
window: _main_, or _at 1a2b3c4_ for a commit that is on no branch. Atlas reads
the first line of _.git/HEAD_ for it and starts no program. Folders on other
computers and on phones show none until *branches* in *files.json*(5) says so,
which also turns it off. Settings has it under Atlas.

Files can be dragged, or copied and pasted, between Atlas, the desktop and the
windows of apps. A drag within a drive moves, one to another drive or another
program copies; _Ctrl_ copies, _Shift_ moves, _Ctrl+Shift_ makes links, and with
the other button a menu asks. Dropped on *terminal*(1), files are typed as their
paths.

# LOOKING AND FINDING

_Space_ shows what is in a file, and what an archive holds, without opening it.
The file is read by a process that has it alone and can reach nothing else
(*file-worker*(8)).

_Ctrl+F_ finds files by their names and by the words in them, with the words of
*search*(1). *findd*(8) answers from its index, which stays on this computer; a
folder that is not in it is looked through at the question, and Atlas says so.

_Previous versions_ in the menu of a file or folder lists it as it is in the
snapshots of *snap*(1), and puts one of them back.

# CHOOSING FILES FOR AN APP

An app that opens or saves a file shows a window of Atlas over its own. The app
hears only of what you choose there, and keeps it in its hands until you take it
back in *settings*(1), on the page _Default apps_.

# OTHER COMPUTERS AND PHONES

The folders of other computers are in _/network_ (*remote-files*(8)), and the
phones and cameras that are plugged in while you are at the screen in _/phones_
(*phone-files*(8)): paths as any other, for every program of yours. Atlas has
the windows for them: the one that connects, asks for a name and a password
and shows the key of a computer that is new, and the one that brings in the
photos that are not here yet.

_Share_ in the menu of a folder opens the sheet that shares it, with people of
this computer by its access list (*setfacl*(1)), and with other computers by
*share*(1), for which an administrator is asked.

# AI CLIENTS

A program that acts for you, which you let use Atlas (*actions*(1)), can look at
your files and work on them: list folders, search, read the details of a file,
show a file to you, open one with its app, make folders, rename, copy, move,
pack into a ZIP, and put files in the Trash and back. A card asks you before
each look and each change, and names the files and their folders. The window
with the running work shows what takes longer, where you can stop it, and
_Ctrl+Z_ in Atlas takes it back.

A client reaches your home, the folder For everyone and drives. It has nothing
that is hidden and nothing that is on another computer or a phone. Of what is in
a file it gets the lines that have the words it searched for, and no more. It
cannot empty the Trash, delete for good, change who may use a file, share, or
eject a drive, and nothing it asks for opens the administrator's prompt. Where a
name is taken, what it makes gets a number behind its name.

A client works on no link, but on the file that it leads to. The card for a file
that is to be opened names the app that opens it, and the card for work in a
folder that you share with other computers says that they see it.

A client that is an app itself is not handed a file in this way. One opens with
that app only if you gave the app that file before, and nothing is put among the
files that it has (*docd*(8)).

Atlas has to be opened from the desktop for this. One that was started in a
terminal answers no client.

# KEYS

_Ctrl+?_ opens a window with every key that does something in Atlas. The
ones used most:

[[ *Keys*
:- *What they do*
|  _Alt+Left_, _Alt+Right_, _Alt+Up_
:  Back, forward, the folder above
|  _Ctrl+L_
:  Type where to go
|  _Space_
:  What is in the file
|  _Ctrl+F_
:  Find files
|  _Ctrl+T_, _Ctrl+N_
:  A new tab, a new window
|  _Ctrl+X_, _Ctrl+C_, _Ctrl+V_
:  Cut, copy, paste
|  _Ctrl+Shift+N_, _F2_
:  A new folder, rename
|  _Delete_, _Shift+Delete_
:  To the Trash, delete for good
|  _Ctrl+Z_, _Ctrl+Y_
:  Undo, redo

While a text is typed, _Ctrl+Z_ and _Ctrl+Y_ are about that text, and the other
keys for files do nothing. With the keyboard in the sidebar the arrows move,
_Enter_ and _Space_ open, _F2_ renames a favorite and _Delete_ takes it out of
the sidebar.

*F2* with several files chosen opens a sheet that renames them together:
words replaced, words added before or after the name, or numbered names
with _{n}_ for the number, _{day}_ for the day each was changed and
_{old}_ for the name it had. The ending of a name stays.

# FILES

_~/.local/state/files/_
	The views of folders and the folders opened lately.

_$XDG_RUNTIME_DIR/atlas/numbers_
	The numbers by which AI clients name files, until you sign out.

# SEE ALSO

*actions*(1), *desktop*(1), *open*(1), *search*(1), *settings*(1), *share*(1),
*snap*(1), *files.json*(5), *launchers*(5), *actionsd*(8), *docd*(8),
*findd*(8), *phone-files*(8), *remote-files*(8)

The handbook's chapter "Your files" tells how to use it.
