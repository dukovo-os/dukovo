open(1) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

open - open files, folders and links with the apps you have for them

# SYNOPSIS

*open* [*--with* _app_] [*--wait*] _file_|_folder_|_link_...++
*open* *--explain* _file_|_link_|_kind_++
*open* *--default* _kind_ [_app_ | *--clear*] [*--for-everyone*]

# DESCRIPTION

open does what a double press in Atlas does (*atlas*(1)): a file or a link goes
to the app that opens its kind, and a folder opens in Atlas.

```
$ open report.pdf ~/pictures https://example.org
```

A file with that name comes before a link that is written so. A link to a
file, *file:///...*, is that file. The app gets the files you name and no others
of yours, to change them if it is one that changes such files (*docd*(8)).

open starts the app and ends. A program of the terminal opens in a window of
*terminal*(1).

# WHERE THERE IS NO DESKTOP

At a console, and over *ssh*(1), only programs that run in a terminal open
anything, and they do in the one you are in: a text opens in *nano*(1). What
needs a window is not opened, and open ends with 3.

# WHAT DOES SOMETHING ITSELF

open never runs or installs anything. A program, a script or a _.dkv_ file is
said to be one, with the command that runs or installs it, and open ends with
1. A web link in a _.url_ file opens as that link. A script can be read with an
app you name by *--with*.

# WHICH APP OPENS A KIND

*types*(5) has the kinds of files. For a file or a link, these are asked in
turn:

. what you chose
. what an administrator chose for everyone
. the programs of Dukovo's own, one that changes such files before one that only
  shows them: *text-editor*(1) opens texts, and *atlas*(1) shows pictures and
  archives in its preview
. of your apps, the one that was installed first; for a link, the only one that
  opens it, if you chose none before

An app that opens the very kind goes before one that opens what it is a kind
of: a Markdown document opens in an editor for Markdown first, and else as any
text. An app that is installed later never takes a kind over. On the desktop,
a program of the terminal opens files by itself only if you chose it.

# OPTIONS

*--with* _app_
	Open all of them with _app_, whichever app they would open with. _app_ is
	a bundle's ID or its last part, the name people call the app, or, of a
	bundle with several, _ID/LAUNCHER_. One that runs from its developer's
	folder is _notes-dev_ (*bundle*(1), DEVELOPING). A program of Dukovo's is named by
	its word, as *nano*. An app that does not say that it opens the kind gets
	the files all the same.

*--wait*
	End only when the apps that were started have ended. An app that was
	running already may take the files and leave open with nothing to wait
	for.

*--explain*
	Say what a file is, where it came from if it says so, which app opens it
	and why, and which others can. Nothing is opened. A _kind_ is named as
	for *--default*.

*--default* _kind_ [_app_]
	Have _app_ open the kind from now on, for you. You are asked on the
	console's bottom line or the secure screen, where no program can answer
	for you. Without _app_, say what opens it now. A _kind_ is a media type
	such as _image/png_, an ending such as _.png_, or the scheme of a link
	such as _https_. What is chosen for an ending holds for every file of its
	kind.

*--clear*
	With *--default*: take back what was chosen.

*--for-everyone*
	With *--default*: for everyone who chose nothing themselves. It is an
	administrator's: *elevate open --default --for-everyone .png viewer*.

# EXIT STATUS

*0*
	All of them were opened.

*1*
	Something was not, or for a mistake in the command line. The others
	were.

*3*
	Something needs a desktop, and there is none here.

With *--wait*, and in a terminal, an app that ends with an error counts as not
opened.

# EXAMPLES

```
$ open --explain notes.md
/users/dana/notes.md: Markdown document (text/markdown)
  Opens in Notes (org.example.notes/main): you chose it.
  Open with: nano, in a terminal
  Open with: Preview (preview), to look at
$ open --default .md nano
$ open --with nano /users/dana/backup.sh
```

# SEE ALSO

*atlas*(1), *bundle*(1), *nano*(1), *text-editor*(1), *trash*(1), *manifest.json*(5), *types*(5),
*bundled*(8), *docd*(8)
