<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1445. Dukovo is built on Dukovo with the same `ob`

- Status: Accepted
- Date: 2027-01-01

## Context

Dukovo was built on Linux alone. With build tools (ADR 1440), compilers
(ADR 1442) and QEMU (ADR 1444) in the catalog, a Dukovo machine has what a
build needs. What was left is `ob`, which looked for Linux's packages, and
the crates `ob` is made of, some of which ask for each system by name and
do not know Dukovo's.

## Decision

- **The same `ob`, from the same tree, builds on both.** `./ob image` and
  `./ob run` are the commands on Dukovo too. There is no second build
  system and no list of steps for Dukovo apart.
- **The crates are changed before `ob` is built.** On Dukovo the wrapper
  reads `tools/xtask/on-dukovo.sh`, which fetches those of `ob`'s crates
  that the image's programs have patches for, checks each against
  `Cargo.lock`, applies the same patch, and tells Cargo of them in a file
  of its own. Cargo writes the lock that names them beside that file, so
  the tree's own `Cargo.lock` stays as it is.
- **`ob doctor` names bundles.** Each thing `ob` needs has its place on
  Dukovo in one table: a bundle of the catalog, Dukovo itself, or nowhere.
  A test checks that each requirement has one. What is nowhere is needed
  only by tests that compare Dukovo with Linux or read what it wrote with
  Linux's programs; the doctor lists it as a note and is content.
- **Programs for the build machine are built as on Linux**, with the
  catalog's Clang. Configure scripts that run there are told that they
  build on `x86_64-pc-none` where they would not know Dukovo's name.
  Those in Rust are built as the system's programs are, by the ports'
  Cargo: crates.io's crates do not know Dukovo.
- **Rust's library is fetched as Rust publishes it**, on Linux too, and no
  longer taken from the toolchain. The copy in Dukovo's Rust bundle is the
  library as it was built, with the patches of that day, where the tree's
  may be newer.
- **The unit tests are built as the system's programs are.** On Linux they
  are programs of the build machine, with its libraries. On Dukovo the two
  are one: `ob test unit` uses the ports' Cargo, the crates that know Dukovo
  and the image's libraries. It leaves out the tests for which Linux's
  programs make and check disks, and the tools that are programs for
  Linux, and names them. It goes on after a test that fails, since all of
  them take hours, and ends with what failed.
- **The proof is a Dukovo built on Dukovo**, started in QEMU on Dukovo. The
  boot test `self-build` makes it, from the bundles and the tree alone. It
  takes hours and fetches sources, so it runs only when it is named.

## Alternatives

- **Patched crates in the tree, for every build machine.** Linux's builds
  would take changes they do not need, and each new release of a crate
  would have to be mended before anyone could build.
- **Building inside a Linux container on Dukovo.** It shows that Dukovo
  runs Linux's tools, not that it can build itself.
- **A smaller build for Dukovo**, without the parts that were hard: GRUB,
  memtest86+ and the locales. Then what is built there is not Dukovo.

## Consequences

- A crate that `ob` takes up and that does not know Dukovo needs a patch
  in `ports/rust-crates`, or `ob` stops building on Dukovo. A unit test
  checks that the patches' versions are those of `Cargo.lock`.
- A build that fills the memory ends the person's session with it, as all
  that a person runs is in one resource domain (ADR 0029). So `ob` starts no
  more Rust compilers at once than the memory has room for.
- There is no KVM on Dukovo: QEMU emulates the processor, and boot tests
  take many times as long as on Linux. CI keeps running them on Linux.
- Dukovo's Rust is that of one nightly release. When
  `rust-toolchain.toml` moves, the catalog's Rust moves with it.
- The ports of the catalog can be built on Dukovo one by one as well, but
  only the image's are known to.
