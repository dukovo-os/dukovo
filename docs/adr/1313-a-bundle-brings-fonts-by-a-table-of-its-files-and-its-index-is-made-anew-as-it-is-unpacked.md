<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1313. A bundle brings fonts by a table of its files, and its index is made anew as it is unpacked

- Status: Accepted
- Date: 2026-12-28

## Context

The image has fonts for Latin, Greek and Cyrillic. Fonts for all other scripts
take some 90 MB, which a server has no use for, so they come as bundles that are
installed beside the image: one for the living scripts, one for Chinese,
Japanese and Korean, and whatever others make.

Every program that shows text reads such a bundle: apps in their sandboxes, and
also the window server, the lock screen and the terminal, which are in none. A
font is a program's input like a picture from the web. One that is wrong is
wrong everywhere at once, and an index that lies about it sends each program to
open what the index names (ADR 1025).

## Decision

- **A table, and no kind of its own.** `bundle.toml` has the kind `files` for a
  bundle without a program. Such a bundle says `[fonts]` with its `folder`, and
  the manifest gets `entries.fonts`, beside what other bundles add to the
  desktop.
- **It holds nothing else.** No program, command, service, permission, data,
  interface or action, no other folder, and no file marked as a program. What
  every program reads is the last place for something that runs, and whoever
  installs it has one question to answer. In the folder are `.ttf`, `.otf` and
  `.ttc` files, licenses as `.txt`, and the index.
- **There are bounds**, in one place (`font_index::gather`): 2,048 files, 64 MiB
  for one and 512 MiB for all, 128 faces in a file and 4,096 in all. A face has
  the tables that text is measured and drawn by, a character map, and a family
  whose name a list can show.
- **Every glyph is gone through once, there** (`font_index::gather::glyphs`). A glyph is
  made of others and those of others: a font of a few kilobytes can hold a
  letter of ten thousand million points, or one as large as a wall, and the
  code that draws bounds how deep that goes and not how much it is. So a glyph has at
  most 65,535 points with all it is made of, 16 deep, within 64 ems of its origin, and a
  color glyph at most 16,384 paints. All outlines of a file are read in two
  minutes at the most.
- **No bundle's font takes the image's words.** Programs go by the names in a font's
  file, which may be several: one name for the index and "Noto Sans" in another
  language, or as another face of a collection. DukUI uses no file whose faces are not
  all of the families listed. The window server, the sign-in screens and the
  terminal give a bundle's faces no name at all, and take a letter from them
  that no font of the image has.
- **Signing writes the index**, so `dukovo pack`, `bundle sign` and the build of
  the catalog all do. What stands in the project under that name is not used.
- **Unpacking makes it anew.** The confined unpacker (ADR 0222) holds the
  archive, the new folder and a pipe, and nothing else. It reads each font from
  the bytes it unpacks and makes the index of them, and the bundle's has to be
  the same bytes. bundled, which has rights, opens no font: it holds the names,
  sizes and modes of the unpacked files to the same rules and each file to the
  signed list.
- **It is installed for everyone**, by an administrator. A person's own fonts
  wait for the fonts service of Phase 27, which has fonts from anywhere written
  anew by a process without rights (ADR 1306).
- **What is wrong is said by its file and with what to do**, in `dukovo check`
  as well as at an install, by the same code (`dkv::fonts`).

## Alternatives

- **A kind `fonts` in `bundle.toml`.** A fifth word for what the kind `files`
  and three lines say, and each place that asks for the kind would ask for two.
  Nothing that bundled, the Store or a developer needs is missing without it:
  all of them read `entries.fonts`.
- **bundled writes the index itself at the install.** The bundle's folder is
  sealed as it was signed, so the index would lie elsewhere and be cleaned up
  with it, and nobody could tell a wrong one from a right one afterwards.
- **A process of its own that checks the fonts.** It would hold just what the
  unpacker holds, and read again what that one has in its hands.
- **Trust in the signature.** It says who made the bundle, and not that the maker
  took care. A font is data that others drew and the maker packed.
- **An app that brings its fonts for all, beside its program.** Fonts that go
  with an app when it is removed are no fonts to write a document in.

## Consequences

- Unpacking a bundle of fonts takes the memory of its biggest font file, as
  each is held whole while it is read.
- The sign-in, lock and secure screens show a person's name in a bundle's
  letters. sessiond draws them itself, in the process that is typed passwords, as
  the account `session`: no root, and no file of a person. It reads a bundle's
  font when a name or a prompt first needs it, after the unpacker has read
  the same bytes. What reads it is written in Rust, so the harm to expect of a bad
  font is that sessiond ends or hangs, and nobody can sign in. Three things are
  against that: the check of each glyph as the font is installed; sessiond lets
  go of all bundles' fonts when drawing with them fails or a letter is too large,
  and writes in the image's; and a file says that such a drawing is
  begun, so a sessiond that finds it there after two that did not finish starts
  without those fonts (sessiond(8)). A name may then show boxes, and its person signs in.
  windowd does the same for titles.
- windowd, the terminal and sessiond hold no more than 96 MiB of bundles'
  fonts each, whatever scripts an app's title is in.
- What the index says of the same font may change only with the index's
  version, as when a script is added to those it knows: a bundle that was
  packed before would be refused as lying. The version changes then, and the
  refusal says so. The bundle has to be packed again.
- A variable font is listed as the one face that it is without its axes. A
  bundle brings a file for each weight.
- Bitmap fonts and fonts whose letters are SVG pictures are refused, since
  nothing here draws them.
