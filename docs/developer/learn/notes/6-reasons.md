<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 6. Reasons

After this step a command that cannot run says why, and the empty editor says
what to do.

## Why not

With nothing selected, Delete does nothing when pressed, and the person cannot
tell why. `command_state` answers that for every button, menu item and key at
once:

```rust
{{#include step-6/src/main.rs:state}}
```

```rust
{{#include step-6/src/main.rs:limit}}
```

An unavailable command is dimmed, and its reason is shown to the person and
read by a screen reader. Write the reason as a sentence about what is so: "No
note is selected." Keeping the notes under `MOST_NOTES` bounds what the app
holds in memory.

`command_state` only reads. It runs whenever DukUI needs to know, so it changes
nothing.

## An empty place

An area with nothing in it says why, or what to do next. The list has said "No
notes yet" since step 2. The editor gets words of its own in place of
`Element::empty()`:

```rust
{{#include step-6/src/main.rs:nothing-open}}
```

`.caption()` draws the words quietly, and `.center()` puts them in the middle of
the column's width.

## The messages

```ftl
{{#include step-6/i18n/en-US/main.ftl}}
```

The name of each message starts with `notes-`, the app's own prefix, which keeps
it apart from other messages.

![The app with one note selected and Delete available](picture:docs/developer/learn/notes/step-6/src/main.rs#library)

## Try it

Run `DUKUI_BLESS=1 dukovo test`, then `dukovo run`. The editor's place says
"Pick a note, or make a new one". Delete is dimmed: rest the pointer on it to
read why. Make a note and Delete becomes available.

[When a command cannot be used](../../../handbook/src/dukui-commands.md#when-a-command-cannot-be-used)
also covers `CommandState::gone`, for a command whose subject does not exist.

Next: [7. Files](7-disk.md).
