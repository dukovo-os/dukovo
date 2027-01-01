<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Compilers from the catalog

With these you write and build programs on Dukovo itself: in C and C++
with LLVM's Clang, and in Rust. The [build tools](build-tools.md), such as
CMake, Ninja and make, find them by name, and so do your editor and your
scripts.

Both are large: about 400 MB for LLVM and 700 MB for Rust once they are
installed. They run with your own access. The first time a command of each
runs, also when a build runs it, Dukovo asks, with a warning, whether it
may; answer `A` to allow all of that bundle's commands always.

<!-- guide: org.llvm.llvm -->

## Clang and LLVM

Clang compiles C and C++, LLD links, and LLVM's tools list, copy and take
apart what they make. One bundle has them all, with the headers and
libraries that programs for Dukovo are built with:

```
$ bundle install org.llvm.llvm
$ cc -O2 -Wall -o hello hello.c
$ ./hello
$ c++ -std=c++23 -o shapes shapes.cpp
```

`cc`, `c++`, `cpp`, `ld`, `ar`, `nm`, `strip` and the other names that
build files look for are there beside `clang`, `clang++`, `ld.lld` and the
names that begin with `llvm-`.

A program holds its libraries, so you can copy it to another Dukovo
machine and run it there. To have it load them when it starts, as a
program with plugins does, link it with `-dynamic`; `-shared` makes a
library to load:

```
$ cc -shared -fPIC -o libgreet.so greet.c
$ cc -dynamic -o hello hello.c -L. -lgreet -Wl,-rpath,'$ORIGIN'
```

Your code sees `__dukovo__` and `__radix__`, the name of Dukovo's kernel,
and not `__linux__`.

Clang also builds for no system at all, as a kernel or a boot loader
needs, for x86-64, 64-bit Arm and RISC-V:

```
$ clang --target=aarch64-unknown-none-elf -ffreestanding -nostdlib -c start.c
```

`clangd` tells an editor what is in your code and what is wrong with it,
and `clang-format` lays it out. There is no debugger yet.

<!-- guide: org.rust-lang.rust -->

## Rust

Rust comes with its compiler, Cargo, `rustdoc`, `rustfmt`, Clippy and
rust-analyzer. It links programs with LLD, which is in LLVM's bundle:

```
$ bundle install org.llvm.llvm
$ bundle install org.rust-lang.rust
$ cargo new hello
$ cd hello
$ cargo run
```

It is a nightly version, the one Dukovo itself is built with, and moves
when Dukovo does. So `#![feature(...)]` and Cargo's `-Z` options work, and
there is no `rustup`: a `rust-toolchain.toml` in a project changes nothing.

Programs are for Dukovo, `x86_64-unknown-radix`. The libraries for
`x86_64-unknown-uefi` and `aarch64-unknown-none` are there too, and the
source of the standard library, for other targets:

```
$ cargo build --target x86_64-unknown-uefi
$ cargo build -Z build-std=core,alloc --target riscv64gc-unknown-none-elf
```

Most crates build as they are. One that asks for each system by name may
not know Dukovo, which Rust calls `radix` and counts as Unix; `libc` is the
first of them, and many others use it. The bundle has changed copies of the
most used ones. Where a build of yours says that something is not found in
`libc`, give Cargo the file that names them:

```
$ cargo build --config "$(rustc --print sysroot)/lib/rustlib/x86_64-unknown-radix/crates/crates.toml"
```

Cargo takes a copy only when your `Cargo.lock` has the same version of the
crate. It says which copies it did not use; `cargo update -p libc --precise`
with the version it names makes them the same. An app that you make with
the [SDK](sdk.md) has them without asking.
