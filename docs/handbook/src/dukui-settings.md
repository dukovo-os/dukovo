<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Settings in DukUI apps

A model that is a set of plain settings derives its commands. Each field
gets one command, named after it, that sets it, so a toggle or a stepper in
any window shows the setting and changes it, a script or a client can set
it by name, and every window follows.

## The model

```rust
use dukui::prelude::*;

#[derive(Stored, Settings, Clone, Default)]
#[stored(name = "prefs")]
#[settings(prefix = "prefs")]
struct WritePrefs {
    /// Whether long lines wrap.
    #[setting(shortcut = "Ctrl+Shift+W")]
    wrap_lines: bool,

    /// The size of the text.
    #[setting(range = 8..=72)]
    font_size: u16,

    /// The size of a page, which is part of the work.
    #[setting(undo)]
    wide_page: bool,
}
```

The app keeps it with `.stored::<WritePrefs>()`, which also makes it the
app's one model of its type. It is saved to `prefs.toml` in the app's data
folder, with each field under its name in kebab case (`wrap-lines`).

`#[derive(Settings)]` makes the enum `WritePrefsCommand` with
`WrapLines(bool)`, `FontSize(u16)` and `WidePage(bool)`, whose IDs are
`prefs.wrap-lines` and so on, and whose labels are the Fluent messages
`prefs-wrap-lines`, `prefs-font-size` and `prefs-wide-page`:

```fluent
prefs-wrap-lines = Wrap lines
prefs-font-size = Font size
prefs-wide-page = Wide page
```

A field's doc comment is its command's description for scripts and clients.

## Showing a setting

A window whose views show the settings names their group in its `uses`:

```rust,ignore
#[derive(Commands)]
#[commands(uses(WritePrefsCommand))]
enum WriteWindowCommand {}

// In the view, with `prefs: Shared<WritePrefs>`:
let prefs = self.prefs.get();
col![
    toggle(prefs.wrap_lines, WritePrefsCommand::WrapLines),
    stepper(prefs.font_size, WritePrefsCommand::FontSize),
]
```

## What a field takes

`#[setting(..)]` takes the attributes of a command, such as `range`,
`shortcut`, `bind` and `icon`, and `undo`. A value outside a `range` is
refused from every sender. A change of a setting records no undo step, so
Ctrl+Z after a change of a view option undoes the person's last edit;
`undo` opts in a setting that is part of the work.

Each field is a command argument: a `bool`, a number, a `String`, or a type
that derives `CommandArg`. `#[stored(skip)]` leaves a field out of the file
while its command still sets it.
