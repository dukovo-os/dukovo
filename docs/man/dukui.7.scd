dukui(7) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

dukui - how a DukUI app takes the person's input

# DESCRIPTION

DukUI is Dukovo's UI kit. Every window an app draws with it takes the
keyboard, the pointer and touch in the same way, and no app has to
build any of what this page describes. It is written for the person who
uses such an app, and for whoever tests one. The commands an app
declares are described in *dukui-commands*(5), the names DukUI keeps
for itself in *dukui-reserved*(7), and the program that writes and
builds an app in *dukui*(1).

# INPUT

## FOCUS

A window has one focused element at a time, and keys go to it first.

- *Tab* moves the focus to the next element in reading order, and
  *Shift+Tab* to the previous one. Reading order follows the layout and
  mirrors with it: in a window read from right to left the first element
  is the one at the right.
- A group that acts as one stop (a toolbar, a set of radio buttons, tabs,
  a list, a menu) is entered once. Tab lands on the item last focused in
  it, or on its first, and the arrow keys move among its items.
- The focus ring is 2 pixels wide. It shows once a key has been used and
  hides when the pointer or a finger is.
- When a window opens, the focus is on its first element that takes it,
  or on the one the app asked for.
- When the focused element goes away, the focus moves to what took its
  place, else to the next element, else the previous one, else to the
  first control of the nearest group around it, and the screen reader
  says where it went.
- A disabled control, and one that is not shown, takes no focus.
- Touch takes no focus, except into text controls and lists.

## KEYS AND THE NEAREST COMMAND

Most keys run a command: _Ctrl+S_ saves, _F2_ renames. The same key can
mean more than one thing in a window, such as Delete in a list and in a
search field, so a key goes to the nearest of these, in this order:

. A widget that takes keys for itself, such as a game's or a drawing's
  canvas.
. A text control's own editing keys: the arrows, Home, End, Backspace,
  _Ctrl+A_ and the rest.
. The commands of the elements that are on the focus path, from the
  focused element outward, so that a row's own command wins over its
  list's, and the list's over the window's.
. The commands of the rest of the window, in the order it shows them.
. DukUI's own commands: Undo, Redo, the palette, the shortcuts window
  and Quit.
. The window, whose Tab and arrow keys move the focus.

The nearest command is the one that runs. When it cannot run, because
nothing is selected or because the data is still loading, nothing
runs, the screen reader says why, and the key does not go on to a
command further away: a key never does more than the person expects
where they are working.

A shortcut on a command that switches something on or off flips what the
control shows. A shortcut on a command with arguments, such as Delete,
runs the command with the arguments of the nearest element that offers
it, such as the notes selected in the list that has the focus.

## SEQUENCES

A shortcut may be two chords in a row, written with a space between
them: _Ctrl+K Ctrl+C_. After the first chord the window waits for the
next key, which only finishes a sequence: if it is not the second
chord, the keys do nothing.

## THE KEYMAP

A shortcut's letter is the character on the key the person presses, as
their keyboard layout gives it: _Ctrl+Z_ is the key labeled Z on a
French or a German keyboard. On a layout that has no Latin letters,
such as Russian, Greek and Arabic, the key's letter on the US layout is
used, so shortcuts keep working (ADR 1033).

The standard commands that every app means the same by (Copy, Paste,
Find, Zoom In and the rest of *dukui-reserved*(7)) have the keys of the
desktop style, which an app cannot change. Horizon's include:

- _Ctrl+Z_ is Undo, and _Ctrl+Shift+Z_ and _Ctrl+Y_ are Redo.
- _Ctrl+X_, _Ctrl+C_ and _Ctrl+V_ are Cut, Copy and Paste.
- _Ctrl+A_ is Select All and _Ctrl+F_ is Find.
- _Ctrl+Q_ quits the app.
- _Ctrl+?_ shows the keyboard shortcuts.
- _Ctrl+Shift+P_ opens the command palette.

The person's own bindings replace every key a command had, by the
command's ID (ADR 1031). The person's settings will hold them, and
Settings will edit them; until Settings does, a binding is read from
no file, and the keys are the style's and the app's.

## UNDO AND REDO

Every window has one history of what the person did in it, whoever sent
the command: a button, a shortcut, a script or another program's call
are undone alike (ADR 1032). *Undo* and *Redo* are labeled with what
they take back, as in "Undo Move Task".

- A run of typing into one field, or of dragging one slider, is one
  step. A run ends at a pause of a second, when the focus moves, or when
  something else is done. A step that ends where it began is dropped.
- A job that runs in the background, such as moving files to the trash,
  is one step with the command that began it, and one Undo takes it
  back. A job that fails or is canceled leaves no step. While such a job
  has not recorded anything, Undo passes over it.
- When what a step names no longer exists, because it was deleted in
  another window, Undo drops the step, says that it can no longer be
  undone, and changes nothing else. Pressing it again undoes the step
  below. A step that cannot run for another reason, such as data that is
  still loading, dims Undo and says why.
- A change to something that every window shows, such as a note's title,
  is in the history of the window that made it. Undoing it in one window
  sets the title back to what it was before, in every window.

## THE PALETTE AND THE SHORTCUTS WINDOW

_Ctrl+Shift+P_ opens the command palette over the window. It lists
every command the person could run from where they are: those of the
elements on the focus path and of the window's menus, and the standard
commands, each with its key and whether it can run now, the one run
last first. Typing searches the commands' labels and keywords in the
person's language and in English. _Up_ and _Down_ choose, _Enter_ runs
the chosen command exactly as its control or its key would, and a
command that cannot run says why instead. _Escape_ closes the palette,
and the focus goes back to where it was.

_Ctrl+?_ opens the shortcuts window: every command that has a key or a
controller button, with them, grouped as the menus group commands and
searchable in the same way.

## THE CLIPBOARD

A copy and a paste are the person's, and the rules hold every program,
whatever kit it is made with (*windowd*(1), *CLIPBOARD*).

- An app reads the clipboard only because the person pasted: from a key,
  a menu item or a button the person used. A paste that a timer, a task
  or a script asks for gets nothing, and the log names the command.
- A copy asked for by a script, a client or a web page does nothing. A
  copy that the app itself asks for, with no command of the person's
  behind it, works only within a second of the person's key or button
  press in the window.
- The window server gives the clipboard to the program whose window has
  the keyboard, and takes a copy from it, only within a second of that
  program's own key or button press.
- A password or other secret is copied as sensitive: it is marked so a
  clipboard history leaves it out, and the app takes it off the
  clipboard after 90 seconds unless something else was copied since.
- An app learns which kinds the clipboard holds (text, a picture, files)
  without reading them, and Paste is dimmed, with the reason, when there
  is nothing the app can paste.

## TOUCH TARGETS

A finger lands on the control whose touch target holds the place it
touched. A control's touch target is 40 by 40 pixels around its center,
and never smaller than the control, so a small icon button is as easy to
hit as a large one. Where two targets meet, the control whose center is
nearer wins. A touch hides the focus ring.

## ACCESS KEYS

While _Alt_ is held, a button shows one letter of its label underlined,
and _Alt_ with that letter presses it. DukUI chooses the letters from
the labels so that no two buttons of a window share one. A translation
may name the letter it wants. Menus and dialogs show their access keys
once they are drawn by DukUI.

# LISTS AND SCROLLING

A list, a grid of icons, a table and a tree take the keyboard, the
pointer and touch alike, and show only the rows in view, so a list of a
million items opens and scrolls as a list of fifty does.

## SELECTING AND MOVING

- A click selects a row, _Ctrl_ with a click toggles one, and _Shift_
  with a click extends from the first. The arrow keys move and select,
  _Shift_ with them extends, _Ctrl_ with them moves without selecting,
  _Space_ toggles the row, and _Ctrl+A_ selects every item. _Enter_ or a
  double-click activates a row.
- Letters typed together move to the first row whose name starts with
  them. A pause starts a new word.
- In a list that lets the person reorder, _Alt+Up_ and _Alt+Down_ move
  the selected rows. They stay within their section unless the app lets
  rows cross sections.
- In a table, a click on a column's title sorts by it and _Shift_ with
  the click adds it as the next key, and dragging a title's end edge
  resizes the column.
- In a tree, _Right_ opens an item, _Left_ closes it, and the star
  key opens everything below it.
- A row can show a count at its end, such as the unread messages of a
  folder. The screen reader says it after the row's name, as in "Inbox,
  3 unread". A count of 0 shows nothing.

## SECTIONS

A list may group its rows under headers, as Mail does by day. A header
is not a row: it is not selected, moved or found by typing. The header
of the section at the top stays there while its rows scroll under it.
The screen reader reads each section as a group named by its header, and
a header as a heading with its count.

- A list that folds its sections folds one with _Left_ on its header, or
  with a click, and opens it with _Right_.
- A list with a section index shows the sections' short names along its
  end edge. A press or a drag along it jumps to a section, and the
  keyboard reaches it as a list of links after the list.
- _Ctrl+Minus_ shows only the headers, as a grid, in a list that allows
  it. A header chosen there, and _Ctrl+=_, zoom back in at that section.
  Pinching waits for the touchpad's gestures.

## SCROLLING

The wheel, the arrow keys, _Page Up_, _Page Down_, _Home_ and _End_
scroll a list. A notch of the wheel moves three lines of text. A drag
with a finger, or two fingers on a touchpad, moves the content with
them, a flick keeps it moving, and it stretches a little at the ends.

The scroll bar's thumb, the pinned header and the section index's
highlight move with a coasting scroll while the app is busy. An app may
put marks on the bar, ticks for matches, errors or named places. A click
on a tick scrolls to it, the label of the place shows beside the thumb
while it is dragged, and the screen reader gets a menu that counts the
marks by kind.

An app moves a list or a scroll to a row or an edge with
*cx.reveal*(name, key) and *cx.scroll_to*(name, edge). Revealing a row
in a folded section opens the section first.

# SEE ALSO

*dukui*(1), *dukui-commands*(5), *dukui-reserved*(7),
*dukovo-global-shortcuts*(7), *dukovo-accessibility*(7), *windowd*(1)
