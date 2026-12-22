<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1036. Lists, tables and trees ask their component for the rows in view; a list's sections fold, and its rows move within a section or, when the app allows, across sections

- Status: Accepted; built in part: lists, tables, grid lists and trees, their sections, folding, section index and scroll marks, and moving rows with Alt+Up and Alt+Down (Phase 23a, 4a); dragging rows and drops wait for 4b, swipe actions, pull to refresh and pinching out to the sections for Phase 26, and the Columns menu and context menus for 4b
- Date: 2026-12-19

## Context

Mail, Files and Notes show a few hundred to a million items, in rows
that differ in height, grouped by day or kind, sorted by a column, and
nested in folders. A window that built an element for every item on each
change would spend its frame on rows nobody sees, and one that kept
every row's state would hold a million widgets. The app also needs to
act on the items by identity, not by position: a selection must follow
its items when the list is sorted or filtered, and a command that moves
rows must mean the same to a script or a client as it does to a person's
keys.

## Decision

- **A collection asks its component for the rows in view.**
  `list(items, row)`, `grid_list(items, cell)`, `table(items, columns)`
  and `tree(roots, children, row)` take methods of the component whose
  view shows them: one gives the items' keys, another describes one row.
  DukUI calls the second for the rows in view and a screen above and
  below, with no call of `view`, so a million rows cost what a screen of
  them costs. The list's widget keeps where it is scrolled to, the
  heights it has measured, the row the keyboard is on and the folds; the
  app keeps the selection.
- **Items are keys.** `items` returns a slice or a `Keys<K>`, a shared
  persistent sequence whose clone costs nothing and whose changes since
  an earlier version are found in proportion to the change.
  `Sorted<K, S, X>` keeps the keys of a window's items in the order of a
  sort key, updated a change at a time, with its sections' counts, and
  `rebuild_later` makes a whole new order on the CPU pool.
  A selection is a `Selection<K>` that the list changes by small
  `SelectionChange` commands, and a key that leaves the items leaves the
  selection in the same frame.
- **Rows are placed without being all measured.** Rows of one height
  are placed by arithmetic. Rows of other heights are estimated and
  measured as they come into view, and the row at the top keeps its place
  as the heights above it come to light. Sections cost one entry each:
  their counts are summed once and a section is found by binary search.
- **A list's sections fold.** A header is not an item: it cannot be
  selected or moved, and typing to find skips it. `.collapsible()` folds
  a section by its header, the widget keeping which are folded or the app
  keeping them (`.collapsed`). A folded section's rows are not described,
  and revealing one of them unfolds its section first. The reader hears a
  header as a heading with its count, and each section as a group named
  by the header. A section index and zooming out to the headers
  (Ctrl+Minus) help in long grouped lists.
- **Rows move by one command.** `.reorder` moves rows within their
  section with Alt+Up and Alt+Down, and `.reorder_across_sections()`
  lets them cross sections. The command carries a
  `Move<K, S> { keys, to }`, where `to` is a `Place`: before a key, on a
  key (onto a folder), at the end of a section or at the end. It names
  rows by key and the place by key or section, never by index, so the
  command means the same whatever the list showed when it was sent, and
  a drag, a script and a client send the same one.
- **The app learns what is in view.** `.on_visible` sends the keys in
  view when the list comes to rest and at most four times a second while
  it scrolls; `.on_near_end` sends its command when the view comes within
  two screens of the end. `row` loads nothing, so these are how a list
  asks for data.
- **A tree walks its expanded items after every view,** since nothing
  else tells it whether `children` answers as before. A tree's
  `.version(n)`, which the app bumps whenever its roots or an answer of
  `children` changes, lets it keep the walk while neither the version nor
  the expansion moves.
- **Scrolling is the render thread's.** A list draws its rows into a
  scroll layer (ADR 1077). The pinned header, the scroll bar's thumb and
  marks and the section index's highlight follow its offset by
  scroll-linked constraints, so a coast goes on while the UI thread is
  busy.

## Alternatives

- **An element for every item**, as most toolkits do for short lists.
  Simple, and a million rows cost a million elements on every view.
- **Items by index.** Cheaper to hold and wrong as soon as the list is
  sorted or filtered: selection, focus and a pending move would name
  other rows.
- **Rows described by the app as the person scrolls, through a callback
  that may load.** Lets a row's description do work, which makes a
  frame's cost the app's; `.on_visible` and `.on_near_end` keep loading
  in commands.
- **Folding and moving in the app alone.** Every list with sections would
  write the same header, state and keys, and the reader would not know
  which rows a section holds.

## Consequences

- A list of a million rows shows, scrolls and finds by typing within a
  frame's budget, which a test of the speed gate holds to.
- The methods are the component's, so a list's functions that DukUI keeps
  after the view ran are variant names, closures that own what they use or
  methods of the component.
- Selection, focus and moves follow their items through any sort or
  filter, and a move is one command with one undo step.
- A row's reader name is its first text, or `.row_name`'s; a count
  from `.badge` ends its description.
- A list scrolls down and up only. Scrolling across, a two-axis layer and
  the rest of what the design leaves to later phases are in
  docs/deferred.md.
