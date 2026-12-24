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

## Troubleshooting

- The selection jumps after a change: the keys are positions. Use the items' own IDs.
- A new row is out of view: call `cx.reveal(name, key)` with the list's `.id`.
- A row has no name for a screen reader or for typing: give the list `.row_name`.
