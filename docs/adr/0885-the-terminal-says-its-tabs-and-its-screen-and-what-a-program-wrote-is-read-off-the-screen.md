<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0885. The terminal says its tabs and its screen, and what a program wrote is read off the screen

- Status: Accepted
- Date: 2026-11-29

## Context

The terminal (ADR 0860) is where a person who works at the keyboard
spends the desktop's time, and it is the first program that says what
its windows hold (ADR 0880). Its screen is `alacritty_terminal`'s
(ADR 0864): a grid of cells, which the terminal draws from.

A reader says of a terminal what its program writes, as it is
written (ADR 0884). consoled knows what was written to a console,
because it interprets the bytes itself and marks the cells it has
said. The terminal's screen is a library's, which takes the bytes and
keeps the cells, and says nothing of which are new.

A shell's line editor draws its line again for each key. A reader
that took the bytes for what was written would say the line once for
every key.

## Decision

- **A window is its row of tabs and one screen.** The window's node
  holds the row, a node for each tab with the one in front
  `selected`, and the screen of the tab in front, a `terminal` with
  its rows as they show, without the blanks at their ends, and its
  cursor. The screen has the keyboard. A tab's numbers are its own
  for as long as it is open, wherever in the row it stands.
- **What a program wrote is what the screen shows that it did not
  show.** The terminal keeps the rows it last told the reader. For
  the next update it finds how far the screen scrolled, by the rows
  above the cursor's that still show, and sends as written the text
  that is new on each row, from the first character that differs to
  the last, as a stream with its line ends. A line drawn again as it
  was has nothing new; a cursor that moved wrote nothing; a screen of
  another size was laid out anew, and nothing on it is new.
- **Blanks and a bare line end are told by the cursor.** A blank a
  program wrote is a cell like one it never wrote. On the cursor's
  row, the blanks between where the row ended and the text that is
  new, and those the cursor stands past the text by, are sent as
  written, so that a typed line keeps the blanks between its words.
  A cursor that went down to the start of a row with nothing on it or
  under it ended a line, as a shell does when Enter is typed and the
  command has written nothing yet.
- **A program that names what it shows is left to.** The terminal
  scans what a tab's program writes for `OSC 7700` (ADR 0325), which
  its screen takes no notice of. The text is passed on as words to
  say at once, the screen has the state `names-itself` from then
  until the program leaves the alternate screen or resets the
  terminal, and what it draws meanwhile is not sent as written.
- **At most one update for each picture.** The reader is told as the
  window is drawn, and no more often than the window server shows
  the window's pictures. Of a program that writes faster, it hears
  what the screen shows then, as the person who looks sees it. Only
  the nodes that are not as the reader has them are sent, and
  nothing is read off the screen or built while no reader listens.
- **A tab the reader presses, or gives the keyboard, comes to the
  front.**
- **A screen with more text than an update may hold** is told
  without its rows, so that the window and its tabs are still read.

## Alternatives

- **Send the bytes the program wrote.** It is what a console's reader
  starts from, and it needs a second interpreter of escape sequences
  beside the screen's, which the two would have to agree in for every
  sequence.
- **Mark the cells in the library's grid.** `alacritty_terminal`
  keeps no room in a cell for it, and a patched copy of the library
  is a cost for every update of it (ADR 0864).
- **Send the whole screen and let the reader find what is new.** The
  reader would compare for every terminal; the terminal knows where
  its cursor was and compares once.

## Consequences

- What is said of a shell is what a console says of it, by the same
  rules, from a different beginning: text the program overwrote
  between two pictures was never on a screen the person saw, and is
  not said.
- A change above the cursor, as a clock in a full-screen program's
  first row, is new where it is, and is said.
- The scan for `OSC 7700` is the one place the terminal reads a
  program's bytes itself. It keeps at most 4096 bytes of a name, and
  passes over everything else.
- The cursor's rectangle for the magnifier (`spot`) is sent when the
  magnifier asks for it, later in release 1.1.
