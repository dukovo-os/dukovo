<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0951. Zenith Zappers, Mine Mosaic and Suit Yourself join the stopgap games

- Status: Superseded by [1320](1320-the-five-games-are-projects-outside-the-workspace-built-with-the-released-sdk-alone.md); its folders were named by the app's name since [0930](0930-an-app-s-folders-are-named-by-the-last-part-of-its-id-bound-to-it-for-good-on-the-machine.md)
- Date: 2026-12-02

## Context

ADR 0950 made Meander and Rubble Rebound catalog bundles on `game-kit`,
until the UI kit of release 1.5. Three more games fill out what the
desktop has to play: a shooter, a mine-finding puzzle and a set of
solitaires. Each needs what the first two have, and two of them need
something more: a mine board that can be cleared without guessing, and
a solitaire deal that can be won.

## Decision

- **They are made as ADR 0950's games are.** Each is a bundle of the
  catalog built from the tree, `ports/zappers`, `ports/mosaic` and
  `ports/suits` with crates of the same names, with the `display`
  permission alone, its own folder in `~/app-data`, and a manual page
  in section 6. Each is written on `game-kit`, keeps its rules apart
  from its drawing, follows the desktop's scheme, tells the screen
  reader what happens, and pauses when the person is not there. All
  three are written again on the UI kit after release 1.5.
- **`game-kit` grows only by what they need:** the right and middle
  buttons, more keys by place, sines and cosines in whole numbers
  shared with Rubble Rebound, and `Window::resize`, which sizes the
  window to the game unless the window server gave it a size of its
  own.
- **Zenith Zappers runs as Rubble Rebound does:** 240 steps a second in
  whole numbers, so that a seed replays a game at any screen rate. A
  drone or a shot hits the ship only on its core, around the cockpit,
  so that a shot that seems to pass by the ship never takes a life.
- **A No-guess board of Mine Mosaic is proven before it is shown.** A
  solver that knows only what the player can see plays the board from
  the first uncover; while it is stuck, a mine moves out of its way,
  and a board it cannot clear is laid again. Every claim the solver
  makes holds in every layout that agrees with what is showing, so a
  No-guess board never needs a guess. Classic boards are laid at
  random, with the first uncover always opening a region.
- **Suit Yourself plays five games through one set of rules:** Klondike,
  Spider, FreeCell, TriPeaks and Pyramid, each with undo and redo of every move. A
  search over the whole deal proves a Klondike deal winnable before it
  is dealt, on a thread of its own, and gives every game's hints.
  FreeCell's deals are numbered. A game under way is saved as its deal
  and its moves, and played again through the rules when the game
  starts, so it comes back exactly.

## Alternatives

- **No-guess boards by laying mines until one happens to be solvable.**
  Large boards then take many tries; moving a mine where the solver is
  stuck finds one in a few.
- **Winnable deals by dealing backward from a won table.** Every deal
  would be winnable, but not every winnable deal could come, so the
  deals would differ from a shuffled deck's.

## Consequences

- The catalog has five games, all sandboxed bundles with only the
  `display` permission, on one `game-kit`. The three new ones are
  checked by the boot test `desktop-more-games`.
- Making a No-guess board or a winnable deal costs time that the
  solvers bound: a board or deal the search cannot settle within its
  budget is made again.
- Nothing is promised past 1.5, as in ADR 0950.
