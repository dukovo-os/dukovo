<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# The SDK

Dukovo's SDK is one command, `dukovo`. It writes your app's project, builds
it, runs it on a Dukovo, tests, checks and packs it, on Linux, macOS, Windows
and Dukovo. Apps are written in Rust, and other languages follow once the kit has
proved itself there. To write a first app, see
[Your first DukUI app](first-dukui-app.md).

## Getting it

`dukovo` uses the Rust that rustup installs, so install rustup first. Then:

```sh
cargo install dukovo
dukovo doctor
```

`dukovo doctor` lists what else your computer needs, such as QEMU 8 or later
to run apps and Clang 20 or later for C code inside an app, with what to type
on your system. Inside Windows' own Linux, follow the steps for Linux.

The [Rust of the catalog](compilers.md) builds programs on Dukovo itself, but
`dukovo` does not use it yet. To build apps on a Dukovo, install rustup and the
Linux `dukovo` in a devbox, and build and test there. `dukovo --help` lists
every command.

## What it fetches

An SDK has the number of the Dukovo release it belongs to, and an app says
which one it wants in `bundle.toml`: `sdk = "1.0"`. It runs on that release
and later ones. Each SDK is a few packages, fetched when first needed and
listed in a signed index: a package that does not match it is thrown away.
`dukovo` asks before it fetches, never needs an administrator, and never looks
for a newer SDK by itself.

```sh
dukovo sdk list
dukovo sdk install 1.0
dukovo sdk remove --all
```

The last one removes everything `dukovo` made, says how much room that gives,
and leaves your projects and your developer key. A company or a school that
keeps a copy of the releases sets `DUKOVO_SDK_MIRROR` to its address or
folder. Set `DUKOVO_HOME` to choose the folder `dukovo` keeps everything in.

## Finding what you do not see

Your app looks right on your screen, in your language and your theme.
`dukovo check` looks at it as other people have it: it opens every preview in
light, dark and high contrast, with large text, with longer words, in each of
the app's languages, from right to left, in a narrow window and with every
permission refused. It says what cannot be read, reached or told apart, with
the line that made it.

```console
$ dukovo check
error[contrast]: "Saved" is #8a8f98 on #ffffff, a contrast of 3.25 to 1
where words of its size need 4.5: #72767e is the nearest color that is enough
  src/editor.rs:31    text(t!("saved")).color(QUIET)
  Seen in "Empty" and "Long titles", in light.
```

A preview is a function that gives the app in a state worth seeing, with
`#[dukui::preview]` on it, and `dukovo preview` shows it as you write it
([Previews of DukUI apps](dukui-previews.md)). Give each window two or three:
empty, with real content, and when something failed. In each of them the check
looks for

- words that are hard to see on what is behind them, or that are cut off
- controls that have no name, that the keyboard does not reach, that are
  too small for a finger or that cover each other
- a window that never comes to rest, and one that shows nothing once its
  permissions are refused.

Where the app means it so, let that one place through and say why:

```
#[dukui::allow(contrast, reason = "the name is in the title too")]
fn faint_name(&self) -> Element<EditorCommand> {
```

The check says so when the line is needed no more.

It also names a call that asks the clock or chance by itself, as
`Instant::now()` does: `dukovo run --watch` and `dukovo replay` bring the
app back by its recording, which has only what `cx.now()` and `cx.random()`
gave.

dukovo-check(7) has every rule, why it matters and how to put it right.
`dukovo pack` looks for the same, and does not pack an app with an error.

## Every control, with its code

```
$ dukovo gallery
$ dukovo gallery sliders
```

The window of the previews opens with the gallery of DukUI: every control on
a page, where it can be pressed and typed in, and in every theme and language.
"Code" under a control shows what makes it. The field above the pages finds a
control by the words under it, or by its name in code, such as `range_slider`.
The first time the gallery is built, which takes some minutes.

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

`dukovo` asks rustup for the one nightly the SDK was built with, and makes a
toolchain of its own from it, named `dukovo-1.0`. The `rust-toolchain.toml`
of a new project names it, so Cargo and your editor use it in that folder
alone. An app's `Cargo.toml` and `Cargo.lock` name what crates.io has, and
the crates that need a change to run on Dukovo come from the SDK when
`dukovo` builds for Dukovo.

## Your app beside the installed one

On a Dukovo computer, `dukovo run` runs your app from its folder. The
desktop marks it with a small wrench on its icon and with "(developing)"
behind its name, in the Super menu, on the taskbar and in its windows'
titles, so that you never take it for the installed one. It has data of its
own and asks for its permissions itself. A right press on it offers
"Remove it...", which takes its data and leaves your folder as it is.

Settings, System, For developers shows every app you are developing, the
other computers whose apps run here as yours, and your developer key. An
app you published is updated only with the key that signed it, so press
"Save a copy..." there, or type `dukovo key copy FILE`, and keep the copy
away from this computer. An administrator can turn developing off there for
everyone who uses the computer.

## What leaves your computer

Nothing. There is no account, no report and no count. The network is used only
to fetch what you asked for, and after the first setup `dukovo` works without
it. You can write, test and pack an app on a computer that is offline.

## Troubleshooting

- `dukovo` is not found after the install: the folder `~/.cargo/bin` is not on
  your path. Open a new terminal.
- A command cannot build or run: run `dukovo doctor`, and then
  `dukovo doctor --fix`, which asks before each step.
