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
typing to find it and for a screen reader. `.letters_act()` leaves letters to the window's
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

A table holds its columns as the person left them once the app keeps a
`ColumnLayout` and gives it to `.columns(&self.columns, make)`: their
order, their widths and which show. `.column_menu()` opens the menu that
chooses them. `.leaves(turn)` lets a column leave a table that has no room
for it, the lowest turn first, and `.required()` keeps one always.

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

After a paste or an undo, select what arrived and call
`cx.reveal(name, key)` with the first of it, so that the person sees it.
When another view of the same items takes the list's place, call
`cx.scroll_to_row(name, key)` with the first item that was in view, which
`.on_visible` told, and the list goes on where it was.

## Troubleshooting

- The selection jumps after a change: the keys are positions. Use the items' own IDs.
- A new row is out of view: call `cx.reveal(name, key)` with the list's `.id`.
- A row has no name for a screen reader or for typing: give the list `.row_name`.
