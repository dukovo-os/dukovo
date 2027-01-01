<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1359. The system's programs hold the names of their functions packed

- Status: Accepted
- Date: 2026-12-27

## Context

A crash report names the functions a program was in, and a crash is known
again by the first three of them (ADR 0531). reportd(8) read the names in the
program's symbol table, which every program was built with for that alone.

The boot archive, which holds the whole system, had grown to 679 MiB. A machine
that starts from it, as the installer's stick does, has it in its memory, and an
installed system has it on its disk twice, once for each slot. 116 MiB of it
were the symbol tables of 148 programs: a quarter of the size of each large one.

A symbol table is made to be read in place. It has 24 bytes for each symbol,
and the name in full, though the names in a program are much alike; it also has
an entry for each table of exception handling and each constant, which no trace
asks for. The names of the functions alone, compressed, take a twentieth.

## Decision

- **`ob` takes the symbol table out of each program and library of the boot
  archive, and puts the names of its functions in the section
  `.dukovo.names`** (`tools/xtask/src/names.rs`), with llvm-objcopy, after they
  were built and checked. The files in the build folder keep their tables, so a
  debugger on the host reads them.
- **The format is the crate `function-names`**, which both `ob` and reportd
  use: each function's address, size and name, by address, in one zstd frame.
  It is read at zstd's default window and refused where it is damaged or larger
  than what reportd keeps of a file's names.
- **reportd reads this section where a file has it, and the symbol tables where
  not**: a developer's own program keeps what it was built with. `dukovo pack`
  packs the names of an app's program the same way (ADR 1280).
- **The crates of the programs are compiled as one unit each**
  (`codegen-units = 1`). A generic function that several units use is compiled
  in each, and so are the tables that unwind it. The Text editor's program
  loads 29.5 MiB so and 33.7 MiB before, Atlas's 35.3 and 41.3. Joining all
  crates of a program (`lto = "fat"`) saves 4% more and takes minutes for each
  of 80 programs, so it is not done.
  `systools` stays in 16 units: as one it takes eleven minutes alone, while the
  other CPUs have nothing left to do. So a computer with 4 CPUs builds the
  programs in 764 s, instead of 841 s before and 1074 s with `systools` as one
  unit, and the boot archive is 3 MiB larger for it.
- **The boot archive has a budget** (`ARCHIVE_BUDGET` in
  `tools/xtask/src/userspace.rs`): a release build whose archive is larger
  fails, and names the largest files. It takes 543 MiB with the names packed and
  the crates compiled so.
- **`std-test` keeps its table**, as it checks the backtraces of Rust's
  standard library.

## Consequences

- A backtrace that a program of the system prints itself, with
  `RUST_BACKTRACE=1`, has addresses without names. Services run without it, and
  reportd names a crash and the place of a panic as before.
- A change that adds to the archive meets its budget in the build, before a
  boot test's machine runs out of memory in words that name neither (ADR 0938).
- Each desktop program still holds DukUI whole, some 25 MiB of it.
