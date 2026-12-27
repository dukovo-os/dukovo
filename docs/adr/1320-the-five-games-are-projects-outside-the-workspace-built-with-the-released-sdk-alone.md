<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1320. The five games are projects outside the workspace, built with the released SDK alone

- Status: Accepted
- Date: 2026-12-26

## Context

ADRs 0950 and 0951 made Meander, Rubble Rebound, Zenith Zappers, Mine Mosaic
and Suit Yourself stopgaps on a game kit of their own, until DukUI and the SDK
were there. Both are. The games are written anew, and they are also the first
proof that an app of this size can be made with what a developer outside this
repository gets.

## Decision

- **One project each**, in `userspace/programs/games/`: `meander`, `rubble`,
  `zappers`, `mosaic` and `suits`. Each is a workspace of its own, with its own
  `Cargo.toml` and `Cargo.lock`, so that it builds inside a folder whose
  `Cargo.toml` does not list it.
- **DukUI and published crates only**, named by version. No project names a
  path, a git address or a crate of this repository that isn't published.
- **What two games need is DukUI's or the SDK's.** There is no crate that the
  games share, as an outside developer would have none. A game that lacks
  something does not work round it: it is added to DukUI or the SDK.
- **One library and one program in each**, so that tests reach the game.
- **The catalog packs the project.** A recipe's `[bundle]` names its folder with
  `app`, and the manifest, the icon, the words, the skills and the files come
  from there, through the code `dukovo pack` uses. The recipe repeats the ID, the
  name and the version, and `ob` refuses a recipe that differs from the project
  or a `Cargo.toml` that names a path, a git address or a crate that only this
  repository has.
- **In the repository they are built with its DukUI**, which
  `games/.cargo/config.toml` gives them, with the crates that `ob` patches. A
  copy of a project elsewhere has none of that file, and CI builds, checks,
  packs and tests such copies with the SDK made from the same commit.

## Alternatives

- **Members of the programs' workspace.** They would build with path
  dependencies and unpublished crates, and would prove nothing about the SDK.
- **A crate that the games share**, for pages, plates and kept files. It hides
  what DukUI lacks from the person who writes the next game.
- **To go on with `game-kit`.** It speaks the window server's protocols itself,
  and each new ability of the desktop would be written twice.

## Consequences

- What one game needed is there for every app: pages, plates, a week, figures,
  an app's kept files, pans and long presses, and loops of their own.
- Some code stands nearly word for word in several games, where it is each
  game's own.
- The catalog's bundle and the one `dukovo pack` makes have the same manifest and
  files. The programs differ, as DukUI comes from this repository in one and
  from the SDK's index in the other, and so do the papers of the licenses: the
  catalog's bundle has the SBOM and the texts that every bundle of the catalog
  has.
- Each project has a `Cargo.lock`, which names what DukUI is made of. A change of
  DukUI's crates needs the five brought along, and a build of the catalog's
  bundle refuses a lock that DukUI has outgrown.
- `game-kit` and the earlier crates are gone. A bundle's ID and the folder of
  what it keeps are the same as before, and each game reads the best scores of
  its earlier version once.
