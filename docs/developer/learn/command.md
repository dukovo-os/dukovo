<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# A command for the terminal

You write `wordcount`, which counts the lines, words and characters of files or
of what is piped to it. On the way you see what a good command does with its
words, its output, its errors and its exit status, and how it gets at files.

It takes about 15 minutes. You need `dukovo`, which
[Your first app](../../handbook/src/first-dukui-app.md) sets up, and some Rust.

## 1. Make the project

```sh
dukovo new wordcount --kind command
cd wordcount
dukovo run -- Ada
```

`run` starts a test machine, builds the program for Dukovo and runs it there in
your terminal. The words after `--` are the program's own. It greets Ada, and
`dukovo run` ends with the program's exit status.

The project has two files that matter: `src/main.rs`, and `bundle.toml`, which
says what people see of the command and how it runs:

```toml
{{#include ../../../userspace/programs/sdk/samples/wordcount/bundle.toml}}
```

A command needs nothing of DukUI, so `Cargo.toml` has no dependency at all. Add
the crates that you like, such as `clap` for a command with many options:
[Crates and C code](../guides/crates.md) says what works.

## 2. Count

Replace `src/main.rs` step by step with the code below, or read it whole in the
sample: `dukovo new wordcount-finished --from wordcount`.

The counting takes anything that can be read, so a test can hand it text and
the program a file:

```rust
{{#include ../../../userspace/programs/sdk/samples/wordcount/src/main.rs:struct Counts}}

{{#include ../../../userspace/programs/sdk/samples/wordcount/src/main.rs:fn count}}
```

It reads a buffer at a time. A file of any size takes the same memory, and what
comes through a pipe is counted while it arrives.

## 3. Read the words after the name

```rust
{{#include ../../../userspace/programs/sdk/samples/wordcount/src/main.rs:struct Options}}

{{#include ../../../userspace/programs/sdk/samples/wordcount/src/main.rs:fn options}}
```

People know these rules from other commands, so keep them:

- `-lw` is `-l -w`, and `--help` prints the usage.
- `--` ends the options. A file called `-l` is still reachable.
- `-` as a file name is standard input.
- The words are `OsString`, since a file's name need not be valid text.

## 4. Say it, or say why not

`run` does the work. It writes to what it is given, so a test can read what the
command would print:

```rust
{{#include ../../../userspace/programs/sdk/samples/wordcount/src/main.rs:fn run}}

{{#include ../../../userspace/programs/sdk/samples/wordcount/src/main.rs:fn main}}
```

| What | Goes to | Why |
| --- | --- | --- |
| The result | Standard output | It can be piped on |
| What went wrong, with the command's name first | Standard error | It is seen even in a pipe, and says who speaks |
| 0, 1 or 2 | The exit status | A script goes on after 0, 1 is work that failed, and 2 a wrong word |

A missing file does not stop the others: it is said, the rest is counted, and
the status is 1 at the end.

## 5. Test it

```rust
{{#include ../../../userspace/programs/sdk/samples/wordcount/src/main.rs:fn said}}

{{#include ../../../userspace/programs/sdk/samples/wordcount/src/main.rs:fn an_option_that_does_not_exist_ends_with_two}}
```

```sh
dukovo test
```

The tests run on your own computer, so they take no longer than those of any
Rust project.

## 6. Decide what it can reach

A command runs in the sandbox, as an app does. What is piped to it, it can read,
and it has a data folder of its own, which is its home. It reaches no other
file:

```sh
dukovo run --open README.md
```

`--open` hands it a file, as the desktop hands one to an app. For the files that
people name on its command line, choose one of two:

- **A permission.** `files.home` in `bundle.toml` opens a person's own files to
  it. They read your reason when they install it, with a warning. It is still
  in the sandbox: no other app's data, and no network unless you ask.
- **The person's own access.** The command then does all that a command of the
  system can. People allow it with a warning the first time it runs. It is for
  tools that would be useless otherwise, such as an editor of system files or a
  shell.

```toml
{{#include ../../../userspace/programs/sdk/app-build/src/bundle/guide_command.toml:commands}}
```

Take the least that works. `wordcount` is useful in a pipe with nothing.

## 7. Hand it out

```sh
dukovo pack
```

This writes a signed `.dkv`. After `bundle install`, the command is in every
shell by its name, which is the last part of its ID. Name others under
`[commands]`: one program can be several, and finds the name it was called by in
the first of `std::env::args_os()`.

[Publishing](../../handbook/src/publishing-an-app.md) gives it an address that
people install it from and get new versions.

## What scripts and AI clients see

A command speaks to scripts by its words, its output and its exit status, and
that is its interface: change it as carefully as a library's. AI clients are
offered nothing of a command by Dukovo yet, as they are of [an app with
windows](../../handbook/src/dukui-ai-clients.md).

## Troubleshooting

- **`permission denied` for a file you named.** The command is in the sandbox.
  See step 6.
- **The output stops half-way in a pipe.** What reads it ended, as `head` does.
  That is no error: end quietly, as `main` does above.
- **Colors show as odd characters in a file.** Write them only when
  `std::io::IsTerminal` says that standard output is a terminal, and never when
  the variable `NO_COLOR` is set.
