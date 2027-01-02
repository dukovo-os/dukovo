<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1280. A bundle has a label: the .dkv without its files, checked before a byte of them is fetched

- Status: Accepted; built in part: `dukovo pack` writes the label and the
  symbols, and `dkv` reads and checks a label. bundled does not fetch labels
  yet; the Store is to.

## Context

The Store is to show what an app asks for, how large it is and what it adds
before the person says yes, and to fetch no more than it needs. All of that
is in the signed bundle, but only once the whole `.dkv` is here. A crash
report of an app names addresses alone, and the lines that read them are not
in the program that is shipped.

## Decision

- **A label is a zip of `manifest.json`, `files.sha256`, `signature` and
  `layout`.** The first three are the bundle's own, so a label is checked as
  a bundle is. `layout` says for each file of the list its place, its packed
  length, its size, its packing in the `.dkv` and whether it can be run, so
  that a file can be fetched, checked and put in place by itself. What the
  question before an install needs of a file, such as the icon or the links
  of a key that took over, is fetched so before the rest.
- **The layout is not signed**, as a wrong one can only lead to bytes that
  do not have the listed SHA-256, or to a mode, which is not signed in a
  `.dkv` either. It is still held to what a `.dkv` can be:
  the files of the list and no other, each inside the `.dkv`, no two at one
  place, and no more bytes unpacked than a `.dkv` of that size may hold.
- **The symbols are a second file beside the `.dkv`**, `NAME.symbols`: the
  names of the functions, packed as ADR 1359 packs them, and the lines of
  the code, with the build ID by which a report names the program. The
  release build has its lines and its symbol table whatever the project says
  of them, and the program that is shipped is a copy without either
  (`rust-objcopy --strip-all`), with `--reproducible` too. The symbols are
  never in the `.dkv`.
- **Nothing of the lines is left in what is shipped**, as rustc writes some
  of their paths with `\` on Windows, and the same program has to be the
  same bytes there (ADR 1241). The linker makes the build ID of the lines
  too, so the copy is given one made of its own bytes. LLVM names a function
  that several parts of a crate came to share by a sum of the part it is
  from, lines included, and orders functions by their names: it is asked for
  the part's name instead, and the packed names leave it out.
- **The shipped program has the names of its functions packed**, in the
  section that the system's own programs have (ADR 1359), so that a crash is
  named, and known again, on any computer: a twentieth of the symbol table
  that every bundle had before. A project whose `[profile.release]` says
  `strip = true` or `"symbols"` ships none, as its maker asked.
- Both are the same bytes each time the same project is packed.

## Alternatives not taken

- **The fields of the label in the catalog's signed metadata.** The maker's
  signature covers them already, and the catalog would have to be believed
  for them.
- **The layout inside the signed list.** It would change the list's format,
  and so what every installed system checks.
- **The lines in the shipped program.** They are several times the size of
  the code of a small app, and everyone would fetch them for a report that
  one of them sends.

## Consequences

- A maker keeps the symbols of each version they hand out, or the catalog
  does; without them a report's frames show file and place.
- A toolchain without `rust-objcopy` cannot pack.
