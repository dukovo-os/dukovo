<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Keys

A person can use a DukUI app without a pointer. Much of that needs no code: Tab moves between
controls, and every command with a shortcut answers to it. Your part is a sensible order, a
good place to start, and keys for your own widgets.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/keys.rs:order}}
```

## What works by itself

Tab and Shift+Tab move through the controls in reading order, which is the order of your view.
A list, toolbar, set of tabs or radio group is one stop, and the arrows move inside it.
Enter and Space press the focused control, Escape closes a popup or cancels a dialog, and
menus and buttons get access keys. [Keys and roles](../../developer/guides/element-keys.md)
has the keys of every element.

## Where the focus is

`cx.focus(name)` moves the focus to the element with that `.id`. Call it in `start` to put the
cursor where the person begins.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/keys.rs:first}}
```

Call it again after a command that makes a new place to work.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/keys.rs:focus}}
```

## Shortcuts and their names

A shortcut is written as modifiers and a key joined by `+`: `Ctrl+J`, `Ctrl+Shift+S`, `F5`,
`Delete`, `Ctrl+,`. `shortcut` gives a command a key, and `bind` gives keys to particular
values of one command.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/keys.rs:commands}}
```
```ftl
{{#include ../../../userspace/programs/sdk/examples/i18n/en-US/guide-keys.ftl:words}}
```

## Access keys

Holding Alt underlines a letter in each button, and Alt with that letter presses it. DukUI
picks a free letter from the label. A translator sets a better one with `.access-key` on the
command's message, as above.

## Keys in a widget of your own

A canvas with `on_key` takes the focus and sees keys before any shortcut. Answer `None` for a
key you do not use, so that it goes on to the window.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/keys.rs:widget}}
```

A custom `Widget` says `focusable`, handles `Event::Key`, and returns `Handled::No` for the
rest. Use `is_forward` and `is_backward` for its arrows, so that they mirror.

## Keys not to take

Leave Tab, Shift+Tab, Escape, the Super button and the standard commands' keys alone. A focused
text field keeps its editing keys, such as Ctrl+Right, so do not use them for a command. Do
not use a bare letter as a shortcut in a window where the person types.

Play a whole round in a test with `press` and `type_text`:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/keys.rs:test}}
```

## Troubleshooting

- A shortcut does nothing while typing: the field uses that key. Choose another.
- Tab skips your widget: a canvas needs `on_key` or `.focusable()`.
- `cx.focus` does nothing: no element has that `.id` in the rebuilt view.
