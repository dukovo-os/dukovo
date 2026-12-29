<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Copying and dragging

Both hand over the same thing in several forms at once, and the one who takes it
picks the best that it knows. Offer text beside your own form, and every app can
take something.

## Copy and paste

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/clipboard/links.rs:ClipboardData}}
```

A paste may wait for the other app, so its result comes back as a command.
`DataKind` says what you take: `Text`, `Rich` for HTML, `Image` for a PNG, or
`Files`. Text fields and lists copy and paste by themselves.

Make Copy and Paste the standard commands, with their labels, icons and keys
(`#[command(standard = Copy)]`), and say when there is nothing to paste:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/clipboard/links.rs:clipboard}}
```

When a paste does not work, `PasteError` says why:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/clipboard/links.rs:PasteError}}
```

## Secrets

`ClipboardData::secret(..)` is for a password. It is left out of the clipboard's
history and of remote sessions, and is gone after a while. Tell the person:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/clipboard/links.rs:SECRET_EXPIRY}}
```

## Drag out

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/clipboard/drag.rs:DragData}}
```

![A task that can be dragged to a list of finished ones](picture:userspace/programs/sdk/examples/src/reference/clipboard/drag.rs#drag_picture)

`.drag(Self::carry)` on an element asks this method when a drag begins.
`DragData::own` carries a value of your own type and never leaves your app, and
`.and(..)` adds what others can read. `DragData::later` makes the data only once
somebody takes it, as for a file that has to be exported first.

`.operations` says what may happen: a copy, a move or a link. After a move, take
the original away in `.on_done`, which comes once the other side has it.

## Drop in

`.drop(&[DataKind::own::<Task>()], BoardCommand::Finish)` on the element that takes
it sends a command with the data:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/clipboard/drag.rs:DropData}}
```

The element is outlined while something it takes is over it. Refuse by more than
the kind with `.accepts`:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/clipboard/drag.rs:DropOffer}}
```

[Lists, tables and trees](../../handbook/src/dukui-lists.md) have drags of their
own: rows that change places, and drops between two rows or onto one.

## Files

Files come as `FileRef`s, for both a paste and a drop. Your app may read the files
that a person drops on it, with no permission more. Reading is a
[call that waits](../../handbook/src/dukui-files.md), so do it in a task.

To let people drag a file out of your app, offer `DragData::files([file])`.

## Without a mouse

A drag needs a steady hand. Everything that can be dragged needs another way too:
a command such as Move to..., or Cut and Paste. In a list that people may reorder,
Alt+Up and Alt+Down move the rows already.

## Test it

`app.drag(from, to)` drags as a person does. `app.set_clipboard(..)` puts something
on the clipboard and `app.clipboard()` gives what was copied. It is the test's own,
not yours.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/clipboard/drag.rs:fn a_task_dragged_to_done_is_finished}}
```

## Troubleshooting

- **Paste is always gray**: `command_state` asks for a kind that the clipboard
  does not hold. A picture copied in a browser is `DataKind::Image`, not `Files`.
- **A dragged thing is in both places**: the source removes nothing. Do it in
  `.on_done` when the operation is a move.
- **A press on a row drags it when it should select**: a drag begins after four
  pixels. For a slider in the row, `.drag_sideways` leaves the other direction to
  the list.
