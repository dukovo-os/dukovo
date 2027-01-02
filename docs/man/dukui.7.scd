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
  hides when the pointer or a finger is. It hides too while another
  program has the keyboard.
- When a window opens, the focus is on its first element that takes it,
  or on the one the app asked for.
- When the focused element goes away, the focus moves to what took its
  place, else to the next element, else the previous one, else to the
  first control of the nearest group around it, and the screen reader
  says where it went.
- A disabled control, and one that is not shown, takes no focus.
- Touch takes no focus.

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
- _Ctrl+T_ opens a new tab beside the window, in an app whose windows can
  share a frame, and _Ctrl+Tab_ and _Ctrl+Shift+Tab_ show the next tab and
  the one before. See windowd(1).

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
may name the letter it wants. The items of a menu show theirs while _Alt_
is held; the buttons of a dialog do not yet (docs/deferred.md).

# TEXT AND FORMS

## FIELDS

A text field, a search field, a password field, a text area and a text
editor edit text in the same way, and a number field edits a number.

- The caret moves by character, so a letter with accents or an emoji is
  one step. _Ctrl_ with _Left_ or _Right_ moves by word, as the person's
  language divides words, and _Home_ and _End_ go to the ends of the line,
  _Ctrl+Home_ and _Ctrl+End_ to the ends of the text. _Shift_ with any
  movement extends the selection, and _Ctrl+A_ selects everything. A
  double-click selects a word and a triple-click a paragraph.
- _Backspace_ and _Delete_ remove a character, and with _Ctrl_ a word.
  In a text area and a text editor _Enter_ starts a new line and _Up_,
  _Down_, _Page Up_ and _Page Down_ move between lines. In a one-line
  field _Enter_ submits it and _Escape_ cancels.
- In text that mixes directions, _Left_ and _Right_ move the way the
  arrow points, unless the person chose to move in the order the text is
  written.
- _Ctrl+X_, _Ctrl+C_ and _Ctrl+V_ cut, copy and paste, and
  _Ctrl+Shift+V_ pastes as plain text. A password is never copied, and
  the screen reader does not read it letter by letter.
- A text editor opens and edits a document of many megabytes as it does a
  short one. It reads a file in the encoding and with the line endings the
  file had, and writes it back the same way.
- A field may limit its length, and says so when the limit stops the
  person.

## INPUT METHODS AND DEAD KEYS

Text that an input method is composing shows underlined at the caret, and
becomes part of the text when the person commits it. If the focus moves
away first, the composition is dropped. An input method may also delete
the text around the caret, and a field tells it the text there so that it
can correct a word. The on-screen keyboard and a password manager reach a
field the same way, and a field tells them what it holds (an e-mail
address, a code, a password) so that they offer the right layout or fill.

A dead key shows its accent at the caret. The next letter takes it, as
_Dead acute_ then _e_ gives an e with an acute; if the two do not
combine, both are typed. The same dead key again types the accent alone,
and _Escape_ or _Backspace_ takes it back.

_Ctrl+._ opens the emoji and symbols picker beside the caret. Typing
searches by name, the arrow keys move among the results, _Enter_ picks,
_Escape_ closes it. _Tab_ moves between the search field and the skin
tones, where the arrow keys choose the tone of the emoji that have one.
The picker keeps the last choices and the tone while the app runs. What the
person picks is typed into the field.

## UNDO IN TEXT

Typing is one step of undo until the caret is moved, the person starts
deleting, a line is ended, or a word is finished and the person pauses
for half a second. A paste, a cut, a drop, a replace and a taken
completion are each a step. The step is named by what it did, as in
_Undo Typing_ and _Undo Paste_, and an undo puts the caret where the text
came back and selects it.

Every text field keeps such steps of its own, up to a hundred, for as long
as it shows, and says when there is nothing to undo; the key goes no
further. Where the app records what is typed among the steps of the
window, Undo takes the last step of the window. A password field keeps no
steps.

## NUMBER FIELDS

A number field shows its number in the person's language, with their
decimal separator and digits, and reads what they type in the same way.
While the text is not a number, or is out of range, the field shows why
and sends nothing; when the focus leaves it goes back to the last value.
_Up_ and _Down_ step the value. A field for money keeps its amount
exactly, with no rounding error.

## CHOICES, SLIDERS AND FORMS

- A choice of a few is a group of radio buttons, a segmented strip or a
  box that opens a list of the others. In a radio group the arrow keys
  choose the item they reach; in a segmented strip they only move, and
  the item in focus is chosen as a button is. The group is one stop of
  _Tab_.
- A set of choices at once is a column of check boxes, or a strip of
  toggle buttons.
- A slider moves with the arrow keys by a hundredth of its range, with
  _Page Up_ and _Page Down_ by a tenth, and with _Home_ and _End_ to its
  ends; the screen reader reads its value in the person's formats and may
  set it.
- A form puts each control's label in a column before it, and puts the
  label above the control when the window is too narrow for both. The
  screen reader is told which label names which control.

## DATES, TIMES AND NAMES

An app shows dates, times, numbers, lists and people's names in the
person's language, calendar, hour cycle and first day of the week, in
the time zone the person is in. A view that shows today's date follows
midnight, and one that shows the time follows a change of zone or hour
cycle, with no work of the app's. A name is written in the order of its
language: family name first for Japanese, Chinese and Korean in an
interface of the same culture, and given name first elsewhere.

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
  the selected rows, as dragging them does, and _Alt+Left_ and
  _Alt+Right_ move them along a grid's row. They stay within their
  section unless the app lets rows cross sections.
- In a table, a click on a column's title sorts by it and _Shift_ with
  the click adds it as the next key, and dragging a title's end edge
  resizes the column. Where the app keeps the columns' layout, dragging
  a title moves its column, and the menu of a title chooses which columns
  show. Columns that a narrow window has no room for leave it until there
  is room again.
- In a tree, _Right_ opens an item, _Left_ closes it, and the star
  key opens everything below it.
- In a grid whose items fill each column down before the next, as the
  List view of files, the wheel and _Page Up_ and _Page Down_ scroll
  sideways, and the arrow keys go to the item on that side.
- A row can show a count at its end, such as the unread messages of a
  folder. The screen reader says it after the row's name, as in "Inbox,
  3 unread". A count of 0 shows nothing.

A view of files adds ways to choose with the pointer:

- A drag that begins where there is no item draws a frame, and selects the
  items it touches. _Ctrl_ held adds them to those selected or takes them
  out, _Shift_ held adds them, and the view scrolls while the pointer is
  held past its edge. _Escape_ puts the selection back as it was.
- A press where there is no item clears the selection, as _Escape_ does. A
  press of the secondary button there keeps it, and opens the menu of the
  folder.
- A press on a group's header selects the group.
- Items have check boxes where the app shows them, and from the first
  touch of a finger. A check box selects with no key held.
- Where the app opens items with one press, resting the pointer on an item
  selects it.
- The wheel with _Ctrl_ held sizes the items.

An item can be fainter than the rest, as one that was cut, or busy, with
words over it that say what is being done, such as "Deleting", and a
button that stops it. _Tab_ goes from the view to those buttons. A busy
item can be selected, and neither opened, renamed nor dragged.

In a list that lets the person rename its rows, _F2_, Rename in the
command palette, or a click on the name of a selected row after a pause
opens a field over the name, with all of it selected, and the screen
reader says "Rename" and the name. _Enter_, a click outside the field or
the focus leaving it renames the row, and _Escape_ keeps the name. While
the app refuses the name given, the field stays open and says why. In a
view of files _Tab_ and _Shift+Tab_ rename the item and go on with the
next or the one before, and the field opens with the name selected up to
its ending, so that typing keeps what kind of file it is. An app opens
the field itself with *cx.edit_row*(name, key), as after New.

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
them, a flick keeps it moving, and it stretches a little at the ends. The
pointer drags the thumb of a scroll bar, and a press beside the thumb
moves the content by a page.

The scroll bar's thumb, the pinned header and the section index's
highlight move with a coasting scroll while the app is busy. An app may
put marks on the bar, ticks for matches, errors or named places. A click
on a tick scrolls to it, the label of the place shows beside the thumb
while it is dragged, and the screen reader gets a menu that counts the
marks by kind.

An app moves a list or a scroll to a row or an edge with
*cx.reveal*(name, key) and *cx.scroll_to*(name, edge), and
*cx.scroll_to_row*(name, key) has the row first in view, for a list that
is to look as the person left it. A row in a folded section opens the
section first.

# MENUS, DIALOGS AND POPUPS

A menu, a tooltip, a popover and a hover card are windows of their own
that the window server places beside what they belong to: one that would
reach past the screen's edge is flipped to the other side or slid along
the edge. A dialog is a window of its own that is attached to its window
(*windowd*(1), *DIALOGS*). Their elements stay the window's: the focus,
the commands and the screen reader's tree are the window's.

## MENUS

- _F10_, or _Alt_ pressed and let go alone, opens the first menu of the
  window's menu bar, and a press on a title opens its menu below it. With
  a menu open, _Left_ and _Right_ go to the menu beside it (swapped in a
  window read from right to left), and _Escape_ closes it.
- In a menu, _Up_ and _Down_ move among the items, _Home_ and _End_ go to
  its ends, typed letters go to the next item that starts with them, and
  _Enter_ runs the item. They begin at the item that is lit, whether by
  the keys or by the pointer. A menu that a press opened has none lit
  until the pointer or a key chooses one: _Down_ takes its first item
  then, _Up_ its last, and _Enter_ runs nothing. An item that opens a
  submenu does so with _Right_ (_Left_ in a window read from right to
  left) and the submenu closes with the opposite arrow. A submenu is
  built when it opens.
- A submenu opens under a pointer that rests on its item for 250 ms, and
  closes when the pointer rests as long on another item; it takes longer
  for a person who asked for more time in the accessibility settings.
- An item that cannot run is shown dimmed and says why; one with a check
  mark or a dot shows what is on, and running it sets the other value.
- The context menu of the focused element opens with the menu key or
  _Shift+F10_, and of the element under the pointer with a secondary
  press. Menu buttons and split buttons open their menus from the button,
  or from the arrow beside it.
- The standard menus (File, Edit, View, Format, Window and Help) hold the
  standard commands of the focused element; Edit offers the commands the
  focused field handles.
- Running an item closes every menu and puts the focus back where it was.
  A press outside the menus closes them and does nothing else.

## DIALOGS

A modal dialog is attached under its window's title bar, the window is
dimmed, and it takes no input until the dialog is answered. The focus
goes to the dialog's first text field, else to its default button, and
back to where it was when the dialog closes.

- _Enter_ presses the default button, the first one the app lists or the
  one it marks, unless the focus is on another button. A button for a
  destructive command is never the default: a dialog whose only choices
  are destructive has Cancel as its default.
- _Escape_ and the dialog's close button answer as Cancel does.
- A command that asks for confirmation shows a task dialog with the
  question before it runs, and runs only on yes.
- A task dialog shows its main instruction, its text, its buttons or
  command links, a check box such as "Don't ask me again", details behind
  "Show details", and a footer.

## TOOLTIPS, POPOVERS AND HOVER CARDS

- A tooltip shows after the pointer or the keyboard's focus rests on its
  element for half a second, at once for the next one while a tooltip
  shows, and goes a tenth of a second after both leave. A press hides it
  until the pointer or the focus is on another element, and _Escape_
  closes it. A hover card shows after 700 milliseconds and stays while the
  pointer is over the element or the card. A tooltip takes no input; a
  card takes the pointer, so the person moves into it and uses its
  controls, and from the keyboard its controls are reached from Show
  Details, which opens the card as a popover.
- A popover opens from its button or its element, takes the focus and
  closes with _Escape_ or a press outside it, and the focus goes back to
  its element.
- With the person's setting for reduced transparency on, a popup is
  drawn opaque.

## THE UNDO BAR AND NOTES

A command that can be undone offers the undo in a bar at the window's
foot, such as "3 notes moved to the trash" with an Undo button, and a
command that changed nothing to undo may show a short note in the same
bar, such as "Link copied", with at most one button. The bar stays for
the time the person's accessibility setting gives, longer while the
pointer or the focus is in it, and goes when another bar is shown or
when the person does something that records an undo step. _F6_ moves the
focus into the bar and back to where it was. The screen reader reads the
bar's text as a polite status.

# WEB PAGES

An app can show a web page as a part of its window. The page is loaded by the
system's web engine in a sandbox beside the app's (*bundle*(1), WEB PAGES), and
what it asks for the app's window asks, so every app's pages work alike:

- A link to a site that the page is not meant for opens in the person's web
  browser.
- *Ctrl+F* finds text on the page, in a bar above it. The standard shortcuts for
  back, forward, reload and zoom work, and so do those for the clipboard.
- A question of a script's is headed by the site that asks, such as "example.org
  says", and holds the page alone, not the app. From the second in a row on it
  can be answered with "Don't let this page ask again".
- Files are chosen in the system's chooser, and the page gets those alone. A
  download asks where it goes and shows in a bar under the page.
- A site that cannot prove its name is not shown, and no button goes past that.
- In a message, pictures from the web are not loaded until the person asks for
  them, since loading them can tell the sender that it was read.
- A page puts something on the clipboard, or reads it, only when the person
  copies or pastes.
- The screen reader reads a page as a part of the window.

An AI client can neither read a page nor steer it.

To sign in with an account at another company an app has the system open a window
of its own (*sign-in-window*(1)). The app sees neither the page nor the password.

# WHILE AN APP RUNS

## SUBSCRIPTIONS AND THE DATE

An app's timers, streams and file watches last as long as its state asks
for them. While none of a component's windows can be seen, its timers pause
and its reconnecting streams are not connected, unless the app keeps them
going in the background. A timer fires once when the window shows again,
and does not make up the times it missed. A view that reads
*system::today* is built again after midnight.

## ENERGY, MEMORY AND THE NETWORK

On battery, and while the machine saves power or runs hot, an animation
that runs by itself shows fewer frames a second. DukUI holds background
tasks on a low battery. When the system wants memory back, DukUI gives up
its caches and asks the app's components and models to trim theirs. An app
reads how far the network reaches and whether it is metered, and needs no
permission for it. A reconnecting stream waits while there is no network.

## GAMES

A game opens over the whole screen unless its app says otherwise, and after
that as the person last left it. _F11_ changes between the whole screen and a
window. A game that is steered with the mouse may hold the pointer, though not
before the person has pressed a key or a button in its window. _Super_ gives
the pointer back, and so does going to any other window. The game holds it
again only after another press.

## THE INSPECTOR

*Ctrl+Shift+I* in a debug build, or in an app run with *DUKUI_INSPECT=1*,
opens a window that shows what the app is made of and what it does; see
*dukui-inspector*(7).

# SEE ALSO

*bundle*(1), *dukui*(1), *dukui-gallery*(1), *sign-in-window*(1),
*dukui-commands*(5),
*dukui-documents*(7), *dukui-inspector*(7), *dukui-print*(7),
*dukui-reserved*(7),
*dukovo-global-shortcuts*(7), *dukovo-accessibility*(7), *windowd*(1)
