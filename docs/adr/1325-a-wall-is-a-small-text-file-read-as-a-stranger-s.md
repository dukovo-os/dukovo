<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1325. A wall is a small text file, read as a stranger's

- Status: Accepted
- Date: 2026-12-26

## Context

People build walls for Rubble Rebound and hand them on. A file from somebody
else is opened by the game, so its reader is a way in. The journey's 24 walls
need a form too.

## Decision

- **A `.rubble` file is text**: `rubble 1`, a line with the name, a line with
  the place, an empty line, then up to 14 rows of 16 cells. A letter is a
  material (`c`, `s`, `t`, `m`, `g`, `i`) and a dot is no brick.
- **One reader for all walls**, the journey's in `levels/` among them.
- **Limits before content.** A file over 8 KiB is not read. A name is at most 40
  letters, with no control character and no mark that turns the direction of
  the text round it. What the reader does not know is refused with its line,
  and nothing larger than a wall is ever kept.
- **The reader is fuzzed** (`rubble-wall`), so it names nothing else of the
  game.
- **A wall is kept in a game under way as the text of its file.**

## Alternatives

- **JSON or TOML with a parser from a crate.** A wall is a grid, which a person
  can read and draw in an editor as rows of letters. A general parser takes
  far more than that.
- **A binary form.** Nobody could read or mend it.
- **To trust files that the game itself wrote.** A kept file can be edited, and
  nothing says who wrote one.

## Consequences

- A wall can be written by hand and looked at in a diff.
- A new material or size is a new version of the first line.
- DukUI has no public function that makes a stranger's name safe to show, so
  the reader has its own list of marks.
