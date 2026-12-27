<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1242. A developer writes `bundle.toml`; the manifest is made from it and from the code

- Status: Accepted
- Date: 2026-12-23

## Context

A bundle's `manifest.json` (ADR 0221, manifest.json(5)) is what the
installer reads and a person is asked to trust: permissions, commands,
files, the version and the system release the app needs. Written by hand,
it repeats what `Cargo.toml`, the Fluent files and the code already say,
and it drifts from them.

## Decision

- **The developer writes `bundle.toml`** (bundle.toml(5)) beside
  `Cargo.toml`, and never `manifest.json`. It says the ID, the name, the
  icon, the SDK, the kind and each permission with the reason people read:
  what only the developer can say, and what a person is asked to trust. It
  is read strictly: a key that is not known is an error that names its
  line and the nearest key that is.
- **The rest comes from the project and the program.** The version and
  license come from `Cargo.toml`, the languages from the Fluent folders,
  the commands from the `commands/` folder (dukui-commands(5)), and the
  DukUI version and stored models from records that DukUI's macros write
  into a section of the program. The program is read as a file, never run,
  so a program for another computer is read too. What the code uses with no
  record, such as notifications or a listening socket, is read from the
  names of its functions.
- **What an app offers AI clients needs no step of its own.** The
  `commands/` folder stays in the source tree, so that a review sees what a
  change does to the app's interface, and the tests that DukUI's macros
  write make it. The macros also leave a hash of each declaration in the
  program. `dukovo run` and `dukovo pack` compare those with the ones the
  folder was last written from, and have the tests write it when they
  differ: `run` beside the app, which does not wait for it, and `pack` and
  `publish` before they make the bundle. In a job nothing is written, and a
  folder that differs is refused, since what is packed there is what was
  reviewed. A file whose commands the program does not have is an error.
- **Code that uses what is not asked for is an error** that prints the
  lines to add. Nothing is added to a manifest behind the developer's
  back.
- **`dukovo pack` checks against the last version packed:** it says what
  the new one asks for in addition, and refuses a command that is gone or
  takes something else unless the major version goes up. It also refuses
  two commands with one prefix, and advises on a shortcut used twice.
- **An app with windows may say that it works in a terminal too**
  (`terminal` of `[app]`), as a game that plays in text over SSH does. One
  project and one bundle have both faces: the display is then optional,
  `main` chooses by its words and by `dukui::can_show_windows`, `dukovo run
  --text` runs the second face, and `dukovo check` starts it with no
  display, since nobody at a desk would notice that it waits or crashes
  there.
- **One maker of manifests.** `dukovo` and `ob app` use the same code
  (`app-build`), which holds the result to manifest.json(5) by the reader
  that installs it, and names each of its errors on the line of
  `bundle.toml` it came from. The manifest made is kept at
  `target/dukovo/manifest.json` to look at.

## Alternatives

- **A second project for the terminal.** Two versions, two installs and
  two sets of saved games for what a person knows by one name.
- **`manifest.json` written by hand,** as the image's own bundles were.
  It is the format of the installer, not of a person: it has no comments,
  and every fact in it that the code knows is a second copy.
- **The permissions from the code alone.** Nobody would write the reason a
  person reads, and a dependency could add a permission without the
  developer seeing it.
- **The facts from running the program.** A program for Dukovo does not
  run on the developer's computer, and running one to learn what it may do
  trusts it first.
- **A table in `Cargo.toml`.** Cargo warns of nothing it does not know
  there, a mistyped key is silently no key, and an app in C or Python has
  no `Cargo.toml`.

## Consequences

- A manifest cannot say less than the code does about what it uses, as far
  as the functions it holds show it. Where a release profile strips those
  names, `dukovo check` reads the app's own sources in their place, which
  do not show what a library uses.
- `bundle.toml` is a promise: a key is not taken away.
- A bundle of files alone names no program, so manifest.json(5) allows a
  manifest without one, which needs Dukovo 1.1.
