<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1020. Version 2 of the accessibility protocol carries a fuller tree and more actions

- Status: Accepted
- Date: 2026-12-12

## Context

A program says what its windows hold with `dukovo_accessibility_v1`
(ADR 0880): a JSON tree with a small set of roles and three actions,
focus, click and scroll into sight, which windowd passes to the
desktop's screen reader and to no other program (ADR 0881). DukUI's
controls need more than that: sliders and spin buttons with a range,
tables with rows and cells, headings with a level, relations between a
field and its label or error, live regions, text selections, and
commands a person can run from the reader. The tree of a large window
does not fit in one update of 256 KiB either.

## Decision

- **Version 2 of the same protocol, which adds and changes nothing.**
  Version 1's requests and events keep their meaning, and a program
  that binds version 1 keeps working: windowd tells the reader which
  version each window speaks (`speaks`), and the reader reads both.
- **Updates in pieces.** The request `update_part` sends one piece of
  an update, at most 262144 bytes; the update's last piece is sent
  with `update`, as a whole update is. An update has at most 64
  pieces, 16 MiB in all. windowd passes each piece to the reader as it
  comes (`tree_part`) and counts a program's pieces with its updates:
  a program is told to stop once 64 updates, or more than 64 pieces of
  them, wait to be read. A whole tree in 64 pieces stops no program by
  itself.
- **Actions with an argument.** The event `act_on` carries the new
  actions: set value, increment, decrement, expand, collapse, set
  selection, show the context menu and run a command, each with its
  argument as text (a value, four numbers of a selection, a command's
  ID). It is sent only to a program that binds version 2.
- **The tree's format is Dukovo's own** and written in
  dukovo-accessibility(7): version 2 adds roles, states and the keys
  `description`, `level`, `range`, `set`, `count`, `actions`,
  `commands`, `relations`, `live`, `language`, `selection`,
  `first-line`, `line-count` and `reason`. A reader ignores a key, a
  role or an action of a later version.

## Alternatives

- **AccessKit's own serialized tree.** AccessKit does not promise to
  keep that form, and the protocol must outlive any one release of a
  crate. DukUI maps AccessKit's tree to Dukovo's format instead.
- **A larger limit for one update.** A file of 16 MiB sent at once
  makes the reader read it at once; pieces let it read while the
  program writes, and keep each message's file small.
- **A new protocol.** Programs written for version 1 would need two
  objects, and the rules of ADR 0881 would be written twice.

## Consequences

- DukUI's adapter writes AccessKit's tree as version 2, and the
  desktop's reader reads every control DukUI has.
- The reader keeps the pieces of an update until its last comes, and
  drops them when the window goes or the update is torn.
- What a node may hold grows in later versions by the same rule: a new
  key, role or action is additive, and a reader that does not know it
  passes over it.
