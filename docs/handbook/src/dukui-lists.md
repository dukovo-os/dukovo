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
item without sorting the rest. `rebuild_later` sorts on a worker thread:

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

## Troubleshooting

- The selection jumps after a change: keys must be the items' own IDs, not
  their positions.
- A new row is out of view: call `cx.reveal(name, key)` with the list's
  `.id`.
