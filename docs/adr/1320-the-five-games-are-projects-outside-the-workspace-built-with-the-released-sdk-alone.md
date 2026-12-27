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
- DukUI is not published yet. A build in this repository has to say where
  `1.0.0-alpha.1` is found, and no check of `ob` or CI job builds these folders
  or refuses a path dependency in them. Both are still to do, as are the
  catalog's recipes for the new bundles.
- `game-kit` and the earlier crates stay, and the catalog builds from them,
  until the new games take their place.
