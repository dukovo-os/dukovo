text-editor(1) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

text-editor - write text and edit settings files, in a window of the desktop

# SYNOPSIS

*text-editor* [*--wait*] [*--line* _number_] [*--*] [_file_...]

# DESCRIPTION

The Text editor opens text of every kind: notes, settings files, scripts and
logs. It is a program of the system, _/system/commands/text-editor_, in every
Dukovo, and runs with your access. The desktop lists it as _Text editor_, and
*open*(1) opens text with it unless you chose another app for its kind.

However often it is started, one process has all your windows. A _file_ that is
open already shows in the window it has. Without a _file_, it opens an empty
text, or what was open when it was closed.

A _file_ that is not there, in a folder that is, is begun: its first save makes
it. *nano*(1) edits text inside a terminal.

# OPTIONS

*--line* _number_
	Shows this line of the first _file_, counted from 1.

*--wait*
	Ends when the windows of the files are closed, for programs that have you
	write a text and go on with it.

*--*
	Every argument after it is a _file_.

# FILES AS THEY ARE

A file that is opened and saved without a change has the same bytes as before:
its encoding, its line endings and what is at its end stay. The foot of the
window names the encoding and the line endings and changes them. A file that
seems wrong is read again in another encoding from there.

A file whose bytes are no text says so, and opens only when told to, for
reading. The editor also only shows a file when saving it would lose something.

A file of more than 200 MB, or one that memory has no room for, asks which part
to show: its end, its beginning, each 20 MB at the most, or all of it. A log can
be followed: _Follow_ in the menu _View_ adds what is written to it as it comes.

Plain text and Markdown save themselves, unless Settings says that documents
wait. Every other kind waits for _Save_. What is not saved is kept as a draft and
comes back when the editor or the computer stopped.

A file that another program changed is read again. If you changed it as well, it
is not saved over without a question.

# MARKDOWN

A Markdown text shows as it is written, as the page it makes, or as both beside
each other, which scroll together: _Text_, _Both_ and _Page_ at the right of the
menus. Pressing the box of a task in the page changes the text. A link opens in
the browser, or the file beside the text in the editor. Pictures come from the
folder of the text alone: one on the web is never fetched, and its place says
so. HTML in the text shows as it is written and never runs. The page of a text
of more than 1 MB follows once the person rests, and one of more than 10 MB has
no page. The next Markdown file opens the way the last one was left.

# CHECKS

JSON, TOML and other kinds that have rules are checked a moment after the last
key. A mistake is underlined, and the foot counts them and opens their list. A
settings file can be held to a JSON schema as well, which the foot chooses. A
schema on the web is never fetched. _Tidy up_ moves spaces and line breaks
alone.

# THE SYSTEM'S FILES

A settings file of the system opens for whoever may read it. The window says
that it belongs to the system. For an administrator, _Save_ asks on a screen of
the system's own, as *elevate*(8) does, and the editor itself never runs as the
administrator. For anybody else it is open for reading, and _Save as_ makes a
copy.

What the editor knows of such a file, it is held to: the names it may hold, what
each takes, and its manual page. A service's file and that of the SSH server are
looked at by the programs that read them before they are saved. One that its
program could not start with is saved only when you say so once more.

# AI CLIENTS

A program that acts for you, which you let use the Text editor (*actions*(1)),
can list the documents that are open, read them, find words and mistakes in
them, replace passages, put text in, tidy up, open a new document with a text,
show you a line and save. A card asks you, and shows the lines before and after.
Saving is asked about each time.

A client names a document by its number and never by a path, so it opens no file
by itself. It hears nothing of a file that is hidden or outside your home, the
folder For everyone and your drives, until you choose _Let AI clients use this
file_ in the menu _File_. A file that holds secrets, by its name or its first
lines, such as a private key or a file of passwords, is closed to clients
whatever you allow.

What a client changed is marked beside the lines, and _Ctrl+Z_ takes each of its
changes back in one step.

# KEYS

[[ *Keys*
:- *What they do*
|  _Ctrl+N_, _Ctrl+O_, _Ctrl+W_
:  A new text, open, close
|  _Ctrl+S_, _Ctrl+Shift+S_
:  Save, save as
|  _Ctrl+F_
:  Find and replace
|  _Ctrl+G_
:  Go to a line; _12:5_ is line 12, column 5
|  _F8_, _Shift+F8_
:  The next mistake, the one before
|  _Alt+Up_, _Alt+Down_
:  Move the lines
|  _Alt+Z_
:  Wrap the lines, or not
|  _Alt+Shift+P_
:  Show the page of a Markdown text beside it, or not
|  _Alt+Shift+F_
:  Tidy up
|  _Ctrl+Z_, _Ctrl+Y_
:  Undo, redo
|  _Ctrl+Shift+P_
:  Everything the window can do, by name

# FILES

_~/.local/share/org.dukovo.text/_
	What you chose in _Preferences_, the kind and the schema chosen for a file, and
	what was open.

# EXAMPLES

Open a file at its twelfth line:

```
$ text-editor --line 12 notes.md
```

Write the messages of Git in the Text editor:

```
$ git config --global core.editor "text-editor --wait"
```

# SEE ALSO

*actions*(1), *atlas*(1), *desktop*(1), *nano*(1), *open*(1), *types*(5),
*elevate*(8)

The handbook's chapters "Text editor" and "Edit a system file" tell how to use
it.
