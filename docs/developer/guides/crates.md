<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Crates and C code

An app is a Cargo package like any other, so what you need is most often on
[crates.io](https://crates.io):

```sh
cargo add jiff
dukovo run
```

## What works

| Crates that | Work |
| --- | --- |
| compute, parse, format, compress or keep data in memory | yes, as they are |
| use files, threads, sockets and processes through `std` | yes, as they are |
| call the system themselves, such as `tokio`, `mio`, `rustix`, `nix`, `socket2`, `libc`, `getrandom`, `ring`, `crossterm` and `filetime` | yes, with a small change that the SDK brings |
| build a library in C | yes, with Clang ([below](#c-code)) |
| draw windows, such as `winit`, `gtk4` and `egui`'s window | no: DukUI does that |
| speak to something of Linux, macOS or Windows alone, such as `inotify`, `io_uring` or the registry | no |

To Rust, Dukovo is `target_os = "radix"`, of the family `unix`. A crate that asks
only for `cfg(unix)` most often builds, and one with a list of systems says that it
does not know this one.

## The versions that have a change

The SDK's changes are for one version of a crate each. `cargo add` in a Dukovo project
writes that version, even when crates.io has a newer one:

```console
$ cargo add tokio
      Adding tokio v1.54.1 to dependencies
```

When your `Cargo.lock` has another, `dukovo` moves it to the changed one and says so:

```console
$ dukovo build
tokio from 1.54.2 to 1.54.1 in Cargo.lock: the version Dukovo changes
```

Commit the lock file. Your tests on this computer use the crate as crates.io has it;
the change is only in what is built for Dukovo. When `Cargo.toml` or a crate in it asks
for a newer version than the SDK has, the build stops and says who asks. Take
`cargo add NAME@VERSION` with the version it names, or an older version of that crate,
until the next SDK.

You can change a crate yourself with `[patch.crates-io]` in `Cargo.toml`. Yours is
then used and the SDK's is not.

## Async crates

DukUI runs `cx.spawn`'s tasks on `tokio`, with its timers and sockets on. So an async
crate made for `tokio`, such as `reqwest` or `tokio-tungstenite`, works in a task, and
you start no runtime. For requests to a server, the SDK has [a client](network.md).

A crate that blocks, such as `ureq` or `rusqlite`, goes in `cx.spawn_blocking`, and one
that computes in `cx.spawn_compute`, which has a thread for each processor.

## C code

Some crates build a library in C as you build your app, such as `reqwest` for its
cryptography and `rusqlite` with the feature `bundled`. That needs Clang 20 or later on
your computer. `dukovo doctor` says whether it is there and what to type if not. Then
there is nothing to set:

```sh
cargo add rusqlite --features bundled
dukovo build
```

For C of your own, use the [`cc`](https://docs.rs/cc) crate in `build.rs`. `dukovo`
sets the compiler and the C library for it. C code is not checked as Rust is, so keep
it small, and read a file of a stranger's in Rust where you can.

A library that a Dukovo has installed cannot be used: an app brings what it needs, and
so it still runs when the system changes.

## Crates of your own

A workspace works as everywhere: put the app's parts in crates beside it. A library
with messages of its own names itself with [`dukui::library!`](reference:library), so that
they never clash with the app's.

## Before you take one

Each crate runs code of its author's on your computer as it builds, and in your app on
everybody's. Look at how it is kept, and prefer few. `cargo tree` shows what comes
along. `dukovo check` says when a crate's license is one that an app may not carry, and
`dukovo pack` puts the licenses of all of them in the bundle for you.

## Troubleshooting

- **"can't find crate for `core`", or a target that is not installed.** `cargo build
  --target` was run by hand. Use `dukovo build`, or set nothing: `cargo test`, `cargo
  check` and your editor work as they are.
- **An error in a crate that names an unknown `target_os`.** It has no support for this
  system. Look for a feature that leaves the part out, or another crate.
- **`clang` is not found, or too old.** `dukovo doctor` has the line to type for your
  computer.
- **A crate finds the wrong tool by `uname` or a shell script.** It was made for one
  system. Its `-src` or `bundled` feature often builds without.
