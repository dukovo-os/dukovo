<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0880. A program says what its windows hold in updates it pushes, and builds none until something listens

- Status: Accepted
- Date: 2026-11-29

## Context

A person who does not see the screen works with what a program says
its window holds: its buttons, its lists and its text, by name. The
consoles have a screen reader (ADR 0324), which reads a grid of
characters that consoled keeps itself. A window is pixels, and nothing
but its program knows what they mean. A magnifier that follows the
keyboard needs the same knowledge, if only where the focus is.

The systems before Dukovo answer this with an interface a reader
calls into a program through: AT-SPI over D-Bus, UI Automation,
NSAccessibility. The reader asks for a node, waits for the answer, and
asks for its children. A reader that walks a large window makes
thousands of calls, each of which may wait on a program that is busy,
and on Linux the bus that carries them is one any program of the
person's can reach, so any program can read any window. Chromium and
AccessKit turned the direction around: the program pushes the changes
of a tree of nodes, and the reader keeps a copy it reads without
asking anyone.

An elevated program's window is in the person's desktop (ADR 0843),
and what such a window holds is no ordinary program's to read.

## Decision

- **A Wayland protocol of Dukovo's own, `dukovo_accessibility_v1`.** A
  program binds its manager and makes one accessible object for a
  toplevel, through which it describes the window and all that shows
  in it, its popups too.
- **A window is a tree of nodes.** A node has a number its program
  knows it by, a role (`button`, `list`, `terminal` and twenty more),
  a name, and where they apply a value, a hint, states, its place in
  the window, its children, and for text its rows with the text
  cursor. A role or a state a reader does not know is one of a later
  version: the node is read by its name. `dukovo-accessibility(7)` is
  the whole format.
- **The program pushes updates, and nothing asks it questions.** An
  update is a file of UTF-8 JSON, at most 262144 bytes, with the nodes
  that are new or changed, each whole, the number of the node that
  has the keyboard, and words to say that are no node's. The first
  update holds the whole tree; a node no longer reached from the root
  is gone. The window server passes the file on and does not read it.
- **Nothing is built until something listens.** The `wanted` event
  says what is listened for: the tree, for a screen reader, and the
  spot, the rectangles of the focus and of the text cursor, for a
  magnifier. With 0 a program builds and sends nothing, so a desktop
  nobody reads to pays nothing for the interface.
- **A program that outruns its reader is told to stop.** While 64
  updates of a window wait unread, `wanted` loses the tree; once they
  are read it has it again, and the program starts over with the
  whole tree. Nothing queues without bound on either side.
- **A reader asks three things of a node:** to take the keyboard, to
  do what a click on it does, and to scroll into sight. The `act`
  event carries one, with a serial of the seat's for a program that
  opens a popup in answer. A program may ignore any of them.
- **What is secret is marked so.** A node with the state `protected`
  is named, and neither its value nor its rows are ever said, shown
  on a braille display or read back.

## Alternatives

- **AT-SPI over D-Bus.** It would read GTK and Qt programs as they
  are. It needs a bus in every desktop, it is one question and one
  wait for each node, and its bus is open to every program of the
  person's. Dukovo's desktop has no D-Bus, and the toolkits it will
  have are its own UI kit and what is ported to it; a bridge for
  ported toolkits can speak this protocol on the program's side.
- **A library that reads the pixels.** It needs no word from the
  program and knows nothing a person can use.
- **One tree for the whole desktop, kept by the window server.** The
  window server would parse what every program sends. A parser of
  what any program writes is kept out of the process that holds the
  screens and the keys.

## Consequences

- The window server's part is small: it checks an update's size,
  counts the ones that wait, and passes descriptors.
- The reader holds a copy of each window's tree and never waits on a
  program: a program that hangs is read as it last was.
- A program's cost is a tree it keeps in step with what it shows, and
  only while `wanted` asks. The terminal is the first to do it (ADR
  0885); the UI kit of release 1.4 does it for every program built
  with it.
- Whoever is passed the updates reads every window, an elevated one
  too. The protocol gives that to nobody; ADR 0881 says who has it.
- The spot is in the protocol and is used first by the magnifier,
  later in release 1.1.
