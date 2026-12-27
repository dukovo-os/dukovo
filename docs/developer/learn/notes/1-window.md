<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1. A window

After this step the app opens a window that says it has no notes.

In the folder where you keep your projects, run `dukovo new notes`. It writes a
small counter app, which you now turn into Notes.

## The component

Replace all of `src/main.rs`, test included, with the code on this page,
beginning with the component:

```rust
{{#include step-1/src/main.rs:component}}
```

`Notes` holds the state of the window, and has none yet. `NotesCommand` lists
what a person can do, which is nothing, so the enum is empty and `run` has no
case to handle.

The `spacer()` at each end of the column keeps the words in the middle.

## The app

```rust
{{#include step-1/src/main.rs:app}}
```

`notes()` is a function of its own so that tests can start the same app that
`main` does. The ID matches the one in `bundle.toml`.

## The words and the manifest

Replace the messages in `i18n/en-US/main.ftl`:

```ftl
{{#include step-1/i18n/en-US/main.ftl}}
```

`bundle.toml` gets the app's name and icon:

```toml
{{#include step-1/bundle.toml}}
```

## A preview

```rust
{{#include step-1/src/main.rs:preview}}
```

A `#[dukui::preview]` function shows the app in a state worth seeing.
`dukovo preview` opens it, and `dukovo test` checks that it opens.

The commands of the counter are gone, so delete `commands/counter.toml`. Then
write the record of the app's own commands, which is empty, with
`DUKUI_BLESS=1 dukovo test`.

![A window that says No notes yet](picture:docs/developer/learn/notes/step-1/src/main.rs#library)

## Try it

Run `dukovo preview`. The window shows "No notes yet". Press Ctrl+C in the
terminal to close it.

Next: [2. A list](2-list.md).
