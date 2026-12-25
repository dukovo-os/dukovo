<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Lists, tables and trees

A list, a table and a tree show only the rows in view, so a million rows
cost as little as fifty. The keys and gestures the person has in them are
in dukui(7).

## Lists

`list(items, row)` takes two methods of the component: `items` gives the
keys, and `row` describes the row of one key. The notes window:

```rust
{{#include ../../../userspace/programs/dukui/dukui-notes/src/window.rs:window}}
```

The list in it has these parts:

- `.row_name(..)` gives each row's name, for typing to find a row and for
  a screen reader, without describing the row.
- `.letters_act()` leaves letters to the window's shortcuts instead, such as
  `A` to archive the chosen mail.
- `.selection(&self.selection, make)` shows the selection, and sends a
  `SelectionChange`, which `self.selection.apply(change)` applies.
- `.on_activate(..)` is Enter or a double-click.
- `.sections(counts, header)` groups rows under headings.
- `.empty(..)` is what shows with no rows.
- `.id("notes")` names the list, for `cx.reveal` and to keep its scroll.

A key stands for the item, not for its place, so selection, focus and
scroll stay with an item when others are added or removed.

## Keeping a long list in order

`Sorted` keeps keys in order with their sections, and places one changed
item without sorting the rest. `rebuild_later` sorts on a worker thread. The
old order shows until the new one lands, and an `update` meanwhile answers
with the new one's sort keys:

```rust
{{#include ../../../userspace/programs/dukui/dukui-notes/src/listing.rs:list}}
```

The model says which keys a command changed with `cx.touched(key)`, after
declaring `reports_touched`, and the window follows with `changed_keys`.
`cx.removed(key)` says that the item is gone for good: the marks that AI
clients and web pages left on it (see
[Components and commands](dukui-components.md)) end with it. An item in
the app's own trash is still there, so emptying the trash is what removes
it. One that comes back under the same key, as from an undo, is the item
it was, with its marks.

## Commands on rows, and context menus

`.offer(command)` puts a command with arguments on an element, so that its
key runs it with them: Delete in the notes list deletes the selected
notes. `.context_menu(method)` gives the menu of a right click, the Menu
key or a long press:

```rust
{{#include ../../../userspace/programs/dukui/dukui-notes/src/window.rs:menus}}
```

## Tables and trees

`table(items, columns)` takes a list's `items` and one `table_column(title,
cell)` for each column, where `cell` describes one row's cell. The person
sorts by a column's title and drags its edge to resize it.

`tree(roots, children, row)` takes three methods: the top keys, the
children of a key, and the row of a key. The tree draws the arrows and the
indent, and calls them only for the items that show.

The gallery, dukui-gallery(1), shows each of them.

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
- `.empty_menu(menu)` is the menu of a press where no item is.
- `.on_zoom(make)` gets the wheel's steps while Ctrl is held.
- `.inset(room)` leaves room around the items, where a frame can begin.

After a paste or an undo, select what arrived and call
`cx.reveal(name, key)` with the first of it, so that the person sees it.
When another view of the same items takes the list's place, call
`cx.scroll_to_row(name, key)` with the first item that was in view, which
`.on_visible` told, and the list goes on where it was.

## Troubleshooting

- The selection jumps after a change: keys must be the items' own IDs, not
  their positions.
- A new row is out of view: call `cx.reveal(name, key)` with the list's
  `.id`.
