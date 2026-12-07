<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0883. What the desktop's reader says, its keys, and the mark around what it reads

- Status: Accepted
- Date: 2026-11-29

## Context

The desktop's reader keeps a copy of what every window holds (ADRs
0880, 0881) and has a voice and a braille display through consoled
(ADR 0882). What it does with them is a matter of rules a person
learns once: what is said when, which keys ask for more, and what a
person who sees some of the screen is shown.

The consoles' reader has such rules (ADR 0324, ADR 0325). A person
who learned them at a console should not learn others for the desktop.

## Decision

- **A window is named as it takes the keyboard**, over what was being
  said: its title, the last part of its program's name unless the
  title has it, the word *window*, and *Administrator* for an elevated
  program's. Then the thing in it that has the keyboard, by its name,
  what it is, what it holds and how it is: *Save, button*; *b.txt, 2
  of 2*; *Passphrase, edit, protected*. With no window, *Desktop*.
- **A change is said by what changed.** When the keyboard moves
  within a window, the thing it came to is said. When the thing it is
  on changes, all of it is said if what it is or how it is changed,
  and only its value for one that is not typed into, as a slider's.
  What is typed into a field or a terminal is not said for each
  character twice: a terminal's writing is read as a console's is
  (ADR 0884).
- **Only the window with the keyboard is spoken for.** Updates of the
  others are taken in silently. Nothing is said while the desktop is
  not in front.
- **The window server's own things are read as a window's.** The row
  the list of windows or of a zone's offer chooses, the window menu
  and its rows, and a notification as it comes, once. What the window
  manager did to the window with the keyboard is said in a word:
  *maximized*, *restored*, *minimized*, *full screen*, a zone's name,
  *screen 2*, *desktop 3*, *closed*.
- **The reader key is Caps Lock or Insert, held.** With it:

  | Key | Says or does |
  |---|---|
  | Up, Down | the line above or below the review cursor |
  | Left, Right | the word before or after it |
  | Comma, Period | the character before or after it |
  | L | its line again |
  | A | every line from it down |
  | Tab, Shift+Tab | the next thing in the window, or the one before, without moving the keyboard |
  | Enter | presses the thing the reader is on |
  | F | what has the keyboard, and goes back to it |
  | T | which window this is |
  | N | the notifications that show |
  | M | turns the mark on or off |
  | H | these keys |
  | Page Up, Page Down | faster, slower |

  Ctrl alone stops the speech. The reader key pressed twice is the
  key itself. No program receives a reader command, and a modifier
  pressed with the reader key held stays the keyboard's.
- **The review keys walk a page of text.** A terminal and a text are
  their own rows, with the cursor where the program has it. Anything
  else is a row that says what it is, with the things in it under
  that. The same page is what a braille display shows, the rows
  around the cursor's when there are more than a display is given.
- **The mark.** Around the thing the reader is on, the window server
  draws a box two pixels wide in the theme's `reading-mark-color`,
  amber by default, with a line of black outside it, so that it
  reads on any ground. `reader.mark` in `windowd.json(5)` turns it off for good,
  and the reader's M for now.
- **A protected thing is named and never read:** not said, not on the
  page the review keys walk, not on the display.

## Alternatives

- **A separate set of keys for the desktop**, as other readers have
  for their browse and focus modes. The consoles' keys cover lines,
  words and characters already; the desktop adds the five that are
  about windows and the things in them.
- **Saying every change in every window.** A build in a background
  terminal would talk over what the person works on.

## Consequences

- The keys are in one table, in `reader(1)`, for the consoles and the
  desktop.
- What the keyboard moves to within a program's window is said after
  what is still being said, and what the window server's own lists
  and menus choose at once, over it: a person who steps through a
  menu hears the row they are on, not the rows they passed.
- A key that is held does not repeat a reader command yet, and the
  spot a program reports is not used until the magnifier; both are
  in `docs/deferred.md`.
