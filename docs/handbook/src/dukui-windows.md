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

`.icon(..)` puts an icon of the system's set at the start of the dialog, and `.picture(..)` one
that you draw or read, such as that of the app the question is about. `.filled_in_strong()` has
what the content is filled in with in bold: the name that the person checks before they answer.

`code_sheet` is the dialog of a [sign-in with a code](dukui-network.md#signing-in-with-a-code).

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

## Windows as tabs

Several windows of one app can share one frame, each a tab with its own
component, title, menus and undo history. The window server draws the bar
of tabs and moves them, so the app only says how a window opens:

```rust
{{#include ../../../userspace/programs/dukui/dukui-gallery/src/window.rs:app}}
```

- `Tabbing::Preferred` opens the window as a tab of the one the person
  works in.
- `Tabbing::Automatic`, for normal and document windows that say nothing,
  leaves it to the person: the window opens in a frame of its own until
  they open a new tab or merge the windows.
- `Tabbing::Never` keeps it alone, as Preferences and other utility windows
  and games are.

Windows of one component go together. Give windows of several components
the same `.tab_group(name)` to have them share a frame. A private window
goes only with private ones, and a window that belongs to another is no
tab.

A window alone in its frame has a title and no bar of tabs. With
`.tab_bar()` it has one all the same, as the windows of an editor do: its
plus is there from the first, and the person drags its tab into another
window.

DukUI runs the commands of tabs itself. `menu::window![]` holds them: New
Tab, for a window of the kind the app opens with, Show Next Tab, Show
Previous Tab, Move Tab to New Window and Merge All Windows. Ctrl+T, Ctrl+Tab
and Ctrl+Shift+Tab reach the first three. An app with tabs of its own, such
as a browser, says `Tabbing::Never`.

In a test, `app.window(n).tabs()` gives the windows that share a frame, and
`app.run_standard` runs a command of the group:

```rust
{{#include ../../../userspace/programs/dukui/dukui-gallery/src/tests.rs:tabs}}
```

## Help

Name the page that says what a window does, and F1 and Help in the menus open
it:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/windows.rs:help}}
```

A part of a window has a page of its own with the same call, as each page
beside a navigation pane does: `printers_page().help("lp(1)")`. The part with
the keyboard's focus counts first, then the first part that shows, then the
window.

The page is one of the manual, named with its section, or a topic of Help without
one, such as `"backups"`. Help opens at it, and searches for a name that it has no
page of. A component that handles `Standard::Help` itself
keeps F1.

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
- A window that should be a tab is alone: another component opened it, so give both windows the
  same `.tab_group`, or one of the two is private.
- New Tab is not in the Window menu: the app is a `.single_window()` app, or the window is not of
  the component `App::window` opens.
- A dialog does not close: the command of its button does not clear the state that shows it.
