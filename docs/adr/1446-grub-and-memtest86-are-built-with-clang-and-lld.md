<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1446. GRUB and memtest86+ are built with Clang and LLD

- Status: Accepted
- Date: 2027-01-01

## Context

`ob` builds GRUB 2.12, which starts Dukovo under a BIOS, and memtest86+,
which tests a computer's memory from the boot menu, each from its pinned
source. Both were built with the machine's GCC and GNU binutils, and
were the only things built with them: all else for Dukovo is built with
Clang and LLD (ADR 0069). GCC is not ported to Dukovo, so there they could
not be built at all.

## Decision

- **Both are built with the Clang and LLD that build the ports**, on Linux
  and on Dukovo alike, and `ob` no longer asks for GCC for them.
- **GRUB needs no patch.** It is linked with `-static`: without it, LLD
  adds the name of a loader to GRUB's images, in the middle of what GRUB
  takes for its own code, and it stops after `GRUB loading`. And LLD is
  told that the image begins at address 0: since version 21 it refuses
  code below the base it takes otherwise, 4 MiB, where GRUB's is.
- **memtest86+ has one patch** (`tools/xtask/memtest/`): its linker script
  keeps the symbol tables that LLD wants, an attribute is written as Clang
  reads it, and the section of relocations says that it is loaded.
- **What was built is kept under the compiler's identity too**, so
  another Clang builds both again.

## Alternatives

- **Porting GCC and GNU binutils.** A second compiler for two programs,
  and more than an hour to build.
- **Taking both as built on Linux.** Then a part of Dukovo could not be
  built on Dukovo, and nobody could check it there.
- **Dukovo's own boot manager under a BIOS too.** It is written for UEFI
  (ADR 0960); a BIOS loader of our own is more than GRUB's build costs.

## Consequences

- The machine code of both differs from before. Both were started in QEMU,
  GRUB from a disk and as an EFI program, and the boot tests start them.
- GRUB's own tools are built for the build machine with the same Clang.
- A new release of either has to be tried with Clang, which their projects
  do not build it with each day.
