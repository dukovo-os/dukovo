<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# The SDK

Dukovo's SDK is one command, `dukovo`. It writes an app's project, builds
it for Dukovo, runs it on a Dukovo, tests, checks and packs it, on Linux,
macOS, Windows and Dukovo, with no source tree of Dukovo's. To write a
first app, see [Your first DukUI app](first-dukui-app.md). dukovo(1) lists
every command, dukovo-sdk(7) what an SDK holds, and bundle.toml(5) what
you write about an app.

## Getting it

`dukovo` is one program with no dependencies of its own. It comes with
each release of the SDK, as a file to download from the releases of
`dukovo-os/sdk` on GitHub. Until the first of them is there, make it and
the SDK's packages from the source tree
([Making the SDK](building.md#making-the-sdk)). Inside Windows' own
Linux, use the Linux one. It uses the Rust that rustup installs, so
install rustup first. `dukovo doctor` lists what else a computer needs,
such as QEMU 8 or later to run apps and Clang 20 or later for C code
inside an app, with what to type on your system.

Dukovo has no Rust compiler of its own yet. On a Dukovo, install rustup
and the Linux `dukovo` in a devbox (devbox(1)), and build and test there.

## What it fetches

An SDK has the number of the Dukovo release it belongs to, and an app says
which one it wants in `bundle.toml`: `sdk = "1.1"`. It runs on that release
and later ones. Each SDK is a few packages, fetched when first needed, and
listed in a signed index: a package that does not match it is thrown away.
`dukovo` asks before it fetches, never needs an administrator, and never
looks for a newer SDK by itself.

```
$ dukovo sdk list
$ dukovo sdk install 1.1
$ dukovo sdk remove --all
```

The last one removes everything `dukovo` made, says how much room that
gives, and leaves your projects and your developer key.

A company or a school that keeps a copy of the releases sets
`DUKOVO_SDK_MIRROR` to it, as an address or a folder. `dukovo` keeps
everything it makes in one folder when `DUKOVO_HOME` names one.

## Finding what you do not see

Your app looks right on your screen, in your language and your theme.
`dukovo check` looks at it as other people have it: it opens every preview
of the app in light, dark and high contrast, with large text, with longer
words, in each of its languages, from right to left, in a narrow window
and with every permission refused, and says what cannot be read, reached
or told apart, with the line that made it.

```
$ dukovo check
error[contrast]: "Saved" is #8a8f98 on #ffffff, a contrast of 3.25 to 1
where words of its size need 4.5: #72767e is the nearest color that is enough
  src/editor.rs:31    text(t!("saved")).color(QUIET)
  Seen in "Empty" and "Long titles", in light.
```

A preview is a function that gives the app in a state worth seeing, with
`#[dukui::preview]` on it. dukovo-check(7) has every rule, why it matters
and how to put it right, and how one place is let through with a reason.
`dukovo pack` looks for the same, and does not pack an app with an error.

## The developer pages without a network

The pages of developer.dukovo.org come with the SDK, so what you read is
about the SDK you build with:

```
$ dukovo docs button
$ dukovo docs save a file
$ dukovo docs --open button
```

A name shows its page, other words list the pages that have them, and
`dukovo docs` alone says what there is. `--open` shows the page in your
browser, with its pictures. It opens the file on your disk.

## AI clients

`dukovo mcp` gives an AI client the same pages, so that it reads about
DukUI before it writes code for it. In an app's folder it also lets the
client check the app, run its tests and see its previews as pictures. It
speaks the Model Context Protocol on standard input and output: the client
starts it, and there is no server to keep running. Most clients take it by
this JSON, in their settings or in a file of the project's:

```
{ "mcpServers": { "dukovo": { "command": "dukovo", "args": ["mcp"] } } }
```

Checks, tests and pictures build the app, and that runs its build scripts,
macros and tests with your own access and without a sandbox, as
`cargo test` does. So start a client in the folder of an app that you would
build yourself. `dukovo mcp` fetches nothing for a client, signs and
publishes nothing, and writes only in the app's `target/`. dukovo(1) has
the tools and their bounds.

## Your Rust stays as it is

`dukovo` asks rustup for the one nightly the SDK was built with, and makes
a toolchain of its own from it, named `dukovo-1.1`. The
`rust-toolchain.toml` of a new project names it, so Cargo and your editor
use it in that folder alone. An app's `Cargo.toml` and `Cargo.lock` name
what crates.io has; the crates that need a change to run on Dukovo come
from the SDK when `dukovo` builds for Dukovo.

## What leaves your computer

Nothing. There is no account, no report and no count. The network is used
only to fetch what you asked for, and after the first setup `dukovo` works
without one.
