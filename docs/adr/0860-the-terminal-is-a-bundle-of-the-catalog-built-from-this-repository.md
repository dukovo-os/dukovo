<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0860. The terminal is a bundle of the catalog, built from this repository

- Status: Accepted; the terminal is a program of the system since [1063](1063-two-editions-desktop-and-server-and-the-terminal-is-the-system-s.md), and the tree source is the games'
- Date: 2026-11-29

## Context

Release 1.1 brings the desktop its first application of Dukovo's own:
a terminal, with its tabs in its window's title bar (ADR 0861). It is
written in this repository, beside the window server it is drawn for,
and uses the repository's own crates: `sysapi` for a terminal's two
ends and a memory file, `window-protocols` for the two protocols of
Dukovo's that it speaks, `window-frame` for drawing and `keymap`
for the keys' Latin letters. None of them has an interface outside the
repository yet: the SDK is release 1.5's.

An application reaches a machine in one of two ways. A program of the
image is built with the system and is updated with it. A bundle is a
`.dkv` file of the catalog, which a person installs and updates on
its own (ADR 0370); until now every bundle was a port of someone
else's program, fetched by a commit or an archive's hash.

The image is a server's first (ADR 0078): a machine without a screen
has no use for a terminal emulator, its text shaping or its fonts'
rasterizer, and the desktop itself can be left out of an image.

## Decision

- **The terminal is the bundle `org.dukovo.terminal`**, of the
  catalog and not of the image. Its command is `terminal`.
- **Its port is built from the tree.** A recipe's source may be
  `tree`: the folders and files of this repository the bundle is
  built from, as paths from its root. Nothing is fetched; `build.sh`
  builds the crate where it lies, a member of the programs' workspace,
  with the workspace's lock, into the port's own build folder.
- **What `tree` names is what the port's stamp counts.** `ob`
  hashes each path named. After the build it reads the list of crates
  the program links and fails if a crate of this repository lies
  outside every folder named: a change to anything the program is
  built from builds the port again, and a recipe cannot fall behind
  the crate's dependencies unnoticed.
- **Only a bundle's port may be built from the tree.** What the image
  carries of the repository is built with the image.
- **The bundle has a version of its own**, 1.0.0, which is the
  crate's: `terminal --version` and the catalog say the same, and a
  test of `ob` holds the two together. It moves with the terminal's
  own changes, not with Dukovo's releases.
- **Its command runs with the person's access**, as the catalog's
  command-line tools do, and not in a sandbox: a terminal starts the
  person's shell, which is the person. It comes to the desktop as a
  program of the person's own (ADR 0840), by `WAYLAND_DISPLAY`.
- **Its licenses are checked as any bundle's.** The crates it links
  are listed for its SBOM; the crates of this repository are part of
  Dukovo; the C library, Rust's standard library and libxkbcommon,
  which the program carries, are named by the recipe's `links`.

## Alternatives

- **A program of the image.** The simplest to build, and there with
  the desktop. Every image would carry it, a server's too, and it
  could be updated only with the whole system. Whether a release's
  image should come with bundles already installed is a question for
  the desktop's releases (`docs/deferred.md`).
- **A repository of its own, ported by a commit like any other.** The
  terminal would be built against crates of this repository that
  promise nothing between two commits, so each change to one of them
  would need two pull requests in step, and the window server's tests
  could not run the terminal they are changed for.
- **Links in the port's folder to the crates it is built from.** The
  stamp follows links, so this needs no new key. It also needs a link
  for every crate, kept by hand, and says nowhere which crates those
  are; the check after the build is what makes the list trustworthy,
  and it reads better against a list in the recipe.
- **No stamp for such a port: build it every time.** A port is built
  for every boot test that installs a bundle; minutes each time.

## Consequences

- `ob ports` builds the terminal with the catalog, and `ob test`
  runs its unit tests with the other programs' on the host.
- The catalog's pipeline needs nothing new: the bundle is packed,
  signed and published as the others are.
- A second bundle of Dukovo's own code is a recipe with a `tree`.
- The terminal is not on a freshly installed system: `bundle install
  terminal` brings it. A desktop with nothing in it has no key that
  opens one yet (`docs/deferred.md`).
- The bundle's manifest says the oldest Dukovo it runs on as every
  catalog bundle's does; it needs a desktop of release 1.1 or later to
  show a window, and says so when it finds none.
