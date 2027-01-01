<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1327. "Why?" speaks only after a loss, from the rule that found it

- Status: Accepted
- Date: 2026-12-26

## Context

A person who loses a board of mines often can't say whether it was their
mistake or luck. A game can tell them. A hint while the board is played would
be another game.

## Decision

- **Only after a loss.** While a board is played there are no hints.
- **It looks at the board as it stood before the press that lost**, from the
  numbers that were open then, never from where the mines lie. A press that
  hits a mine opens nothing, so that board is still there.
- **The reason is the rule that found it**: one number, two, three, the count
  of the mines left, or every way the mines can lie. The shortest is told, in
  four steps at most, with the numbers ringed and the tiles marked.
- **First that the tile pressed could have been known as a mine**, if so; then
  a safe tile that was certain.
- **If nothing was certain it says that it was bad luck**, how likely the
  chosen tile was a mine, and the best that was on the board.
- **If the search did not finish it says so**, and does not claim that nothing
  was certain.
- **A board that is never a guess is one that these rules clear** from the first
  press, without trying every way, so that a reason can always be told.

## Alternatives

- **Hints while playing.** The approved game has none, and a result would no
  longer say what a person can do.
- **Only the likelihood of each tile.** A number does not teach how to see it.
- **Reasons from the laid mines.** It would explain with what nobody could
  know.

## Consequences

- The words are made from the steps, so a new rule needs its words.
- On a large board with many linked tiles the answer can be "too tangled to
  say".
- "Go on anyway" after it marks the mine and plays on; the win gives the picture
  but no time.
