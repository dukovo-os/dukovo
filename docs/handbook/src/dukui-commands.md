<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Commands and menus

Everything a person can do in your app is a command: a named, typed value that is the only
way the app's state changes. You write it once. Buttons, menus, shortcuts, undo, the screen
reader and the command palette all use that one definition.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/commands.rs:view}}
```
```ftl
{{#include ../../../userspace/programs/sdk/examples/i18n/en-US/guide-commands.ftl:words}}
```

## Writing a command

A command is a variant of an enum that derives `Commands`. Its doc comment describes it and
its fields are its arguments. Its label comes from the Fluent message named after the prefix
and the variant.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/commands.rs:commands}}
```

Attributes say what kind of command it is. `view` changes only what the window shows.
`internal` is sent by the app's own code and no person sees it. `standard = New` and its
like join a standard command, with its keys and menu place. `destructive`, `confirm` and
`long` say that a command destroys something, asks first, or takes a while. A `confirm`
message needs a `.confirm` attribute, which is the question.

The button of a `destructive` command is red, and so is the answer that sends it in a dialog.
`.warns()` gives a button the color of a warning, for the one on a page that ends at once what
others do and destroys nothing, such as "Stop all AI clients".
`.hold(..)` has the person keep a button pressed for a moment, and asks a question of who cannot
hold it, as with a screen reader. `.progress(..)` shows on the button how far its work is, and
`.on_stop(..)` lets the person stop it. `.teaching_tip(..)` points at a button that the person
has not found yet.

## Menus and the command bar

`menu_bar!` holds menus, with the File, Edit and Help menus ready made. `command_bar!` is a
row of commands and of `submenu(..)`s, with those of `.end(..)` at its other end. Those that do
not fit go into a More menu, the ones at the end first, unless they are `.keep_visible()`. The
choices of one `radio_items(..)` go together. A
press in the bar leaves the keyboard where the person works. Under the pointer an entry says its
key, its command's `.tooltip` if there is one and, while it can't run, why; the screen reader
says the same. Of the standard commands the bar takes
`item(Standard::Undo)` and `item(Standard::Redo)`, which are dim while there is no step. For
another, such as Find, give the bar a command of your own that calls `cx.focus` for the control
and then `cx.run_standard(Standard::Find)`. `.context_menu(..)` gives the menu
of a right click, the Menu key or a long press, and may begin with a row of icons for the
commands used most. An item takes its label, icon and shortcut from its command.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/commands.rs:menus}}
```

The command palette (Ctrl+Shift+P) and the shortcuts window (Ctrl+?) list your commands
without any code of yours. The palette lists a command that a choice or a stepped slider holds
once for each value, as "Text size: 125 percent", and choosing one sets it. Where a command has
more than a few values, they show once the person searches for them.

A command whose one field names a query, `#[arg(choices = recent_files)]`, is listed the same
way with no control at all: once for each value the query answers with, named through `Names`.
The palette asks when it opens. An answer that comes later adds its lines then; a query that
fails, answers with nothing, is sensitive or answers with more than 1,000 values adds none.

## When a command cannot be used

`command_state` answers whether a command can run now, so that its button, menu item and key
agree. Give a reason: the person sees it in the tooltip and a screen reader says it.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/commands.rs:state}}
```

`CommandState::available()` means that it can run. `unavailable(reason)` means not now, such
as with nothing selected. `gone(reason)` means that what the command names no longer exists,
so an undo step that needs it is dropped.

## Shortcuts

`shortcut = "Ctrl+Up"` gives a command of your own a key. A standard command's keys come from
the desktop style, and an app cannot change them. The person can change any shortcut. A key
matches the character it types on the person's layout, so `Ctrl+Z` is the key labeled Z.

A key runs a command without arguments in every window of its component. One with arguments
needs to show, in a button, in the menus given to a bar or by `.offer(command)` on an element,
since only the view says with which. A `submenu(.., method)` is not made before it opens, so
offer what it turns on and off: `.offer(View::Wrap(!self.wraps))`.

The person can give your commands other keys. These come to your app with the look, and menus,
tooltips and the palette show them at once. A key the person gave goes
before the same key on another of your commands, whose menu row shows it no more. Only what they
type into keeps the keys that edit it. You write nothing for it,
and you never hear of another app's. Name each command by its ID in a test:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/commands.rs:keys}}
```

[Keys](dukui-keys.md) covers focus and keys inside your own widgets.

A command on what is selected in the window should not run while the person types in a field:
give it `Attributes::not_while_typing()`. Its keys then do nothing there, and a screen reader
says so. A field takes Undo, Redo, Cut, Copy, Paste and Select All itself.

## Over the whole desktop

A global shortcut works while another program is in front, so it belongs to a model's
command: no window has to be open for it. Name the key with `global_shortcut` and propose it
with `cx.global_shortcut`. The person accepts it, chooses another key, or gives it none.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/commands.rs:global}}
```

For a key that is held, as for push to talk, use `cx.global_shortcut_held`: it sends your
command with `true` on the press and `false` on the release.

## Undo

`cx.undo(inverse)` records the command that takes a change back. All that one command records,
with the commands it sends, is one step, and Ctrl+Z runs it. A command that calls `cx.fail`
records none.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/commands.rs:run}}
```

`cx.offer_undo(text)` also shows a bar with an Undo button. Prefer it to asking "Are you
sure?". A run of typing in one field becomes one step when the command records its inverse.

A test uses the commands as a person does:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/commands.rs:test}}
```

## A number in a menu

`menu::slider_item(value, range, make)` is a line with a slider and the value beside it, for a
number that is set by eye, such as the size of icons. Left and Right change it while the line is
lit, Up and Down leave it, and the menu stays open.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/reference/menus/photos.rs:slider_item}}
```

## Troubleshooting

- A button stays dimmed: `command_state` answers unavailable. Read the reason in its tooltip,
  in a test with `.reason()`, or in the [inspector](dukui-inspector.md).
- A global shortcut does nothing: the person gave it no key, or another program holds that
  key. Offer the command in a menu too.
- Ctrl+Z does nothing: the command's arm records no `cx.undo`, or the command failed.
