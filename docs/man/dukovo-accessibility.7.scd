dukovo-accessibility(7) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

dukovo-accessibility - how a program says what its windows hold, for the screen reader

# DESCRIPTION

A person who does not see the screen works in the desktop with what
each program says its window holds: its buttons, its lists and its
text, by name. A program says so to the window server, *windowd*(1),
with the Wayland protocol *dukovo_accessibility_v1*, and the window
server passes it to the desktop's screen reader, *desktop-reader*(8),
and to no other program (ADRs 0880, 0881).

A program describes a window as a tree of nodes and pushes the tree's
changes. Nothing asks it questions and waits for an answer, and it
builds nothing until something listens.

A program built with a toolkit that speaks the protocol has nothing to
do. This page is for whoever writes such a toolkit, or a program that
draws its window itself, as *terminal*(1) does.

Speech starts before the desktop does, and the voice is the same. The boot
menu speaks from power-on, from recordings of the screen reader's voice,
when Ctrl+Alt+S turns it on or *start_speech* keeps it on (*dukovo-boot*(7),
*Speech in the boot menu*); the install stick's menu carries speech on
into the installer; and *readerd*(8) speaks the consoles of the live and
of the installed system, which the desktop's reader then follows.

# THE PROTOCOL

The protocol's file, with every request and event, is
_dukovo-accessibility-v1.xml_ of the window protocols. In short:

. The program binds *dukovo_accessibility_manager_v1* and asks it for
  the accessible object of a toplevel, *get_accessible*. A toplevel has
  one at the most, for the window and all that shows in it, its popups
  too.
. The window server answers with the event *wanted*, and sends it again
  whenever its value changes. The value is bits: 1, the tree, for a
  screen reader; 2, the spot, for a magnifier. With 0 nothing listens.
. While the tree is wanted, the program sends updates, each with the
  request *update*: a file, and how many of its first bytes are the
  update. The program has finished writing the file and does not change
  it again; a memory file is the usual one. The first update after
  *wanted* begins to ask for the tree holds the whole tree, and each
  later one what changed.
. The event *act* asks something of a node for the person: 0, give it
  the keyboard; 1, do what a click on it does; 2, scroll it into sight.
  A program may ignore any of them.
. While the spot is wanted, the request *spot* says where in the window
  the thing with the keyboard is (0), or where the text cursor is (1):
  a rectangle in the window's own points, or one with no width or no
  height for nowhere. The program sends it when the place changes, and
  the first time when *wanted* begins to ask for it. The magnifier's
  view goes there (*desktop*(1), *MAGNIFIER*). A place or a size of
  more than 1048576 points is taken as that many.

An update of more than 262144 bytes is a protocol error. One sent while
the tree is not wanted is dropped, and so is one whose file does not
hold that many bytes by its own length, as a pipe does not: the reader
waits on no program. A program that sends updates faster
than the reader reads them is told to stop when 64 wait, by a *wanted*
without the tree, and to start again once they are read; it then starts
over with the whole tree.

# AN UPDATE

An update is one JSON object, in UTF-8. Every key may be left out.

*root*
	The number of the node the tree starts at: the window's. Sent with
	the whole tree.

*focus*
	The number of the node that has the keyboard, when that is another
	than before.

*nodes*
	The nodes that are new or changed, each whole: a node sent again
	replaces the one of its number. A node that is no longer reached
	from the root, through the *children* of the nodes above it, is
	gone.

*say*
	Words to say that are no node's, as a program that names what it
	shows gives them: a list of objects with *text*, and *now*, true to
	say them at once, over what was being said.

A node is an object:

*id*
	The number the program knows the node by, which *focus*,
	*children* and the event *act* name it by: the same for as long
	as the node is the same thing.

*role*
	What the node is, one of the words below.

*name*
	What it is called: a button's words, a field's label, a window's
	title.

*value*
	What it holds: a field's text, a slider's value.

*hint*
	What else there is to say of it, as the key that chooses it.

*states*
	How it is, a list of the words below.

*at*
	Where it is in the window, as four numbers: x, y, width and
	height, in the coordinates of the toplevel's window geometry. The
	reader's mark is drawn around it.

*children*
	The numbers of the nodes within it, in their order.

*lines*
	For a *text* or a *terminal*: the rows of its text, at most 1024.

*caret*
	For those: where the text cursor is, as the row and then the
	character in it, both from 0.

*wrote*
	For a *terminal*: what was written to it since the update before,
	as a stream with its line ends. The reader says it as a console's
	writing is said (*consoled*(8), *SCREEN READER*).

# ROLES

[[ *Role*
:[ *What it is*
:[ *Said as*
|  *window*
:  A window's root.
:  window
|  *pane*, *group*
:  A part of a window, or things that belong together under a name.
:  its name
|  *label*, *status*
:  Words that are only read, or that say how things stand.
:  its name
|  *button*
:  Something to press.
:  button
|  *check*, *radio*
:  A box that is checked or not; one choice of several.
:  check box, radio button
|  *field*, *text*
:  A line to type into; text of several lines.
:  edit, text
|  *terminal*
:  A terminal's screen.
:  terminal
|  *list*, *item*
:  A list, and one item of it.
:  list; an item by its place, as *2 of 5*
|  *menu*, *menu-item*
:  A menu, and one row of it.
:  menu; a row by its place
|  *tabs*, *tab*
:  A row of tabs, and one tab.
:  a tab as tab, by its place
|  *dialog*, *alert*
:  A window that asks before the rest goes on; something to hear at
   once.
:  dialog, alert
|  *image*, *link*
:  A picture; something that leads elsewhere.
:  image, link
|  *progress*, *slider*
:  How far something has come; a value set by sliding.
:  progress, slider

A role the reader does not know is one of a later version: the node is
read by its name.

# STATES

*checked*, *expanded*, *collapsed*, *busy* and *minimized* are said
with the node by their own words, *disabled* as *unavailable*,
*invalid* as *not accepted* and *elevated* as *Administrator*. A
*check* or a *radio* without *checked* is said as *not checked*.

*selected*
	The node is the one chosen among its siblings. It is said of a tab.
	Of an item of a list or a row of a menu nothing more is said: the
	keyboard is on the one that is chosen.

*protected*
	What the node holds is secret, as a password is. The node is named,
	and neither its *value* nor its *lines* are ever said, shown on a
	braille display or read back with the reader's keys. A program
	marks every such field so, and is free to leave what it holds out
	of the update altogether.

*names-itself*
	For a *terminal*: its program names what it shows, in *say*, and
	what it draws is not to be read by its changes.

# WHAT IS SAID

Of a node the reader says its name, the word of its role, its value,
its place among its siblings where the table says so, its states and
its hint, in that order, with commas between: *Save, button*; *b.txt,
2 of 5*; *Shell, tab, 1 of 2, selected*; *Passphrase, edit,
protected*.

It says a node when the keyboard comes to it, and again when what it
is or how it is changes while the keyboard is on it. A program moves
*focus* as its keyboard focus moves, and sends a node again when its
name, value or states change. Only the window with the keyboard is
spoken for; updates of other windows are kept without a word.

# EXAMPLE

A window with a field and a button, the keyboard on the field:

```
{"root":1,"focus":2,"nodes":[
 {"id":1,"role":"window","name":"Sign in","children":[2,3]},
 {"id":2,"role":"field","name":"Passphrase","states":["protected"],
  "at":[16,48,288,32]},
 {"id":3,"role":"button","name":"Sign in","at":[208,96,96,32]}]}
```

The keyboard moves to the button, which is now busy:

```
{"focus":3,"nodes":[
 {"id":3,"role":"button","name":"Sign in","states":["busy"],
  "at":[208,96,96,32]}]}
```

# TRYING IT

Start the computer with the kernel flags *speech reader-log*, and
*readerd*(8) logs each thing it says. The test program's window says
what it holds and logs what the reader asks of it:

	/system/tests/posix/window-test access

# SEE ALSO

*desktop-reader*(8), *windowd*(1), *reader*(1), *readerd*(8),
*consoled*(8), *terminal*(1), *dukovo-boot*(7)
