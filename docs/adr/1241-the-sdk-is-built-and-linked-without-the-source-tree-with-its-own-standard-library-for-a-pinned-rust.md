<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1241. The SDK is built and linked without the source tree, with its own standard library for a pinned Rust

- Status: Accepted
- Date: 2026-12-23

## Context

An app in Rust for Dukovo is built for `x86_64-unknown-radix` (ADR 0070),
which Rust does not know: the tree builds the standard library for it,
the C library it links against and a compiler driver, and about two dozen
crates from crates.io need a change before they build (ADR 0080).
`[patch]` does not travel through crates.io, so an app's own `Cargo.toml`
cannot bring those changes. A developer has none of the tree, may be on
Windows or macOS, and must get the same bytes from the same sources as
any other computer.

## Decision

- **The SDK's `rust` package** holds what a build takes of the tree: the
  standard library, mlibc with its start files and headers, compiler-rt's
  builtins, `target.json`, the changed crates, DukUI with the crates of
  the tree it is made of, the lock the SDK was tried with and the licenses.
  `ob sdk` writes it from what the tree has built, and the `app-build`
  crate says how it lies on the disk.
- **One pinned nightly, and a toolchain of the SDK's own.** `dukovo` asks
  rustup for the nightly the package was built with and makes a toolchain
  named after the SDK, as `dukovo-1.1`: hard links to that nightly's files
  (copies where a link cannot be made) with `lib/rustlib/
  x86_64-unknown-radix/` beside them, joined by `rustup toolchain link`.
  The developer's toolchains stay as they were. rustc finds the target by
  its name in the toolchain's folder, with `-Zunstable-options` among the
  target's rustflags, and the `rust-toolchain.toml` that `dukovo new`
  writes names the toolchain for Cargo and editors.
- **Linking is by the `rust-lld` of the nightly,** with the start files
  and libraries of the package, as the package's `target.json` says. An
  app in Rust needs no C compiler. C code inside one (a `-sys` crate)
  needs the developer's Clang 20 or later, which `dukovo cc` runs with
  the target's flags and the package's headers.
- **Changed crates come by `--config`,** and only to a build that needs
  them. An app's own `Cargo.lock` names what crates.io has, so its tests
  and an editor work from it. A build for Dukovo has a lock and a folder of
  its own under `target/dukovo/`. Where a lock holds a version the SDK
  has no change for, `dukovo` moves it to the changed one's with `cargo
  update --precise` and says so. A crate the app has a `[patch]` of its
  own for stays the app's.
- **The toolchain's `cargo` is `dukovo`,** which starts Rust's own, beside
  it as `rust-cargo`, with the `--config` that names the SDK's crates. DukUI
  is on no registry, and an editor, `cargo clippy` and any other tool of
  Rust reads an app through `cargo`, so each finds DukUI without a word in
  the app's files. It adds nothing outside an app, and nothing to a call
  that `dukovo` makes, which has the crates already. `cargo add` of a crate
  that Dukovo changes writes the version it changes, since a newer one does
  not build for Dukovo.
- **The bytes are the same on each system,** but for one step of the
  compiler on macOS (the next point). Cargo runs rustc through
  `dukovo`, which gives each crate an identity made of what is compiled
  and of nothing that says where (ADR 0535), and writes the folders that
  differ between computers under names: `/app`, `/dukovo-sdk`, `/cargo`
  and `/app-target`, and `/crates/NAME` for a crate that lies beside the
  project. On Windows it asks rustc for the sources that a crate
  names by paths of its own, and has every source written with `/`. The
  linker's note of its version leaves out where it was built from. LLVM
  works out the sine of a number that it knows, and the like, with the C
  library of the computer that it runs on, whose last bit is another on
  Windows: it is told to leave those to the app, which costs DukUI's examples
  fewer instructions than one run differs from the next. Flags
  for C and settings of Cargo's profiles that the developer's environment
  holds for their own computer do not reach what is packed. Cargo has no
  way to leave out the settings in its home, so those that would are told
  before an app is packed. A job of the pull requests builds the same app
  on Linux, macOS and Windows and compares the packed files.
- **macOS has the same bytes with `--reproducible`,** which `dukovo pack`
  and `dukovo publish` take. LLVM's
  step that joins single numbers into vectors takes, of choices that are
  as good, the one that a sort leaves first, and the C++ library LLVM was
  built with decides which that is. The one on macOS is another than on
  Linux and Windows, so there a function can become other code that does
  the same. The flag builds without that step (`-C no-vectorize-slp`), in
  a profile and a folder of its own.

## Alternatives

- **Rust's target upstream, at tier 2.** A developer would add it with
  rustup and need no toolchain of the SDK's. Rust asks that named people
  stand behind a target, adds it at tier 3 first and needs a team's
  consent for each step, and the library for tier 2 is built by Rust's
  own CI. It runs on its own track and holds no app up (docs/roadmap.md).
- **`-Zbuild-std` on the developer's computer.** The first build of every
  app would build the standard library and the C library's bindings, which
  needs their sources and a C compiler, and two computers could differ.
- **The target's description given as a file to `--target`.** It needs
  `-Z` flags for Cargo, and rust-analyzer then needs the same in a
  configuration file in each project. A name in the toolchain's folder
  needs neither.
- **Building in a container.** It gives the same bytes without any of the
  work above, but needs Docker on Windows and macOS, which is a larger
  thing to install than the SDK and a license some companies do not allow.
- **Building every app without that step of LLVM.** Every packed app
  would be the same everywhere, with no flag to know of. Measured on
  DukUI's crates in instructions, a busy frame takes 0.7 % more without it
  and a long text 0.4 %, but a WebP picture 3 %, a PNG 4 %, a JPEG 11 % and a
  lossless WebP 30 %. Everybody who runs an app would pay for what few
  compare.
- **Changed copies of the crates on crates.io under names of their own.**
  Every dependency of a dependency would have to name them.

## Consequences

- Each SDK belongs to one nightly; a later SDK may ask for a later one.
- `ob` and `dukovo` share the code that decides a build's bytes, so a
  change to `app-build`'s identity changes the caches' keys (ADR 0928).
- The package is built by the tree's ports, so a release of the SDK needs
  a tree that has built them.
- DukUI is not on crates.io, so an app of it builds with the SDK's
  toolchain alone, and `cargo add dukui` does not find it. Publishing DukUI
  there, with its changed crates under names of our own, takes names that a
  person registers.
- A new Rust that calls its `cargo` another way may need a change of the
  stand-in before the SDK can move to it.
- The package does not depend on the developer's computer, so one is made
  for every system.
