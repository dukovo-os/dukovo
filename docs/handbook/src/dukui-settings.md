<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Settings pages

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

## Is it a setting?

A setting is a choice that the person makes once and that holds in every window: whether long
lines wrap, the size of the text. What they do again and again is a command in a menu or on the
window's bar. What belongs to one document is kept with the document. Offer no setting for what
the system already asks, such as the scheme or the size of the system's text.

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

## A page in Settings

People look for a choice in Settings. A few lines in `bundle.toml` put a page of the app there,
under Apps > Installed apps, and in what its search finds:

```toml
[[settings]]
id = "general"
title = "General"
keys = ["# Reading", "wrap-lines", "font-size"]
search = ["line length"]
```

`keys` are the fields in kebab case, and text after `#` is a heading. Ranges, choices, labels and
defaults come from the code and the Fluent files, in every language the app has, and `dukovo` puts
them into the signed manifest. The app draws nothing there and need not run. A `.detail` of a
field's message is the line below its row.

What fits no row, such as an account to sign in to, is a button: name a command without arguments
by its ID, such as `account.sign-in`. As the person presses it, the app starts if it does not run,
its window comes in front, and the command runs with `cx.origin()` as the person, in the part of the
app that would take it from the palette. It may be one that is `not_scriptable`, and not one that is
`internal`. Only a press in Settings brings it, so no other program can have your app run anything
this way. A test presses it with `app.press_in_settings("account.sign-in")`.

A row is a `bool`, an integer of up to 32 bits, a number with a `range`, a `String` or an enum of
plain variants. A model with `#[stored(check = ..)]` has no page, as Settings cannot know what the
check refuses: give the fields ranges and types that say it. `bundle.toml`(5) has every key.

What a person changes there is in the app's file at once, and a running app hears it as any change
of the model: views show it, and `changes(&prefs, ..)` runs with `cx.origin()` as the person. An app
that does not run finds it as it starts. A value in the file that its setting does not take, as
after an update with a smaller `range` or one choice fewer, is the default again, with a line in the
app's log. The other settings stay as they are.

## A page that has grown

| Settings | Lay them out as |
| --- | --- |
| Up to a dozen | one `form!` |
| A few kinds of them | `section!` headings over the rows of one `form!` |
| More than a window holds | `tabs(..)`, or a `nav_pane(..)` with a page each |

A change holds at once: a settings window has no OK and no Apply.

## What the kit does by itself

- The Preferences window is one: asked for again, it comes forward.
- Each control takes its label from its field's message, which is also what the screen reader
  reads. Every control works from the keyboard, and a shortcut of the field works in any window
  whose component lists the group.
- `form!` puts the labels above the controls when the window is narrow, and mirrors right to left.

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
may run meanwhile: it takes what the command changed as soon as the file is written.
[What a DukUI app keeps](dukui-stored.md) has such a program.

## Three faults people make

- **A control is dim in its window.** The window does not list the group in
  `#[commands(uses(..))]`.
- **A number starts outside its range.** `Default` gives a value that the range refuses.
  Implement `Default` yourself, as above.
- **A setting is lost between runs.** The app lacks `.stored::<..>()`.
