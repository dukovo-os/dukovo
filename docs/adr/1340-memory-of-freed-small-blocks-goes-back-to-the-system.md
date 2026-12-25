<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1340. Memory of freed small blocks goes back to the system

- Status: Accepted
- Date: 2026-12-25

## Context

The file manager with a folder of 100,000 files open takes 79 MiB of
memory of its own, and 121 MiB once they are in order by date. After it
left the folder it still had 97 MiB, though it used 22.

The C library's allocator (frigg's slab pool) takes small blocks from
slabs of 256 KiB, each for blocks of one size. A slab never went back to
the system, nor did any of its memory, so a program kept the most that it
ever needed. That holds for every program on the system, and most of all
for those that run as long as the person is signed in.

Giving back a slab once it is empty is not enough. In a trial with the
file manager on Linux, where 25 MiB were in use after the folder, that
left 76 MiB of 136. Of 300 slabs for blocks of 256 bytes, 145 were held
by 45 blocks each that the program still used, and nine tenths of their
pages had nothing in them.

## Decision

A slab gives back the pages in which nothing is left
(`ports/mlibc/patches/0161-freed-small-blocks-give-their-memory-back.patch`).

- **A slab is used by units**: a page, or one block where blocks are
  larger than that. It knows which of its units have memory, and begins
  one only when all blocks of the others are handed out.
- **A slab is sparse once three quarters of the blocks that its memory
  has room for are free.** It then looks through its freed blocks, drops
  those of every unit in which none is in use, and gives the memory of
  these units back with `MADV_DONTNEED`. Their addresses stay the
  slab's. It looks again when half of the blocks left are freed.
- **The 32 slabs that became sparse last keep their memory**, 8 MiB at
  most, whatever the size of their blocks. The next one that becomes
  sparse has the one kept longest give its own back, unless that is in
  full use again.
- **A slab with less than 64 KiB is left alone.**

In the trial the same program had 51 MiB after the folder, 33 of them
from before it.

## Alternatives

- **Unmapping slabs that are empty.** Eight slabs are one mapping
  (`0093-slabs-from-one-mapping.patch`), so that a small program makes few
  system calls. And most of what is free is in slabs that are not empty.
- **A list of freed blocks for each page**, as mimalloc has. No walk
  through the freed blocks would be needed, but `malloc` would have to
  find a page with room each time that one is used up, and a slab's frame
  would be ten times as large. The walk is paid for by at least as many
  frees.
- **Giving memory back after a while**, as jemalloc and mimalloc do. It
  needs a clock read at `free`, and a thread or a timer for a program
  that is at rest, which is the one that should have given it back.
- **Giving it back at once.** A program that allocates and frees a
  megabyte over and over would take a page fault for each page each time:
  blocks of 4 KiB took ten times as long.
- **`malloc_trim` in the programs that need it.** Each would have to know
  when, and ports would not call it.

## Consequences

- A program that needed much once is small again afterwards, but for 8
  MiB of small blocks and 16 MiB of large ones (ADR 0810) at most.
- `malloc` and `free` take as long as before for a program that frees and
  allocates up to 8 MiB over and over. One that does so with more takes a
  page fault for each page of the rest, as it does with glibc.
- A block that was freed may read as zeros instead of what it held. A
  program that reads one is as wrong as before, and may fail sooner.
- A block that is freed twice can be noticed when its slab is looked
  through, and ends the program then.
