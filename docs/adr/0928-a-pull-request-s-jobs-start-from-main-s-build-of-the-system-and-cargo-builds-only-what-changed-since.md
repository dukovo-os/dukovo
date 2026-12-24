<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0928. A pull request's jobs start from main's build of the system, and Cargo builds only what changed since

- Status: Accepted
- Date: 2026-12-06

## Context

Every CI job that boots the system builds it first, from nothing: the 20
boot shards, the two benchmark jobs, the image build, the instruction
counts, and the Linux and Go suites. On main's run of 7b2c75a8 a boot
shard took about 11 minutes before its first test: the build tool 41
seconds, the kernel 2 minutes 48 seconds (its fat LTO), the C test
programs 25 seconds, the programs on Rust's standard library 5 minutes 26
seconds and the user programs 41 seconds. The Rust cache that each job
restores (Swatinem/rust-cache) keeps only the crates.io crates of the root
workspace, about 100 MB; it drops the tree's own crates by design.

Cargo judges whether a crate is built by file times, not contents: a crate
is built again when a file the compiler read is newer than its last
build, and a build script when a file or folder it names
(`rerun-if-changed`) is newer, where a folder counts its own time and
every entry's. A build script that names nothing is run again whenever
the newest time among its crate's files differs from the one at its last
build, compared as text. A checkout writes every file when it is made, so
a build restored onto a fresh checkout is built again whole. Cargo's
`-Zchecksum-freshness` compares contents, but not for what build scripts
name; and a cache keyed by the whole tree would serve only a tree that
changed nothing.

## Decision

- **Main builds from nothing and saves its build.** Main's first boot
  shard runs `./ob build --release`, the build its tests make, then
  `./ob build-cache record`, which writes down in
  `target/build-cache.toml` the commit the build is of and when it ended,
  and saves `target/kernel`, `target/userspace`, `target/programs`,
  `kernel/patched` and that record, through
  `.github/actions/build-cache`. Main never restores a build. A job after
  the boot shards deletes all but main's two newest builds: the newest,
  and the one pull requests started before it may still be restoring.
- **A pull request's jobs start from it.** Every job of a pull request
  that builds the system drops what the Rust cache brought back of those
  folders, restores the newest build main saved under the same key, and
  runs `./ob build-cache adopt`. That fetches the recorded commit, lists
  what differs between it and the work tree (`git diff --no-renames`),
  and gives every tracked file that is unchanged, and every folder whose
  tracked entries are unchanged, the time 2000-01-01, as it does Rust's
  sources in the pinned toolchain's rust-src, from which the kernel and
  the user programs build `core` and `alloc`. What changed keeps the time
  the checkout gave it, and `adopt` checks that this is more than a
  minute after the build was recorded. Cargo then builds again what the
  change reaches, and nothing else. If anything fails, or the restore
  went wrong part way, the job drops the folders and builds from nothing.
- **The key holds what Cargo does not see.** `system-build-`, a hash of
  `rust-toolchain.toml` and of the parts of ob that change a build
  without Cargo seeing it (`rustc_wrapper.rs`, with `identity.rs` of the
  `app-build` crate, which give each crate its identity; `repro.rs`, whose
  path maps the wrapper applies; `patched.rs`, which makes
  `kernel/patched` and keeps it by its stamp), then the ports'
  cache key of the run
  ([ADR 0920](0920-ci-names-its-ports-cache-by-the-ports-stamps-and-a-phase-branch-s-pushes-keep-it.md)),
  which stands for the Clang that compiles the kernel's C, the C library
  and libraries every program links statically, and Rust's standard
  library for Radix, then the commit.
- **Every build script of the tree names what it reads.** dkv's and
  slots' named nothing, so an adopted build ran them again, with every
  program built on them; each now names `build.rs` itself, as the
  kernel's does on every target, and a unit test checks every build
  script under `kernel/`, `tools/` and `userspace/`.

## Consequences

- A pull request that changes no kernel crate takes the kernel as built,
  and one that changes no program or library the programs build on takes
  the programs; in a pull request that changes the kernel, the programs
  that use its libraries build again. Locally, a release kernel adopted
  onto a fresh checkout was taken as built in under a second, where it
  takes 4 minutes 36 seconds to build.
- What a restored build could hide, main shows: its run builds from
  nothing. A stale build can make a pull request pass that main then
  fails, never the other way.
- A pull request whose ports differ from main's (a change to a port, to
  `abi/`, or to the C library), or that changes the toolchain or those
  three files of ob, finds no build and builds from nothing, as before.
  So does every pull request between a push to main that changes the
  ports and that push's first boot shard saving its build.
- A pull request into a phase branch restores main's build: whatever the
  branch changed since main is built again.
- Main's build is about 470 MB compressed (472 MB on its first save),
  so the two kept hold under 1 GB of the cache, and each job downloads
  it after the ports' 3 GB. A refused download is not tried again: the
  job builds from nothing.
- The cache's paths are written twice in the action, for the restore
  and the save; a unit test checks they are the same.
