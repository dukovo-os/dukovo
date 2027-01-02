<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# What a message means

The errors you are likely to meet, in the words they come in. Search this page for a
part of yours. `...` stands for a name of your own.

## As it compiles

### "... is not a command group"

A component's `type Command` or a button got a type that is not one of commands. Put
`#[derive(Commands)]` on the enum. It is also the second error of two when the derive
itself failed, so mend the first one above it.

### "the views of ... cannot hold commands of ..."

A view shows a button for a command of another group, such as a model's. Name that group
in this one's, so that a reader sees what a window can do:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/data.rs:enum NotebookCommand}}
```

### "... is not a value a person, a script or a client can give a command"

A command holds a type that nobody outside the app can write down. A plain enum or
struct gets `#[derive(CommandArg)]`. A command that only your own tasks send, with what
they bring, is `#[command(internal)]`.

### "... has no form outside the app"

The same, for a type that must not have one. A `Secret` inside another type is one: give it a
field of its own in the command, and only the person can fill it. A file or an edit goes in an
`#[command(internal)]`.

### "`..` holds a `Secret` inside another type"

A password field fills a field of type `Secret`. An empty one, `Secret::default()`, says that
nothing was typed, so no `Option` is needed around it.

### "`..` carries a secret, so no undo step takes it"

The window keeps its undo steps, and a password would stay in them long after it was used.
Undo with a command that carries none, and ask the person again for what they typed.

### "... is not `Clone`, `Debug` and `PartialEq`, which a command's fields are"

Derive the three. For a type of another crate that lacks one, wrap it in `Carried`.

### "... is not a value DukUI can keep between runs"

`.stored::<..>()` or `Restore` was given a type without `#[derive(Stored)]`. It wants
`Clone` and `Default` beside it.

### "... has no name for its file"

A stored model needs `#[stored(name = "..")]`, which is the name of its file.

### "cannot find ... in this scope", for `button`, `row!` or `Cx`

`use dukui::prelude::*;` is missing at the top of the file.

### "expected `Element<...>`, found ..."

The branches of an `if` or a `match` give different widgets. End each with
`.into_element()`.

### "is the message of ..., which is internal"

A command that no person sees has a message in `i18n/`. Take the message out.

### "can't find crate for `core`"

Cargo was told `--target` by hand. Type `dukovo build`, or leave the target out.

## In a test

### "leaves ... out of its `uses`"

The command did something that its `#[command(uses(..))]` does not name. Add it. An AI
client's person reads there what the command may do, so the test holds you to it.

### "no Role::... named ... in the window; it holds:"

Nothing has that role and name. The list below shows what is there, as a screen reader
has it. Often the name is in another language's words, a task has not brought its result
yet (call `app.settle()`), or the thing is a `Label` and not a `Heading`.

### "commands/... differs from the code"

A command changed and the folder was not written again, on a build machine, where the
tests only compare. Run `dukovo test` on your computer and commit the folder.

### A golden picture differs

`target/dukovo/pictures/` has how it is now, how it was and where they differ. Take the
new one with `dukovo test --accept` if it is right. Where only a checksum is kept, there
is no picture of how it was: run the test with `DUKUI_PICTURES=all` on the commit before
your change to see it.

## As the app runs

### "shows the key ... twice"

Two rows of a list or a tree have one key, so DukUI cannot tell them apart. Take
something that is one thing's alone, such as a number that you give it, not its title.

### "asks for two subscriptions that are the same"

Give each a `.key(..)`.

### "goes to a model of type ..., but the app has none"

`Shared::of_app()` or a button's command wants a model that no one registered. Add
`.model(..)` or `.stored::<..>()` to the `App`.

### "outbound was awaited outside a task"

The call stands on a thread of your own. Make it in `cx.spawn`.

### "Permission denied", on a Dukovo alone

The sandbox refused a file or an address. `dukovo run` says which permission is missing,
and `dukovo permissions add` writes it into `bundle.toml`.

## From dukovo

### "... is not a key of bundle.toml"

A word is misspelled, and the message names the nearest that is right. `dukovo check
--fix` mends it.

### "SDK ... is not on this computer"

`dukovo sdk install` with that number fetches it. In a job of a build machine, let the
Action do it.

### "SDK ... needs dukovo ... or later"

The command itself is older than the SDK: `cargo install dukovo` again, or `dukovo sdk
update` for a file you downloaded.

### "QEMU is not installed"

`dukovo doctor` has the line to type for your computer. Until then `dukovo preview` works,
since it needs no Dukovo.

### "you may not use /dev/kvm"

The test machine runs without the processor's help, and so ten times as slowly. `dukovo
doctor` has the line. Sign out and in again after it.

### "... is out already"

That version is published, and a version never changes. Raise the number in `Cargo.toml`.

### "is not higher than ..., the last one"

As above: the number has to go up.

### "... is older than the one this computer signed last"

What is on your web server was put back to an earlier state.
[Publishing](../../handbook/src/publishing-an-app.md#troubleshooting) says how to bring
the newest back.

## It is not here

Search the [reference](page:reference/index) for a word of it, or ask with the whole
message in the [discussions](https://github.com/dukovo-os/sdk/discussions). If it did not
tell you what to do, that is a fault of ours, so say that too.
