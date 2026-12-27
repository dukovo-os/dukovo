<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Settings

A model that is a set of plain settings derives its commands. Each field gets
one command, named after it, that sets it, so a toggle in any window shows
the setting and changes it, a script or a client sets it by name, and every
window follows.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/settings.rs:model}}
```

```ftl
{{#include ../../../userspace/programs/sdk/examples/i18n/en-US/guide-settings.ftl:prefs}}
```

## The commands it makes

`#[derive(Settings)]` makes the enum `WritePrefsCommand` with
`WrapLines(bool)`, `FontSize(u16)` and `WidePage(bool)`. Their IDs are
`prefs.wrap-lines` and so on, their labels are the Fluent messages above,
and a field's doc comment is its command's description for scripts and
clients. `#[settings(prefix = ..)]` sets the first part of both.

## Keeping them

The app keeps the model with `.stored::<WritePrefs>()`, which also makes it
the app's one model of its type. It is saved to `prefs.toml` in the app's
data folder, with each field under its name in kebab case. `Default` is what
a person sees before changing anything.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/settings.rs:app}}
```

`#[stored(skip)]` leaves a field out of the file while its command still
sets it.

## Showing a setting

A window whose views show the settings names their group in its `uses`, and
reads the model with `Shared`. A control takes the variant, so no code of
yours runs when the person changes one.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/settings.rs:window}}
```

`.preferences(..)` on the `App` opens such a window from the Edit menu, with
Ctrl+Comma.

## What a field takes

`#[setting(..)]` takes the attributes of a command, such as `range`,
`shortcut`, `bind` and `icon`, and also `undo`. A value outside a `range` is
refused from every sender. A change of a setting records no undo step, so
Ctrl+Z after a change of a view option undoes the person's last edit; `undo`
opts in a setting that is part of the work. Each field is a `bool`, a number,
a `String` or a type that derives `CommandArg`.

## A command beside the app

A program of the app with no window, such as its command in a terminal, reaches the same file:
`app::data_folder_of(id)` gives the folder, and `stored::read` and `stored::write` take it. The app
may run meanwhile: before it writes the file, and when the person comes back to it, it takes what the
command changed. [What a DukUI app keeps](dukui-stored.md) has such a program.

## Troubleshooting

- A control cannot be used from a window: the window does not list the group
  in `#[commands(uses(..))]`.
- A number starts outside its range: `Default` gives a value the range
  refuses. Implement `Default` yourself, as above.
- A setting is lost between runs: the app lacks `.stored::<..>()`.
