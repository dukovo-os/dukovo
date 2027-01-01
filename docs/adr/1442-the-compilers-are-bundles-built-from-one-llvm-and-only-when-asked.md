<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1442. The compilers are bundles built from one LLVM, and only when asked

- Status: Accepted
- Date: 2027-01-01

## Context

To build Dukovo on Dukovo, and programs for it, a machine needs a C and
C++ compiler, a linker and Rust. The build machine uses Clang and LLD
(ADR 0069) and a pinned nightly of Rust, whose code generator is LLVM's
too. GCC is not ported: whatever Clang can build, it builds.

The compilers differ from every port before them:

- **They take hours.** LLVM is some 3,700 files of C++ and Rust's
  compiler takes an hour after it, where all other ports together take
  80 minutes.
- **They are large**, several hundred megabytes each once installed.
- **They must agree with the rest of Dukovo**: programs link the C
  library, and a program in Rust links the standard library and the
  crates of exactly the compiler's version.

## Decision

- **Two bundles in the catalog, LLVM and Rust**, neither of them in the
  image. LLVM's has Clang, LLD, clangd, clang-format and LLVM's tools,
  with the headers and libraries of the C library, libc++ and the kernel.
  Rust's has rustc, rustdoc, Cargo, rustfmt, Clippy and rust-analyzer,
  with the standard libraries of Dukovo, UEFI and bare 64-bit Arm, and
  the library's source.
- **One LLVM for both**: the commit of Rust's copy of LLVM that the
  pinned nightly is built with. It is a release of LLVM with a few fixes
  from later ones. ports/llvm builds its libraries once, puts Clang and the
  tools into the bundle, and keeps the libraries for ports/rust.
- **The Rust of Dukovo is the pinned nightly**, from that nightly's own
  source. Its version says so, and its standard library for Dukovo is the
  one `ob` builds every program with (ADR 0070), copied. So what one
  builds the other can link, and Dukovo builds itself with the same
  compiler on either system. When the pin moves, both ports move with it;
  a test of ob's holds them together.
- **The nightly builds them in one step.** It is of the source's version,
  so it can build the compiler for Dukovo directly, as a distribution
  rebuilds its Rust (`build.local-rebuild`). No compiler for the build
  machine is built in between, and no LLVM for it.
- **Dukovo is a target that both know by name**, `x86_64-unknown-radix`,
  after its kernel, as ADR 0070 has it. Clang links programs as `ob`'s
  wrapper does: one that holds its libraries and runs at any address,
  unless `-dynamic` asks for the dynamic linker.
- **rustc links with LLD by itself**, without a C compiler, from the C
  library and start files that are beside its standard library. With
  `-C linker=cc` it goes through Clang, which a crate with C code of its
  own needs.
- **LLVM's tools are one program** that is each of them by the name it is
  run by, with the other names as the bundle's aliases (ADR 0492), so that
  the code they share is installed once. `cc`, `c++`, `ld`, `ar` and the
  rest are among those names, since that is what build files look for and
  the catalog has no other compiler.
- **Only `./ob ports --compilers` builds them.** A recipe that says
  `compiler = true` is left out of every other build of the ports, and of
  the cache of ports that CI's jobs share. CI builds them in a workflow
  of its own, for a pull request that changes one of the two ports or the
  pinned toolchain, and by hand. That workflow alone runs the boot test
  `compilers`.

## Alternatives

- **LLVM's own release for Clang, and Rust's copy for Rust.** Two builds
  of hours each for versions that differ by a few fixes.
- **Shared libraries of LLVM** in one bundle for the other to load. A
  bundle does not know where another one is, or whether it is there
  (ADR 1440), and the two could then only be updated together.
- **The stable release of Rust.** Programs want it, but Dukovo's kernel
  needs a nightly, and two versions of Rust cannot link each other's
  crates. A stable Rust can be a second bundle when there is a wish.
- **rustup.** Its servers have no compiler for Dukovo.
- **The Linux compilers in a container**, as the SDK's guide has it. That
  works today for apps, and stays; but it is Linux that builds then, not
  Dukovo.

## Consequences

- A change of the C library's or the kernel's interface makes the
  compilers out of date, as it does every port. Nothing builds them again
  until someone asks.
- Until the next signing of the catalog the compilers on people's machines
  are the last signed ones. They keep working: the interface they use
  does not change under them.
- There is no debugger and no sanitizer yet; `docs/deferred.md` has both.
