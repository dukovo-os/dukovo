<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1360. The system's programs share one library of DukUI

- Status: Accepted
- Date: 2026-12-27

## Context

Each program of the system that shows windows had DukUI in it whole, with the
crates it is made of and the standard library: some 25 MiB of a program. Atlas,
Settings, the desktop and the Text editor had it four times in the boot
archive, which has a budget (ADR 1359), and every app that joins them would
bring it once more. While they ran, each had pages of its own of the same code
in memory.

Rust has no stable binary interface: a library of Rust code serves the programs
that were built with it, by the same compiler. That is no hindrance for
programs that are built, sealed, updated and rolled back together.

## Decision

- **The crate `dukui-shared` is DukUI as a library**, a `dylib` that holds
  nothing of its own. The boot archive has it as
  `/system/libraries/libdukui_shared.so`.
- **Each program of the system that has DukUI loads it.** Such a program
  depends on the crate for Radix alone, names it in its `main.rs`, and is one
  of `PROGRAMS` in `tools/xtask/src/shared_dukui.rs`, by which `ob` gives Cargo
  the flags that link it. A test goes through the crates each program of the
  boot archive is made of, and fails for one that has DukUI and does not share
  it. On the host, tests and previews link DukUI as before.
- **The library calls itself without a search** (`-Bsymbolic`). Without that,
  the dynamic linker looked up some 12,500 names whenever a program started;
  now it looks up the 1,100 that the program itself calls. Its relocations are
  packed (`DT_RELR`), and all addresses are found at the start and read-only
  from then on (`-z now`).
- **The library has no build ID.** The linker makes that of all it writes,
  rustc's hash of the crate among it, which is another in each folder the tree
  is built in. The hash itself stays out of the boot archive, and two builds of
  one commit are the same bytes again (ADR 0535).
- **An app that is made with the SDK has DukUI in itself, as before.** The
  library is not among what the SDK links with, and no page of the SDK's names
  it: an app from outside runs on systems older and newer than the one it was
  made on, and the library only serves its own build.

## Consequences

- The boot archive takes 471 MiB, and 543 before. Atlas's program went from
  36.2 MiB to 8.4, Settings' from 35.1 to 7.2, the desktop's from 32.8 to 7.9
  and the Text editor's from 30.4 to 2.5; the library has 47.5. The next
  program costs what it has of its own.
- A start costs what it did: Atlas's takes 3% fewer instructions, the
  desktop's under 1% more.
- Atlas's own pages in memory grew by 3%, 0.7 MiB, and the desktop's by 4%,
  1 MiB: the library's tables of addresses are larger than what one program
  needs of them. The code is in
  memory once for all programs, where each had some 13 MiB of it for itself.
- A name in the library carries the hash of its crate and its compiler. A
  program beside another build's library stops at its start, at the name it
  misses, so `ob` checks each program against the library before it packs them.
  The library and the programs lie in the same sealed slot, so an
  update and a rollback change both or neither.
- The names of the library's functions are packed as a program's are, and
  reportd reads those of the file an address lies in: a crash in DukUI's code
  is named as before.
- These programs load a library when they start. Who a program is does not
  depend on its file (ADR 1098): authd starts a person's app with a clean
  environment, in a view that has none of their folders among those libraries
  are loaded from. A program that a person starts from a shell can be made to
  load another library by its environment, as any program that loads some, and
  is trusted with no more than the shell is.
- A program built by hand with Cargo, and not by `ob`, has DukUI in itself and
  runs as well.
- The target's description in the tree stays as it is. `ob` gives rustc a copy
  for these programs that lets a library of Rust code be made; in the tree's
  own it would make the standard library, and the crates of ports and of apps,
  into such libraries too.
