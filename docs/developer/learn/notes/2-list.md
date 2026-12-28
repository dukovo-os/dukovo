<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 2. A list

After this step the window lists notes, and a person can select one.

## The state

```rust
{{#include step-2/src/main.rs:imports}}
```

```rust
{{#include step-2/src/main.rs:state}}
```

A note is its text, kept under a number that does not change when the list
does. The selection holds numbers, not positions.

Nothing can make a note yet, so the app starts with three:

```rust
{{#include step-2/src/main.rs:examples}}
```

## A row and its title

```rust
{{#include step-2/src/main.rs:rows}}
```

```rust
{{#include step-2/src/main.rs:title}}
```

A note's title is its first line with words on it. `Text::data` shows words
that a person wrote, which have no translation. `t!` shows the app's own.

## The list

```rust
{{#include step-2/src/main.rs:list}}
```

`list` takes how to get the keys and how to draw one row, so it builds only the
rows it shows. `.row_name` is what a screen reader says for a row, and
`.accessible_name` what it says for the list. `.empty` shows when there are no
keys. [Lists](../../../handbook/src/dukui-lists.md) says more.

## Selecting

```rust
{{#include step-2/src/main.rs:select-command}}
```

```rust
{{#include step-2/src/main.rs:run}}
```

The list does not keep the selection. It sends what the person did, and `run`
applies it. An `internal` command is one the app's own code sends.

## The app and its words

```rust
{{#include step-2/src/main.rs:app}}
```

```rust
{{#include step-2/src/main.rs:preview}}
```

```ftl
{{#include step-2/i18n/en-US/main.ftl}}
```

![The list, with one note selected](picture:docs/developer/learn/notes/step-2/src/main.rs#library)

## Try it

Run `DUKUI_BLESS=1 dukovo test`, then `dukovo preview`. Click a title, then
move with the Up and Down keys.

Next: [3. New and Delete](3-commands.md).
