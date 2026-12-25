<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Windows, dialogs and menus

An app is one process. A second launch hands its files and links to the
one that runs (see [Files in DukUI apps](dukui-files.md)), and all the
windows share the app's models.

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

## Windows

`App::window` names the kind of window the app opens, `.preferences` the
Preferences window, and `.single_window()` allows one. A component opens
another with `cx.open_window`, and closes its own with `cx.close_window()`.
[Your first DukUI app](first-dukui-app.md) lists the window options and
the standard window commands.

## Dialogs

A dialog is part of the view: `.dialog(Option<Dialog>)` on an element
shows one over it while the value is `Some`. The state says whether it is
open, and its buttons are commands:

```rust
use dukui::prelude::*;

#[derive(Commands)]
enum NoteCommand {
    /// Throws the draft away.
    #[command(destructive)]
    Discard,
    #[command(internal)]
    Keep,
}

fn editor(asking: bool) -> Element<NoteCommand> {
    text(t!("draft"))
        .into_element()
        .dialog(asking.then(|| {
            task_dialog(t!("discard-ask"))
                .content(t!("discard-ask-detail"))
                .button(NoteCommand::Discard)
                .on_cancel(NoteCommand::Keep)
        }))
}
```

`task_dialog` asks a question, and `dialog(content)` holds any content.
DukUI orders the buttons by the desktop style and adds Cancel. A
`destructive` command is never the default button. A command marked
`confirm` asks before it runs, with no dialog of the app's.

## Menus and the command bar

`menu_bar!` holds `menu!`s of commands, with the standard File, Edit and
Help menus ready made:

```rust
{{#include ../../../userspace/programs/dukui/dukui-notes/src/window.rs:menus}}
```

`command_bar![..]` is a row of commands and of `submenu(..)`s, with those
of `.end(..)` at its other end. Those that do not fit go in a More menu,
the ones at the end first, unless they are `.keep_visible()`. A press in it
leaves the keyboard where the person works, so that the next arrow key goes
on in the list the command changed. A context menu may begin with a row of
icons for the commands used most; opened by key, it is on its first line
with words, and the arrow up leads to the icons. The command palette and
the shortcuts window list an app's commands with no work of the app's; see
dukui(7).

## What is stored and comes back

DukUI keeps each window's place, the scroll of its named lists, the cursor
in its named text fields, the sizes of its splits and the columns of its
named tables. Naming them with `.id(..)` is all it takes.

To have a window open again after a sign out or a crash, its component
implements `Restore`: `name()` is the window's lasting name, `save()`
gives what to keep, and `restore(saved)` builds the component from it. The
app lists it with `.restores::<Editor>()`. `save` keeps only what the
component holds, and work such as reading a file starts in
`Component::start`. Settings and other stored models are in
[Settings in DukUI apps](dukui-settings.md).

## Troubleshooting

- A window does not come back: the app must call `.restores`, and two open
  windows must have different names.
- A second window opens for the same thing: give it `.unique(key)`.
