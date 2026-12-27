<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1324. In Rubble Rebound a wall holds by what it touches, and what is cut loose falls

- Status: Accepted
- Date: 2026-12-26

## Context

The end of a game of bricks is a wait for the last one, and its levels are
patterns, not puzzles. A rule about what holds a wall up gives each level
something to find out, and takes a ball's work off its last bricks.

## Decision

- **A brick holds while a chain of bricks, edge to edge, joins it to the top
  edge, a side wall or iron.** Corners do not hold.
- **After each brick that breaks, what is not reached from those holds comes
  loose** and falls as one fall, 900 units a second squared. It touches no
  ball, does no harm and no longer counts for the level. Its bricks burst on the
  paddle or the ground.
- **A fall pays by its size**: 20 points a brick, 40 each from five bricks and
  60 each from ten. A brick hit pays 10. A capsule in a falling brick drops.
- **The last bricks come to the paddle.** With three or fewer left and nothing
  hit for 15 seconds, the next bounce is turned toward one, by 12 degrees at
  most. A ball that reaches neither the paddle nor a brick for 10 seconds is
  turned a little at each bounce until it does.
- **A wall with a fault can't be played**: bricks that are loose before the
  start, bricks no ball reaches, or no brick that breaks.

## Alternatives

- **Bricks that stay where they are.** The known game, with its known wait.
- **Physics for falling bricks**, piece by piece, hitting balls and each other.
  It costs much each step, a level could not be designed for it, and it would
  not be the same everywhere in whole numbers (ADR 1321).
- **Holds by corners too.** Nearly nothing would ever come loose.

## Consequences

- The fill covers 224 cells at most, so it costs little.
- A level is a small puzzle: cut the last hold. It can also be made easy that
  way, so levels are tried by a test's player.
