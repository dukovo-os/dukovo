<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Without Rust yet

Apps for Dukovo are written in Rust. Other languages are to follow once the kit has
proved itself in this one. You can set Rust up in a few minutes, and a first app needs
only a small part of it.

## Linux and macOS

Rust comes from rustup, which also keeps it up to date. Run this in a terminal
and follow the questions:

```sh
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```

Open a new terminal afterwards, so that it finds `cargo`.

## Windows

Download `rustup-init.exe` from
[Install Rust](https://www.rust-lang.org/tools/install), run it and follow the
questions. It may ask you to install the Visual Studio C++ Build Tools, which
Rust needs on Windows.

## The rest

Then get Dukovo's SDK, and let it say what else your computer needs, such as
QEMU to run apps:

```sh
cargo install dukovo
dukovo doctor
```

## How much Rust to learn

For a first app you need:

- a `struct` for what the app knows, and an `enum` for what a person can do;
- `impl`, to give a type its functions;
- `match`, to act on each command;
- the difference between a value you own and one you borrow with `&`;
- short functions written in place, such as `|done| done`.

Traits of your own, lifetimes and async can wait.
[The Rust Programming Language](https://doc.rust-lang.org/book/) teaches all of
it, [Rust by Example](https://doc.rust-lang.org/rust-by-example/) shows it in
code, and [Rustlings](https://github.com/rust-lang/rustlings/) gives small
exercises.

If you know another framework, the pages under "Coming from" show how its ideas
map to this kit, for example [React](../coming-from/react.md) and
[SwiftUI](../coming-from/swiftui.md). Then write
[Your first app](../../handbook/src/first-dukui-app.md).
