<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1240. One command writes, runs, tests, packs and publishes an app, on four systems

- Status: Accepted
- Date: 2026-12-23

## Context

Writing an app for Dukovo took the source tree: `./ob` to build the
toolchain and the crates, `dukui` to write the app, and a QEMU that the
tree's commands start. A developer who has never built Dukovo, and may
not own a computer that runs it, has none of that. The developer kits that
people choose need one command to write a first app and one to run it,
on the computer they already use.

## Decision

- **`dukovo` is the SDK as one command** (dukovo(1)). It writes a
  project, builds it for Dukovo, runs it on a Dukovo (a test machine or a
  computer of the developer's), tests, checks and packs it. Publishing it
  is a word of the same command, `dukovo publish`, which comes later in
  Phase 24. `dukui`, the smaller command that works inside the source
  tree, stays.
- **One program on four systems:** Linux, macOS, Windows and Dukovo. It
  has no dependencies of its own to install. It builds with the same code
  as `ob app` (the `app-build` crate), so an app is the same bundle
  wherever it is built. Dukovo has no Rust compiler before Phase 36, so
  until then an app is built there in a devbox (ADR 1154), with the Linux
  `dukovo`.
- **It fetches what it needs, once, after asking.** An SDK has the number
  of the Dukovo release it belongs to, and several stand side by side;
  `bundle.toml` says which one an app wants. The SDK's packages and their
  index are a TUF repository (the `tuf` crate, as the catalog's), made of
  files of the releases of `dukovo-os/sdk`, so there is no server to run
  (the `sdk-index` crate). `DUKOVO_SDK_MIRROR` names another place. A
  package that does not match the index is thrown away. `dukovo` never
  looks for a newer SDK by itself.
- **Nothing about the developer leaves their computer.** There is no
  account, no report and no count. The network is used only to fetch what
  was asked for. Nothing is installed for the whole computer, and nothing
  needs an administrator.
- **One table of commands** makes the reader of the command line, the
  help and the shells' completions. Every command takes `--json`, which
  writes one object for each line of news, so editors, scripts and AI
  agents use what a person uses. It ends with 0, with 1 when the work
  failed and with 2 when the command was wrong. `--yes`, or `CI` with
  nobody at the terminal, answers the question before a fetch.
- **A mistake is said where it is,** with the file, the line, what is
  wrong in plain words and what to type.

## Alternatives

- **Plugins of Cargo and a set of scripts.** A developer would learn which
  of several tools does what, each would find the SDK its own way, and on
  Windows the scripts would be a second set. `dukovo` still uses Cargo for
  what Cargo does.
- **An SDK to download as one archive, with its own Rust.** It is several
  hundred megabytes on each release, a developer who has Rust gets a
  second one that rustup does not know, and parts nobody uses (the test
  machine's image) come with it.
- **A package in each system's manager as the only way in.** Each takes
  its own time to list a program, and some systems have none. The managers
  can carry the same one program.
- **A server for the index.** It has to be run, paid for and watched. The
  releases of a repository serve files, and TUF makes where they come from
  of no matter.

## Consequences

- What is typed in the handbook works the same on Linux, macOS and
  Windows, and in a devbox on Dukovo.
- The index's first root is in `dukovo`, so a person signs it before the
  first release, and a key's loss is handled as the catalog's is.
- A newer `dukovo` comes the way the first one came, and an old one says
  when an SDK needs a newer one.
- The command's surface is a promise: a word or an option is not taken
  away without a reason, since scripts and CI jobs use them.
