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
of the installed system, which the desktop's reader then follows. A person
turns it on for themselves at the sign-in screen, from its accessibility
menu, or in their session with *session reader on* (*session*(1)).

# THE PROTOCOL

The protocol's file, with every request and event, is
_dukovo-accessibility-v1.xml_ of the window protocols. In short:

. The program binds *dukovo_accessibility_manager_v1* and asks it for
  the accessible object of a toplevel, *get_accessible*. A toplevel has
  one at the most, for the window and all that shows in it, its popups
  too. From version 3 the desktop asks for one of each of its panels'
  surfaces, *get_shell_accessible*.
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
. Version 2 adds the request *update_part* and the event *act_on*,
  which a program of version 1 neither sends nor is sent. The program
  and the window server speak the lower of the two versions they have.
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
than the reader reads them is told to stop when 64 updates, or more than
64 pieces of updates (see below), wait, by a *wanted* without the tree,
and to start again once they are read; it then starts over with the whole
tree.

# AN UPDATE IN PIECES

A window whose whole tree does not fit one file of 262144 bytes sends it
in pieces. Each piece but the last is an *update_part* request, which
has the same two arguments as *update*: a file and how many of its first
bytes are the piece. The *update* request that follows sends the last
piece. The reader reads the pieces and that last file together, in their
order, as one update, so a piece may end in the middle of a character,
and the JSON is whole only once all of them are there. Nothing is said of
the update before its last piece comes.

A piece of more than 262144 bytes, or an update of more than 64 pieces,
the last included, is the *too_large* protocol error: an update holds
16 MiB at the most. Pieces sent while the tree is not wanted are dropped
with the update they begin, and so is an update one of whose files is
not at least as long as its piece says. A window that goes takes the
pieces that were sent for it with it.

The window server tells the reader which version each window's program
speaks (*dukovo_reader_v1*), before the window's first update, and
passes on each piece as it comes. A program asks the version of the
window server's object first: *update_part* is a protocol error for one
that speaks version 1.

# WHAT THE READER ASKS

The reader asks the person's wishes of a node with the events of the
accessible object, and a program ignores any it cannot do. *act* carries
the first three actions, which have no argument. *act_on* carries the
others, each with its argument, a UTF-8 string, and only a program that
speaks version 2 is sent it:

[[ *Action*
:[ *Value*
:[ *Argument*
|  *focus*, *press*, *show*
:  0, 1, 2
:  none (the event *act*)
|  *set_value*
:  3
:  the value as the node's *value* key says it: a field's text, or a
   slider's number as _37.5_
|  *increment*, *decrement*
:  4, 5
:  none; the value goes a step up or down, by the *step* of its *range*
|  *expand*, *collapse*
:  6, 7
:  none; the node's children show, or fold away
|  *set_selection*
:  8
:  four numbers from 0 with a space between: the row and the character
   of the selection's anchor, then those of its end, where the text
   cursor goes, as *caret* counts them; both the same is no selection,
   with the cursor there
|  *show_menu*
:  9
:  none; the node's context menu opens
|  *run*
:  10
:  the *id* of one of the node's *commands*

A program checks an argument as it checks anything a person types. The
node's *actions* key says which of them it takes.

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

Version 2 of the format holds version 1's, and a key of version 1 means
what it meant. Every key below may be left out, and a program of
version 1 may send them too: the reader reads both the same way. The
roles and states of version 2 follow below.

*description*
	What more there is to know of the node, said after its value: a
	list row's other texts.

*placeholder*
	For a field that is empty: what it shows in its place, which is said
	when the field holds nothing.

*reason*
	Why the node cannot be used, or why what it holds is not accepted:
	said after *unavailable* or *not accepted*.

*level*
	A *heading*'s level, from 1, or how deep a *tree-item* is, from 1.

*range*
	Where a node's value is in its range, as an object: *min* and *max*,
	*step* where it moves by steps, and *now*, the value, which a
	progress bar that does not know how far it has come leaves out. Said
	as the value where *value* is empty, as a number: a program that
	wants a unit said writes it in *value*.

*set*
	The node's place among the items of its set, from 1, and how many
	those are, as two numbers: a list of a million rows that sends only
	those in view says [37, 1000000] of the thirty-seventh. Said in
	place of the place among the nodes sent.

*count*
	For a *list*, a *grid*, a *table* or a *tree*: how many items or
	rows it holds in all, of which its *children* may be some.

*columns*
	For a *grid* or a *table*: how many columns it has.

*cell*
	For a *cell*, a *grid-cell*, a header or a *row*: its row and its
	column, both from 1.

*actions*
	What the node takes beside the keyboard and being scrolled into
	sight, which every node can: a list of *press*, *set-value*,
	*increment*, *decrement*, *expand*, *collapse*, *set-selection* and
	*show-menu*. The reader's keys that raise or lower a value, expand
	or fold a node and open its menu ask only what the node lists;
	*Enter* presses any node, and the reader runs a command from the
	node's *commands*, whatever *actions* lists.

*commands*
	The commands the node offers, in the order of its menu, as a list of
	objects with an *id* the program knows the command by and a *name*.
	The action *run* runs one by its *id*. At most 256 are kept, and a
	command whose *id* or *name* is longer than 256 bytes is dropped.

*relations*
	The other nodes it has to do with, each a list of numbers:
	*labeled-by*, *described-by*, *controls*, *details*,
	*error-message* and *flows-to*. At most 256 are kept of each.

*live*
	How the node is heard when its name, value or states change while
	the keyboard is elsewhere: *polite*, after what is being said, or
	*assertive*, at once. What is there as the window opens is not said.

*language*
	The language of the node's text as a BCP 47 tag, where it is not the
	window's.

*selection*
	For text: where the selection begins and ends, as four numbers, the
	row and the character of each, as *caret* counts them. The end is
	where the text cursor is.

*first-line*, *line-count*
	For a long text of which the rows near its view are sent: the row of
	the whole text that the first of *lines* is, from 0, and how many
	rows the whole text has.

A tree holds 8192 nodes at the most, and a node over that is dropped. Its
nodes' text, as the reader counts it, is 32 MiB at the most, and a node
that would take it over is dropped. A node keeps 1024 *lines*.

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
|  *alert-dialog*
:  A dialog that tells of something wrong and asks what to do.
:  alert dialog
|  *toolbar*, *menu-bar*
:  A row of commands; a window's menu bar.
:  toolbar, menu bar
|  *status-bar*, *navigation*
:  A bar at a window's foot that says how things stand; a way to move
   between the window's places, as a breadcrumb.
:  status bar, navigation
|  *check-menu-item*, *radio-menu-item*
:  A row of a menu that is checked or not; one that is one choice of
   several.
:  a row by its place, checked or not checked
|  *heading*
:  Words that head what follows them, at a *level*.
:  heading level 2; heading with no level
|  *toggle-button*
:  A button that stays pressed or not.
:  toggle button, pressed or not pressed
|  *popup-button*
:  A button that opens a menu or a popup.
:  popup button
|  *switch*
:  A switch that is on or off.
:  switch, on or off
|  *radio-group*
:  The choices of which one is chosen, as *radio*s.
:  radio group
|  *combo-box*
:  A choice of several shown one at a time, which opens a list.
:  combo box
|  *spin-button*
:  A number set by steps, with buttons up and down.
:  spin button
|  *meter*
:  A measure within a range, as a disk's fullness.
:  meter
|  *search-field*
:  A line to type a search into.
:  search edit
|  *password-field*
:  A line to type a password into: always protected, with or without
   the state.
:  password edit, protected
|  *date-field*, *time-field*
:  A field for a date; a field for a time of day.
:  date edit, time edit
|  *document*
:  Text that is read and not typed into, as a page.
:  document
|  *grid*, *grid-cell*
:  Items in rows and columns, and one of them.
:  grid; a cell by its row and column
|  *table*, *row*
:  A table, and one row of it.
:  table, with how many rows; a row as *row 4*
|  *cell*
:  A cell of a table's row.
:  a cell by its row and column, as *row 4, column 2*
|  *column-header*, *row-header*
:  The heading of a table's column; of its row.
:  column header, row header
|  *tree*, *tree-item*
:  Items that hold items, folded and unfolded, and one of them, at a
   *level*.
:  tree, with how many items; an item by its place and *level 3*
|  *tab-panel*
:  The page a tab shows.
:  tab panel
|  *chart*
:  A chart, read by its series and points.
:  chart
|  *video*, *web-view*
:  A video; a web page in the window.
:  video, web view
|  *tooltip*
:  Words that show while the pointer is on something.
:  tooltip
|  *canvas*, *gpu-view*
:  A picture a program draws itself, or the graphics card draws, with
   its description.
:  canvas, graphics view
|  *separator*
:  The line between two panes, which moves to give one of them more
   room.
:  separator

A role the reader does not know is one of a later version: the node is
read by its name.

An item of a *list*, a menu, a *tree* or a tab, and a *radio*, is said
by its place among the nodes of its role within the node it is in,
unless it has a *set*. A *list*, *grid*, *table* or *tree* with a
*count* is said with how many items or rows it holds: _Files, list,
1,000,000 items_. The numbers are written with a comma between the
thousands.

# STATES

*checked*, *expanded*, *collapsed*, *busy* and *minimized* are said
with the node by their own words, *disabled* as *unavailable*,
*invalid* as *not accepted* and *elevated* as *Administrator*. A
*check* or a *radio* without *checked* is said as *not checked*.

*selected*
	The node is the one chosen among its siblings. It is said of a tab,
	and of an item of a node that is *multiselectable*. Of an item of
	another list or a row of a menu nothing more is said: the keyboard
	is on the one that is chosen.

*protected*
	What the node holds is secret, as a password is. The node is named,
	and neither its *value* nor its *lines* are ever said, shown on a
	braille display or read back with the reader's keys. A program
	marks every such field so, and is free to leave what it holds out
	of the update altogether.

*names-itself*
	For a *terminal*: its program names what it shows, in *say*, and
	what it draws is not to be read by its changes.

Version 2 of the format adds these states, which a program of version 1
may send too:

*mixed*
	A check that is neither checked nor not, as one for several things
	of which some are checked. Said as *partly checked*, in place of
	*checked* and *not checked*.

*pressed*
	A *toggle-button* that is pressed. A toggle button is said as
	*pressed* or *not pressed*. A *switch* is said as *on* with *checked*
	and *off* without it.

*required*
	It must be filled in. Said as *required*.

*read-only*
	What it holds can be read and not changed. Said as *read only*.

*multiline*
	A *field* of several lines. Said as *multiline edit*.

*modal*
	A dialog that keeps the rest of its window from being used. Said as
	*modal*.

*visited*
	A *link* that was followed. Said as *visited*.

*has-popup*
	It opens a menu or a popup. Said as *has menu* for a *popup-button*
	and for a node that has *commands*, and as *has popup* for any
	other.

*multiselectable*
	More than one of its items can be selected. Said as
	*multiselectable*.

*read-as-one*
	The node is read as one thing, with what is within it: a row of a
	list whose parts are not reached one by one. The reader says the
	node's own words and then those of each node in its *children*, in
	one line, and its Tab steps over those nodes.

# WHAT IS SAID

Of a node the reader says its name, the word of its role, how many
items it holds, its value, its description, its place, its level or its
cell, its states and its hint, in that order, with commas between:
*Save, button*; *b.txt, 2 of 5*; *Shell, tab, 1 of 2, selected*;
*Passphrase, edit, protected*; *Your files, heading level 2*;
*Pay rent, 37 of 1,000,000*; *Delete, button, Moves the file to the
bin, unavailable, Nothing to delete*.

Where *value* is empty, the value said is the *now* of *range*, as a
number, and where that is empty too, the *placeholder* of a field. A
node's *reason* follows *unavailable*, or *not accepted* where it is
invalid. A *set* is said in place of the place among the nodes sent, and
wins over the node's own count. *first-line* and *line-count* are not
said.

It says a node when the keyboard comes to it, and again when what it
is or how it is changes while the keyboard is on it, or only the value,
for a slider whose value or *now* moved. A program moves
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

A window of version 2, in pieces of which only the last is shown whole
here, with a slider that takes a step and a row with two commands:

```
{"id":3,"role":"slider","name":"Volume",
 "range":{"min":0,"max":100,"step":5,"now":40},
 "actions":["increment","decrement"]}
{"id":4,"role":"item","name":"Pay rent","set":[37,1000000],
 "commands":[{"id":"task.pin","name":"Pin"},
             {"id":"task.share","name":"Share"}]}
```

The reader says *Volume, slider, 40*, and with its Equal key sends
*act_on* with the action 4, *increment*; the program sends the slider
again with *now* at 45, and the reader says *45*. For the row it says
*Pay rent, 37 of 1,000,000*; its C key chooses *Pin, command, 1 of 2*
and its Enter sends *act_on* with the action 10, *run*, and the argument
*task.pin* (*desktop-reader*(8), *KEYS*).

# DUKUI PROGRAMS

A program built with DukUI, the UI kit, writes its tree itself and
sends it as this page describes, in version 2 and in pieces, and only
while someone listens. DukUI builds the tree with AccessKit from what
each widget writes while the window is laid out, and the window's
platform layer writes AccessKit's updates as the format above: an
update holds the whole tree when a reader begins to listen and after
that only the nodes that differ from those sent, and none when nothing
does. A node keeps its *id* for as long as its widget lives. The window
is the root, named by its title, and the order of a node's *children* is
the order of the widgets, which is the reading order and the focus
order.

Each widget of DukUI writes these:

[[ *Widget*
:[ *Role*
:[ *Name, value and states*
:< *Actions*
|  *text*
:  *label*, or *heading* at its *level*
:  The words it shows, as the name, and its *lines*
:  none
|  *image*, *icon*
:  *image*
:  The description the app gave. One made with *decorative* writes no
   node.
:  none
|  *swatch*
:  *image*
:  Its description, as the name
:  none
|  *button*
:  *button*
:  The command's label as the name, its hint as the *description*, and
   the texts of its content, in reading order, as the value
:  *press*
|  *toggle*
:  *check*, *switch* or *toggle-button*
:  The command's label, the value as *checked* (as *pressed* for a toggle
   button), and the texts of its content as the value
:  *press*
|  *progress*
:  *progress*
:  A fraction as a *range* from 0 to 1 with its *now*; a bar that does
   not know how far it has come as *busy*, with no *now*
:  none

A control that is not available writes *disabled* and the *reason* the
command gives, which the reader says after *unavailable*, and takes no
*press*. A control with a command that has others to offer lists them in
*commands*, and the action *run* runs one by its *id*. A node's *at* is
its place in the window after every offset, scale, rotation and
quarter turn above it.

The words a text shows are sent as *lines*: the rows of its layout, each
at most 255 characters long, so that a reader counts a row's words in
bytes as AccessKit does. A text of more rows than a node keeps (1024) is cut
there. A reader moves through a text by
character, word and line from these rows.

# TRYING IT

Start the computer with the kernel flags *speech reader-log*, and
*readerd*(8) logs each thing it says. The test program's window says
what it holds and logs what the reader asks of it. It is in the lab's image and in what *ob run*
starts (*ob*(1)), and in no release:

	/system/tests/posix/window-test access

It describes the window in version 1. With *v2* after *access* it
describes a window with a heading, a slider, a button with a
description and a list of a million rows, sends its first tree in
pieces of 4096 bytes, and logs *step pieces-N* for how many pieces went
and each action with its argument, as *step asked-run-136-task.pin*.

	/system/tests/posix/window-test access v2

# SEE ALSO

*desktop-reader*(8), *windowd*(1), *reader*(1), *readerd*(8),
*consoled*(8), *terminal*(1), *dukovo-boot*(7), *dukui*(1)
