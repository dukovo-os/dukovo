<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1328. Card faces, pictures and figures are text files of shapes, drawn by us

- Status: Accepted
- Date: 2026-12-26

## Context

The games need a deck, 24 pictures under boards, 20 mazes, 20 constellations
and 24 walls. All of it has to be the project's own work, has to look sharp at
every size and scale, and has to be reviewable as a change.

## Decision

- **Content is text files of plain shapes or letters**, in each game's folder:
  the deck's four marks and its king, queen and jack in `deck.txt`, Mine
  Mosaic's pictures in `pictures/`, Meander's mazes in `mazes/`, Zenith
  Zappers' stages in `stages/` and Rubble Rebound's walls in `levels/`.
- **Each is built into the program**, and the reader that reads it names the
  line that is wrong, so the tests read every file.
- **Colors stand apart**, in `look.toml`, where the look is what changes.
- **Tests hold each kind to what it must keep to**, and draw the pictures, the
  deck, the stages and the walls into sheets to look at.
- **All of it is drawn for these games.** Nothing is taken from another game's
  drawings, names or levels.

## Alternatives

- **Pictures as image files.** Each size would need its own, they could not
  take the look's colors, and a change could not be read.
- **SVG.** A parser for a large format, for shapes that a few commands say.
- **A card font or a deck of somebody else's.** Its license and its looks
  would be theirs.

## Consequences

- A card's face is drawn once at the table's size and then placed as a sprite.
- Drawing well in lines of numbers is slow work, and is looked at on sheets.
