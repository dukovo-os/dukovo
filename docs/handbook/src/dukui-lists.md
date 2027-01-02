<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Lists, tables and trees

A list, a table and a tree show only the rows in view, so a very long one costs about as much
as a short one. You give them methods that answer which items there are and what one row looks
like, and DukUI calls them only for the rows that show.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/lists.rs:list}}
```

## The parts of a list

`list(items, row)` takes the keys and the row of one key. `.row_name(..)` names a row for
typing to find it and for a screen reader, which then reads that name and nothing else of the
row: a button or a link in it is for the pointer, so give the row's menu the same command.
`.letters_act()` leaves letters to the window's
shortcuts instead, such as A to archive the chosen mail. `.selection(..)` shows the selection and sends a
`SelectionChange`, which `self.selection.apply(change)` applies. `.on_activate(..)` is Enter or
a double click. `.empty(..)` shows with no rows. `.id(..)` names the list, so that its scroll
position is kept and `cx.reveal` can find it.

A key stands for an item, not for a position, so selection, focus and scroll stay with the
item when others come and go.

## Commands on rows

`.offer(command)` puts a command with arguments on an element, so that the command's key runs
it with them: Delete removes the selected foods. `.context_menu(method)` gives the menu of a
right click, the Menu key or a long press.
Build it from the selection, so that it offers what fits the rows the person picked. An entry
that is `None` is left out.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/lists.rs:menu}}
```

## Tick boxes

Where an act takes some of the rows, such as the files of a commit or the
messages to send again, give the list, the table or the tree
`.ticks(state_of, make)`. Selecting stays what it is; the boxes are a choice
of their own.

```rust,ignore
{{#include ../../../userspace/programs/dukui/dukui-gallery/src/pages/lists.rs:ticks}}
```

`state_of` says for a key whether it is `TickState::Off`, `Partly` or `On`,
and the app keeps the ticks: `make` gives the command with the keys and
whether they are to be on. One command holds every key, whether the person
pressed one box, dragged over several, used Shift for a range or Space on
the chosen rows. A section's header and a tree's folder show partly when
what is in them differs, and ticking one ticks what is in it; a folder's
command holds the keys of the items without children under it. A drag or a
range over several rows takes what stands for itself: from an open header or
folder only the rows it went over, from a folded one all that is in it.

Where `command_state` refuses the command, as for something that can only be
read, the boxes are dim and a press says the reason.

## Steps that can be undone one by one

`cx.undo` takes a window's steps back in a row, newest first. Where the app
keeps steps of its own and any of them can be taken back by itself, such as
what was done to an account or to a folder, show them in a list whose rows
are `step_row(icon, title)`. A row has a line below (`.detail`), the time as
the person writes it (`.at(at, now)`, with "Yesterday" and dates, for which
the list is shown again on `SystemEvent::DayChanged`), and one of
`.undo(command)`, `.undone(redo)` or `.kept(reason)`, which says in place of
the button why the step stays. The screen reader hears the row's words and
has its button among the row's actions.

The rest is the list's: `.empty` says what shows while there is no step, and
what stands under the list says what undoing the chosen step would do.

```rust,ignore
{{#include ../../../userspace/programs/dukui/dukui-gallery/src/pages/lists.rs:steps}}
```

## Keeping a long list in order

`Sorted` keeps keys in order. `rebuild` sorts all of them, and `update` places only the ones
you name, without sorting the rest.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/lists.rs:sorted}}
```

For a large set, `rebuild_later` sorts on a worker thread, and
`Sorted::with_sections` groups the keys. `.sections(counts, header)` shows the headings.
The old order shows until the new one lands, and an `update` meanwhile answers with the new
one's sort keys:

```rust
{{#include ../../../userspace/programs/dukui/dukui-notes/src/listing.rs:list}}
```

A model says which keys a command changed with `cx.touched(key)`, after it declares
`reports_touched`, and the window follows. `cx.removed(key)` says that an item is gone for
good.

## An order that holds still

Where the app changes the order by itself, such as programs by their load, a row can move away
as the person goes to press it. `.steady()` on a list, a table or a tree holds the rows in
their places while the person is at them: the pointer is over the rows, an arrow key moved the
selection, the menu of a row is open, or a row is dragged. What the rows show goes on changing.

The rows move to their new places when the pointer leaves, when another window has the keyboard
and the pointer lay still for five seconds, or five seconds after the key or a tap. Until then a new item waits, and the row of an item that is gone stays, dim, and takes no
press. Your `items` method gives the new order at once and does nothing for this. A press, a
key or a menu always acts on the row that is shown there.

A sort by a click on a column's title shows at once.

## A list that grows at its end

`.anchor(Edge::Bottom)` keeps a chat or a log at its last row while the person is there. Once
the person scrolls away the rows stay where they are. `.tells_new(words)` then shows a button
with your words of how many rows came, and a press on it or the End key goes to them:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/lists.rs:log}}
```

At the end, a screen reader says the same words, at most every ten seconds.

For a list with the newest row first, add `.anchor(Edge::Top)`.

## Rows that are not in memory

A log of ten million lines, or a table in a database, is too large for a list of keys.
`paged_list` and `paged_table` show the rows of a `Paged`, which knows the rows by their
positions and keeps only those near the view.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/lists/paged.rs:paged_list}}
```

Say how many rows there are with `set_positions`, or with `set_positions_so_far` while the end
is not known. The list then sends a `Need` for the rows in view, and next for a screen on each
side. Read them in a task and give them to `take`:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/lists/paged.rs:Need}}
```

- Answers may come late and in any order. An answer that never comes is asked for again after
  ten seconds.
- A row that is not here yet shows a placeholder. After `fail`, the list asks once more, and
  then shows a button to try again.
- `ask_anew` forgets the rows for another question, such as a search. Answers to the needs of
  before are then dropped.
- When old rows fall away at the front, give the positions that are left. Each row keeps its
  position, so the selection and the scroll stay with it.

The selection is a `Ranges`: all of ten million rows are one range. `.last_first()` shows the
last position on top. To go to a time, ask where the rows come from for the position of the
nearest row and call `cx.reveal(name, position)` with it, as a `u64`.

## Rows wider than the view

A long line of a log, or a table of many columns, has no room in a small window. `.wide()` on a
`list`, a `table`, a `paged_list` or a `paged_table` gives each row the width it needs, and the
rows scroll sideways as one:

```rust
{{#include ../../../userspace/programs/dukui/dukui-gallery/src/pages/lists.rs:wide}}
```

- The wheel with Shift, a touchpad, the bar below and the Left and Right keys scroll the rows
  sideways. Left and Right with Ctrl go to their start and their end.
- The first column of a table stays in view, so each row keeps its name.
- `cx.reveal(name, key)` and the focus bring a cell into view in both directions.
- Of a log, give each line as `text(line).mono().single_line()`. Only the letters in view are
  drawn, so a line may be long. `.keep_direction()` on the list has the lines start at the left
  in every language.
- The rows are as wide as the widest that was in view so far, as a list measures no row that
  nobody saw.
- In a tree Left and Right close and open an item, so there the other ways scroll.

## Rows from a thread

A folder of a hundred thousand files, or the programs that run, come from a thread that keeps
finding more. A `Feed` holds such rows by their keys and keeps the keys in order:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/lists/feed.rs:Feed}}
```

The thread puts what it finds into a `Changes` and sends it in a command. `take` costs what
changed, and not what is there:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/lists/feed.rs:Changes}}
```

- Send when you have a few hundred changes or a tenth of a second went by, and not one by one.
- More than a thousand changes are sorted on the CPU pool. Until that is done, the rows that
  were there keep their places.
- An order that gives `None` hides a row, so `sort_by` is also how a filter is set.

## Tables

`table(items, columns)` takes the items and one `table_column(title, cell)` for each column,
where `cell` describes one row's cell. With `.sort(..)` the person sorts by a column's title,
and with `.columns(..)` they resize the columns.
The order and the widths are your state, sent to you as commands. `.key_by(..)` names each row,
so that a sort keeps the selection.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/lists.rs:table}}
```

## Trees

`tree(roots, children, row)` takes the top keys, the children of a key, and the row of a key.
The tree draws the arrows and the indent. Which items are open is your state.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/lists.rs:tree}}
```

Children that are still loading are `TreeChildren::Loading`, and `.on_expand(..)` tells you
which item to load.

A table whose items have items under them is a table of a tree: give it `.children(..)`, after
its other options, then `.expanded(..)` and `.on_expand(..)` as a tree takes them. The column
declared first has the arrows, and Left and Right work as in a tree. Sort the items under each
item in `children`, in the order of the table's `.sort`.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/lists.rs:tree_table}}
```

A table holds its columns as the person left them once the app keeps a
`ColumnLayout` and gives it to `.columns(&self.columns, make)`: their
order, their widths and which show. `.column_menu()` opens the menu that
chooses them. `.leaves(turn)` lets a column leave a table that has no room
for it, the lowest turn first, and `.required()` keeps one always.

## Lines between rows

`dukui::graph` draws the lines between the rows of a list or a table: the history of anything,
what depends on what, or a process's children. Use it where a row has parents further down.

`LanesBuilder` takes the rows from the top, each with the rows that are its parents, and gives
every line a lane and a color that it keeps to its end. Rows that ask for a kept lane, as those of
a main line do for lane 0, stay in it. It can work on a pool thread: `lanes()` answers the rows
there are so far, and a row that is not known yet draws nothing. `graph_cell(&lanes, row)` is one
row's piece, in a column of its own:

```rust
{{#include ../../../userspace/programs/dukui/dukui-gallery/src/pages/lists.rs:graph}}
```

An app that works the lanes out itself, as where many rows fold into one, gives each row its piece:
`graph_cell_of(piece, widest)`.

The screen reader says of a row what its piece shows: its lane, and where lines part and join. A
row that you give a `.description(..)` says that instead; `lanes.words(row)` has the facts for it.

`.fold(open, command)` makes the point a square that opens and closes with a press. Right and Left
do the same on the keyboard's row of any list or table, and the reader hears whether the row is
open and can turn it. In a tree the branches do all this already, so give the square the command
that the tree sends.

A point can be `.pending()` or `.current()`. Lanes past `.most(..)`, 12 unless the view says so,
run together at the edge with their number; name the lanes that stay in view with `.always(..)`,
and give every row the same. The words beside a piece give way before its lanes do, so keep them
on a single line. `.lit(Some(line))` brightens one line and quiets the others.

## Views of files

`grid_list(items, cell)` shows the same items side by side, and its
options are a list's. How its columns are made says which view it is:

- `GridColumns::Spread(width)` puts as many cells of that width in a row
  as fit, with the room shared between and around them, as icons are.
- `GridColumns::Fill(width)` makes the cells wider to fill the row, as
  tiles are.
- `.flow(GridFlow::Down)` fills a column from the top before the next one
  and scrolls sideways, as small icons in a list are. In a grid with
  sections, each section's columns are as tall as its items need, and the
  grid scrolls down.
- `.section_columns(|section| ..)` gives a section columns of its own, as
  large cards for some things above icons for the others. The arrows keep
  their place across from one section to the next.

The File views page of the gallery has one of each. Its small icons in a
list, with the options all its views share:

```rust
{{#include ../../../userspace/programs/dukui/dukui-gallery/src/pages/files.rs:options}}

{{#include ../../../userspace/programs/dukui/dukui-gallery/src/pages/files.rs:list}}
```

These options, which a list, a table and a tree take too, make it a view
that a person works with files in:

- `.selecting(Selecting::new().by_frame().by_header())` selects with a
  frame drawn from where no item is, and all of a section by its header.
  `Selecting` also has check boxes, and opening with one press. With
  `.by_check_boxes()` a press anywhere on an item puts it in or takes it
  out, for things that are all taken but a few, as photos to copy are.
- `.edit_row_with(row_edit(name_of, make))` renames in place. `.selects`
  says how much of the name typing replaces, `.check` what is wrong with
  it, and `.tab_goes_on()` has Tab go on to the next name.
- `.row_state(method)` gives `RowState::faint()` for an item that is cut
  or hidden, and `RowState::busy(words).button(label, command)` for one
  that something is being done to.
- `.drag(method)` and `.drop(kinds, make)` move items. `.drag_preview`
  draws what is dragged, `.drop_words` says what a drop would do, and
  `.spring_loaded` opens a folder that a drag rests on, which
  `.spring_back` closes again. A tab of `tabs` opens by itself under a
  drag that rests on it.
- `.on_dropped_outside(make)` on the dragged data sends a command when it is let go off the
  windows of the program and nothing took it.
- `.empty_menu(menu)` is the menu of a press where no item is.
- `.on_walk(make)` of a tree hears of the item that an arrow comes to, in
  place of selecting it: Enter, Space and a press select. Use it where
  selecting an item goes somewhere.
- `.on_zoom(make)` gets the wheel's steps while Ctrl is held.
- `.inset(room)` leaves room around the items, where a frame can begin.
- `.ruled()` draws a line under each row. In `card(list).flush()` the lines
  go from edge to edge of the card.

After a paste or an undo, select what arrived and call
`cx.reveal(name, key)` with the first of it, so that the person sees it.
When another view of the same items takes the list's place, call
`cx.scroll_to_row(name, key)` with the first item that was in view, which
`.on_visible` told, and the list goes on where it was.

## Troubleshooting

- The selection jumps after a change: the keys are positions. Use the items' own IDs.
- A new row is out of view: call `cx.reveal(name, key)` with the list's `.id`.
- A row has no name for a screen reader or for typing: give the list `.row_name`.
