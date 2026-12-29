<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Windows and dialogs

An app is one process, and all its windows share its models. A second launch hands its files
and links to the running app (see [Files in DukUI apps](dukui-files.md)). A dialog is part of
a window's view, so your state says whether it is open.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/windows.rs:dialog}}
```

The app may run with no window. The system starts it so for an AI client
whose command needs none, and it opens its first window when the person
opens the app, or behind the one in front when a client calls a command or
a query of the window's component. So set up in a model, not in a window,
what a model's commands need.

An app ends when its last window closes, after its last writes. One that
has to see something through that the person asked for, such as a
transfer, stays with `.stays_while(|transfers: &Transfers| transfers.run())`
until its model says it need not, and tells how it ended with a
notification.

## Dialogs

`.dialog(Option<Dialog>)` on an element shows a dialog over it while the value is `Some`. Its
buttons are commands. `task_dialog` asks a question, and `dialog(content)` holds any content.
DukUI orders the buttons by the desktop style. `.on_cancel(..)` names what Cancel and Escape
send. A `destructive` command is never the default button.

For a plain "are you sure", mark the command `confirm`: DukUI asks before it runs, and you
write no dialog. Where the change can be undone, offer
[undo](dukui-commands.md#undo) in place of a question.

## Opening windows

`App::window` says which window the app opens, `.preferences` adds a Preferences window, and
`.single_window()` allows only one. A component opens another with `cx.open_window` and closes
its own with `cx.close_window()`.
`cx.open_window` takes a component or a `Window`, and answers with the window's ID, which
`cx.close_window_id` takes.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/windows.rs:open}}
```

## Size and one window for each thing

A `Window` takes its first size, its least size and a key. With `.unique(key)`, opening the
same key again brings the open window forward.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/windows.rs:window}}
```

`.kind(WindowKind::Utility)` and `.owned()` make a tool window that belongs to the one that
opened it.

## What is kept and comes back

DukUI keeps each window's place, and, with it, the scroll of named lists, the cursor
in named text fields, the sizes of splits and the columns of named tables. Name them with
`.id(..)`.

To have a window open again after a sign out, an update or a crash, implement `Restore` and
list the component with `.restores`. `name` is the window's lasting name, `save` gives what to keep, and
`restore` builds the component from it. Start work such as reading a file in
`Component::start`. A window for which `comes_back` answers `false` is not saved.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/windows.rs:restore}}
```

A test can sign the person out and start the app again:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/windows.rs:test}}
```

## Troubleshooting

- A window does not come back: the person closed it or quit the app, the app does not call
  `.restores`, or two open windows have the same name.
- A second window opens for the same thing: give it `.unique(key)`.
- A dialog does not close: the command of its button does not clear the state that shows it.
