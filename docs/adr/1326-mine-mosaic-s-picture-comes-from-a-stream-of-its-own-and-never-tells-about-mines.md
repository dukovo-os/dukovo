<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1326. Mine Mosaic's picture comes from a stream of its own and never tells about mines

- Status: Accepted
- Date: 2026-12-26

## Context

Every board of Mine Mosaic that is cleared turns out to be a picture, and the
open part of the board shows it faintly. A picture that depended on where the
mines lie, even through the order of random draws, would tell something about
closed tiles.

## Decision

- **A board's number gives two streams of random numbers.** The picture's is
  split off first; the mines' is what remains. Which picture a board has and
  how its small tiles are cut come from the first alone, before a mine is laid.
- **Only open tiles draw the picture.** A closed tile draws nothing of it.
- **Pictures not yet found come first**, so 24 wins find all 24.
- **A test lays boards with the same picture and other mines** and compares
  what is seen and drawn.

## Alternatives

- **One stream for both.** The number of draws that laying the mines takes
  would move the picture, and the picture would hint at the mines.
- **The picture chosen at the win.** The open board could not show it, and a
  day's board would not have the same picture for everybody.

## Consequences

- A change to how mines are laid leaves every board's picture as it was.
- The pictures already found change which one a new board gets, but not where
  its mines lie.
