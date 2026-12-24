<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 4. An editor

After this step the selected note opens beside the list, and a person types in
it.

## A command that carries text

```rust
{{#include step-4/src/main.rs:set-text}}
```

`#[value]` marks the field that a widget fills in. The text area sends
`SetText` with the whole new text each time the person types. The command also
says which note, so it cannot land on another one.

## The editor

```rust
{{#include step-4/src/main.rs:limit}}
```

```rust
{{#include step-4/src/main.rs:editor}}
```

`open` gives the note only when exactly one is selected. `.max_length` bounds
what a note can hold, and `.id` gives the field a name that the code can refer
to. With no note open the place stays empty.

## Two panes

```rust
{{#include step-4/src/main.rs:split}}
```

`split!` puts its children side by side with a divider that the person can
drag. `.min_width` keeps the list wide enough to read.
[Layout and text](../../../handbook/src/dukui-layout.md) explains sizes.

## Changing the note

```rust
{{#include step-4/src/main.rs:set-text-run}}
```

A new note also takes the focus to the editor, so the person can type at once.
`run` takes `cx` for that, so name the parameter `cx` in place of `_cx`, and add
this line at the end of the `New` arm:

```rust
{{#include step-4/src/main.rs:focus}}
```

The messages get a label for the field's command:

```ftl
{{#include step-4/i18n/en-US/main.ftl}}
```

![The list beside an editor that holds the selected note](picture:docs/developer/learn/notes/step-4/src/main.rs#library)

## Try it

Run `DUKUI_BLESS=1 dukovo test`, then `dukovo run`. Press Ctrl+N and type
"Shopping", Enter, "milk". The row in the list takes the first line as you type.

Next: [5. Undo](5-undo.md).
