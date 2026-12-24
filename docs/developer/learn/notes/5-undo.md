<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 5. Undo

After this step Ctrl+Z takes back typing, a new note and a deleted note.

## Recording the way back

A command that changes something calls `cx.undo` with the command that takes
the change back. DukUI keeps those, and the Undo and Redo items in the Edit
menu send them. The app keeps no history of its own.

Taking back New and Delete needs two commands that only the app sends:

```rust
{{#include step-5/src/main.rs:inverses}}
```

`Remove` names its note, so it does not depend on what is selected when Undo
runs.

## Two helpers

```rust
{{#include step-5/src/main.rs:helpers}}
```

Four commands now add or take away a note, so each change is written once.

## New and Delete

```rust
{{#include step-5/src/main.rs:undo-new-delete}}
```

Each arm records its opposite. When Undo sends `Restore`, that arm records
`Remove`, which is what Redo then sends. `Delete` records the text it took
away, since nothing else holds it.

## Typing

```rust
{{#include step-5/src/main.rs:undo-typing}}
```

`std::mem::replace` stores the new text and returns the old one, which is what
the way back needs. The `.undo` attribute in the messages names this kind of
step:

```ftl
{{#include step-5/i18n/en-US/main.ftl}}
```

![The app with a note open, ready to undo](picture:docs/developer/learn/notes/step-5/src/main.rs#library)

## Try it

Run `DUKUI_BLESS=1 dukovo test`, then `dukovo run`. Make a note and type a few
words. Press Ctrl+Z until the words and then the note are gone. Press
Ctrl+Shift+Z to bring them back. Select a note, delete it and undo that too.

[Effects and undo](../../../handbook/src/dukui-components.md) says what counts
as one step.

Next: [6. Reasons](6-reasons.md).
