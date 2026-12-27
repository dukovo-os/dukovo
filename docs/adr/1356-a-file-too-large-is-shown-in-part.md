<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1356. A file too large is shown in part

- Status: Accepted
- Date: 2026-12-27

## Context

Somebody opens a log of 3 GB. An editor that reads it all takes the computer's
memory. One that refuses sends the person to a terminal.

## Decision

- **Up to 20 MB** a text has everything.
- **Up to 200 MB** it can be written in, searched and saved. Colors, folds and checks by
  themselves are off, and the foot says how to have them anyway.
- **Beyond that, or beyond a quarter of the free memory,** the window asks which part is wanted
  before it reads any: the last 20 MB, the first 20 MB, or all of it. It says how
  much memory all of it takes and how much there is.
- **A part is only read.** It is never saved over the file it is a part of. It can be saved
  as another file.
- **The end of a file can be followed**, as a log grows, and only what was added is read. It
  holds still while the person looks elsewhere, and counts what came.

## Consequences

- The last part begins at a whole line, and its lines have no numbers, since counting
  them would take reading the rest.
