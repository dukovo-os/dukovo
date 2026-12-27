<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1329. A game under way is kept as state and seed, and "with help" can't be taken off

- Status: Accepted
- Date: 2026-12-26

## Context

A game has to come back as it was left, after closing, signing out, an update
or a crash. Some people want a game made easier, and best lists should still
say what a person did alone.

## Decision

- **The game under way is a stored file** (`under-way.toml`, ADR 1094), written
  whole and with a version. Meander and Mine Mosaic keep the game's state, its
  seed or number with it; Suit Yourself keeps each game as its deal and moves,
  one of each of the five solitaires. A game for two is not kept.
- **It is written as the game goes on**: after each move or press, and in
  Meander every ten seconds of play and at the loop's last frame.
- **One place at a time** has an app's files. Meander's window and its terminal
  take turns by a lock.
- **What is read is checked.** A game that the rules could not have made is not
  taken up, and a damaged file is set aside under a name that says so.
- **One mark, "played with help"**, for help with playing, a way out that the
  solver offered and a move of an AI client. It stays with the game, goes to the
  result, and keeps it out of best scores, times and counts of wins. Nothing
  takes it off. A client can't say of itself that it is a person: the mark
  follows from where a command came from.
- **A new game over one under way asks** when more than a minute would be lost.

## Alternatives

- **The seed and every input**, for the action games. A long game would be
  replayed at each start, and a change of the rules would give another game.
- **Saving by hand**, or several slots. Something to think of, for no gain in
  these games.
- **A mark that goes when help is switched off.** Help for the hard part and
  none for the rest would then count.

## Consequences

- A file of a newer version of a game is left as it is.
- A change to a game's state needs a new version of its file and a way from the
  old one.
