<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 7. Files

After this step each note is a text file in the app's own folder, and is there
the next time the app starts.

## Reading and writing

Put the file calls in `src/store.rs`:

```rust
{{#include step-7/src/store.rs}}
```

`save` writes beside the file and then renames, so a full disk leaves the old
note whole. `load` counts the files it cannot read and goes on.

```rust
{{#include step-7/src/main.rs:imports}}
```

The two limits move into `store.rs`, so remove them from `main.rs`.

## Beside the window's thread

A slow disk must not stop the window, so `cx.spawn_blocking` runs each call on
another thread and sends the result back as a command:

```rust
{{#include step-7/src/main.rs:commands}}
```

```rust
{{#include step-7/src/main.rs:state}}
```

```rust
{{#include step-7/src/main.rs:start}}
```

```rust
{{#include step-7/src/main.rs:save}}
```

A command that carries a value of any type, such as the notes that were read,
holds it in a `Carried`. `into_inner` takes the value out again.

`app::data_folder` needs no permission. `.latest(note)` lets a newer write of a
note replace one that waits.

`insert` and `remove` call `save`, and so does the `SetText` arm, after it
records the undo step. Give `cx` to `insert` and `remove` wherever they are
called.

```rust
{{#include step-7/src/main.rs:helpers}}
```

## When it fails

```rust
{{#include step-7/src/main.rs:loaded}}
```

```rust
{{#include step-7/src/main.rs:problems}}
```

Put `problems` above `self.editor()` in the right pane. Until the folder is
read, New waits and says so:

```rust
{{#include step-7/src/main.rs:loading}}
```

## One window

```rust
{{#include step-7/src/main.rs:app}}
```

Two windows would each hold their own notes and write over each other's files.

## The preview

```rust
{{#include step-7/src/main.rs:preview}}
```

```ftl
{{#include step-7/i18n/en-US/main.ftl}}
```

![The app with notes read from files](picture:docs/developer/learn/notes/step-7/src/main.rs#library)

## Try it

Run `DUKUI_BLESS=1 dukovo test`, then `dukovo run`. Make a note and
close the app's window, but leave the test machine's window open, since the
machine starts as new each time. Run `dukovo run` again: the note is there.

Next: [8. Tests](8-tests.md).
