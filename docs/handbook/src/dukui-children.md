<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# A program with less than your app

A program that your app starts with `std::process::Command` has all that your
app has: its files, its secrets, its network. That is too much for a program
that somebody else wrote, such as a script in a folder that the person opened.
`dukui::child::Less` starts a program that has the system's commands, what you
name, and nothing else. Nobody is asked, because it never has more than your
app.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/children.rs:check}}
```

The child finds a folder at the path that it has in your app. It starts in
`/tmp/home`, an empty home in its own memory, unless you say otherwise. None of
your environment goes along: it has a `PATH` and a `HOME` of its own, and the
person's name, language and time zone.

Its input, output and error output are pipes. `read_to_end` reads both outputs,
up to 64 MiB of each, and `wait` says how it ended. A program that failed has
said something too, so ask `wait` before you use what you read.

Whatever the program started ends when the program does. When you drop the
`Child`, all of it ends. All children end with your app's own program, also when
another one that it started with `Command` runs on.

`start`, `read_to_end` and `wait` are for a [task](dukui-subscriptions.md). Each
has a form that ends in `_blocking`, for a thread that may wait. A button that
stops a child while a task waits for it uses what `child.signals()` gave.

## Limits

| | If you say nothing | At most |
| --- | --- | --- |
| `.memory(bytes)`, with its `/tmp` | 1 GiB | 4 GiB, for all children together |
| `.threads(most)` | 256 | 1,024, for all children together |
| `.within(time)` | No end | |
| Folders | None | 16 |
| Small files | None | 8, with 64 KiB of text together |
| Arguments | None | 1,024, and 128 KiB with all else that you say |

Work that nobody waits for, such as an index that makes the next search
quicker, gets `.gives_way()`. Your app's other children then go before it where
a processor or a disk has too much to do.

An app has 16 children at once. The next one waits up to five seconds for a
place, and is then refused with `NotStarted::Busy`.

A folder cannot be at one of the system's own places, such as `/system` and
`/tmp`, or in another folder of the same child. A folder that holds places which
your app does not see, such as the person's whole home, is refused: give the
folder in it that the program needs.

A folder that a link leads to is refused too. A child that changed a folder
before may have put the link there, and it would give the next child another of
your app's folders.

## A child with a secret

A secret goes into a small file with `.file`. It is in the child's memory alone.
Never put one into an argument or a variable, which other programs of the
person's can read.

Two rules keep it where it belongs:

- A child that has a secret runs one of the system's own programs, and reads no
  settings from a folder that others write to. Settings can send a secret to
  another server.
- A child that runs somebody else's program has no secret.

This fetch is made so. The child gets the folder of the project's objects and
none of its settings. Git works in a folder that your app makes in the child's
memory.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/children.rs:secret}}
```

What came is then in the objects. A second child, without the secret and without
the network, tells the project about it.

## What stays open

A child with less cannot read what you did not give it and cannot outlive your
app. It reaches nobody who listens at a socket in a folder that it has, your app
included. Know what stays:

- In a folder you let it change, it can change everything, also files that run
  later. Give a folder to read where reading is enough.
- With the network it has your app's network: the internet and services on this
  computer. There is no choice between the two yet.
- It can use the computer's time up to its limits, and it can fill the disk
  through a folder it may change.
- It knows the person's name, language and time zone, and the computer's own
  settings and commands.
- Everything that runs in one child can read what that child has. Never give a
  secret to a child that runs a program you do not know.

Commands of other bundles, such as another language's, are not in a child yet.

## In a test

`TestChildren` plays the children and records what your app asked for. No
program runs. Ask it whether a secret shows:

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/children.rs:test}}
```

Where the app is in no sandbox of Dukovo's, as on the computer you develop on, a
start is answered with `NotStarted::NotHere`.
