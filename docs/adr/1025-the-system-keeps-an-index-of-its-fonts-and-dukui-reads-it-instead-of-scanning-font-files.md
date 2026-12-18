<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1025. The system keeps an index of its fonts, and DukUI reads it instead of scanning font files

- Status: Accepted
- Date: 2026-12-18

## Context

Every DukUI app sets text, and text needs to know which faces exist:
which families, in which styles and weights, and which scripts each
face can draw, so that a Japanese name in a list of English ones is set
in a Japanese face. The faces are in files, and the answer is in each
file's tables. Opening every font file at every program start costs
time and memory the app does not need: the fonts for Chinese, Japanese
and Korean are 10 to 20 MB each, and a program that shows only English
needs none of their bytes.

The text engine's own scan of the system's fonts is not an option for
the same reason. It reads the files itself, and what it finds can differ
from what the system's fonts folder holds when a file is added or
removed behind its back.

## Decision

- **The system keeps one index of its fonts**, `/system/resources/fonts/index`,
  described in `dukovo-font-index`(5). It is a small versioned binary
  file with one entry for each face: family, style, weight, width, the
  ISO 15924 scripts the face's `cmap` covers, the file (relative to the
  fonts folder) and the face's number in that file, and whether it is
  monospaced.
- **The format is fixed and checked.** Every number is little-endian,
  the faces are sorted, each string is stored once, and a CRC-32 covers
  everything after the header. A reader refuses a file with another
  magic or version, a length that does not match its counts, a bad
  checksum, a string outside the strings, a font path that leaves the
  fonts folder, or faces out of order. It never panics on bytes it did
  not write. The same fonts always give the same bytes.
- **The writer is the `font-index` crate.** The image build writes the
  index after the font ports install (`noto-sans`, `jetbrains-mono`),
  from the files the boot archive holds and no others. Writing it again
  when a font bundle installs from the catalog waits for the catalog's
  first font bundle (docs/deferred.md). The crate depends on
  `read-fonts` alone and reads a face as fontique reads it, so the
  index and the text layout agree on what a face is.
- **DukUI reads the index.** `dukui-text` reads it at a program's
  start and registers its faces with fontique, whose own scan of the
  system's fonts is off. A face's file is read into the program's memory
  the first time text needs the face, and a file that cannot be read is
  skipped from then on. Fallback is chosen by script and language from
  the index's entries. An index that is missing, damaged or of a newer
  version gives way to the `font-index` crate's own scan of the fonts
  folder, and the program's log says why in one line; a scan that fails
  too leaves the program no fonts, and the line says so.
- **Fonts stay read into each program's memory**, counted in its
  budget, until `sysapi` offers read-only shared mappings; then every
  app shares one copy.

## Alternatives

- **Scanning the fonts folder at each start.** Needs no index and is
  never out of date, and opens every file every time.
- **The text engine's system scan.** Does the same, and a different
  program may see different fonts.
- **A text file or a database.** A text index is parsed at every start
  and needs its own checks for malformed input; the binary form is
  read with bounds checks and no allocation beyond its strings.
- **An index per app.** Each app would carry a copy of what the system
  already knows.

## Consequences

- A face installed after the index was written is missing from it until
  the index is written again. When text shows in the wrong font, list
  the index and compare it with the fonts folder.
- An index of a newer version is refused with a message that names the
  version, so a program never half-reads a format it does not know. The
  program then scans the fonts folder, starting slower but with text.
- A font file that is damaged fails the image build, not the person's
  first window.
- App-bundled fonts do not go through the index: an app registers its
  own bytes with `Fonts::add`.
