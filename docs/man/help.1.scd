help(1) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

help - find how to do things, and read the handbook and the manual in a window

# SYNOPSIS

*help* [*--page=*_name_]

# DESCRIPTION

Help shows the handbook, the manual pages of every command and short answers
to things people want to do, all for the version that is installed, with no
network. An answer may have a button, *Do it*, which opens the page of Settings
or the tool, as *monitor*(1), that it speaks of.

The search field takes a question as well as words, and has the best answer
first. A word that is mistyped finds what it is near.

*F1* in a window opens Help at the window's own page. In Settings that is the
answer for the page that shows, where there is one.

Where its pages cannot be read, the window says why and what to do.

*--page=*_name_
	Opens the page _name_: a manual page with its section, as
	*backup(8)*, a chapter of the handbook, as *desktop*, or an answer.
	For a name that Help has no page of, it shows what a search for it
	finds.

The shell's built-in *help* describes the shell's own commands; start
this program from the Super menu, or by its path.

# KEYS

[[ *Keys*
:- *What they do*
|  _Alt+Left_, _Alt+Right_
:  The page before, the page after
|  _Ctrl+F_
:  Search
|  _Tab_, _Enter_
:  Go from link to link, follow one

# FILES

_/system/resources/help/pages.help_
	The pages and their index, made when the system is built.

# FOR AI CLIENTS

A client that you let in can search, list a topic, open a page and go back
and forward in the window. *help.find-pages* gives it the names and titles of the
pages for a question, and *help.page-text* the text of one, 400 lines at a time,
as Markdown. It opens no page of Settings.

# SEE ALSO

*man*(1), *launchers*(5)
