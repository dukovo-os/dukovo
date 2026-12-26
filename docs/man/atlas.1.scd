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
While Atlas runs, they go to it in the same way.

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
*atlas://work*
	The window with the work under way, which comes forward if it is
	open.

With *atlas://by-size* beside them, folders open with the largest first. With
*atlas://preview* beside them, files show in one window of the preview.
*atlas://choose/*_N_, *atlas://names/*_N_, *atlas://following/*_N_ and
*atlas://do/*... are for the desktop, which opens the chooser of files and what
*docd*(8) has to ask the person by them.

Atlas has no options. An argument that begins with _-_ is passed over, up
to a _--_, after which every argument is a _place_.

# OPENING FILES

A file opens with the app that is chosen for its kind (*open*(1)): by the person
in _Open with_, or in *settings*(1) on the page _Default apps_, else by an
administrator for everyone. Until somebody chooses, pictures, texts and archives
open in the preview, where the arrow keys go on to the next file of the folder,
and other kinds in the first app that was installed for them. The app is handed
that file and nothing else of yours. Where no app opens the kind, Atlas says so
and offers what there is to do. Programs never start by a double
press: a window says what the program is and where it came from, and has it
started. A file that ends in _.dkv_ is an app, and opens the window that
installs it.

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

*F2* with several files chosen opens a sheet that renames them together:
words replaced, words added before or after the name, or numbered names
with _{n}_ for the number, _{day}_ for the day each was changed and
_{old}_ for the name it had. The ending of a name stays.

# FILES

_~/.local/state/files/_
	The views of folders and the folders opened lately.

# SEE ALSO

*desktop*(1), *open*(1), *search*(1), *settings*(1), *snap*(1), *files.json*(5),
*launchers*(5), *docd*(8), *findd*(8)

The handbook's chapter "Your files" tells how to use it.
