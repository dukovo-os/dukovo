<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 3. New and Delete

After this step a person can make a note and delete it, with buttons, keys or
menus.

## The commands

```rust
{{#include step-3/src/main.rs:commands}}
```

`standard = New` and `standard = Delete` make these DukUI's own New and Delete.
They get the keys people already know, Ctrl+N and Delete, and their places in
the File and Edit menus.

## The state

```rust
{{#include step-3/src/main.rs:imports}}
```

```rust
{{#include step-3/src/main.rs:state}}
```

`last` makes sure that a new note never takes the number of an earlier one.

## Buttons and menus

```rust
{{#include step-3/src/main.rs:menus}}
```

```rust
{{#include step-3/src/main.rs:buttons}}
```

`button` takes its label, shortcut and accessible name from the command. The
standard menus fill themselves with the standard commands, so the menu bar
names no item.

## What they do

```rust
{{#include step-3/src/main.rs:run}}
```

`run` is the only place where the notes change, whether the command came from
a button, a key or a menu.

## The start and the preview

The app now starts with no notes, and the three examples move into the preview.
Remove `examples`.

```rust
{{#include step-3/src/main.rs:app}}
```

```rust
{{#include step-3/src/main.rs:preview}}
```

Add the two labels to the messages:

```ftl
{{#include step-3/i18n/en-US/main.ftl}}
```

![The list under a menu bar and the New note and Delete buttons](picture:docs/developer/learn/notes/step-3/src/main.rs#library)

## Try it

Run `DUKUI_BLESS=1 dukovo test`, then `dukovo run`. Press Ctrl+N: a note called
"Untitled" appears. Press Delete and it is gone. Open the File and Edit menus to
find both commands with their keys.

[Components and commands](../../../handbook/src/dukui-components.md) covers
commands in full.

Next: [4. An editor](4-editor.md).
