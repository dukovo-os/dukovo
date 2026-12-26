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
  larger than that. It has a list of freed blocks and a count of those in
  use for each unit, and begins one only when all blocks of the others are
  handed out. `malloc` takes from the lowest unit that has a freed block,
  so that the others get the chance to empty.
- **A unit in which nothing is left is idle.** Once a quarter of a slab is
  idle, or half of the memory it has, its idle units give their memory
  back with `MADV_DONTNEED`, one call for each run of them. Their
  addresses stay the slab's. They are taken out of it meanwhile, so that
  no thread that allocates waits for the kernel.
- **The 32 slabs that came to that last keep their memory**, 8 MiB at
  most, whatever the size of their blocks. The next one has the one kept
  longest give its own back.

In the trial the same program had 43 MiB after the folder, 33 of them
from before it.

## Alternatives

- **Unmapping slabs that are empty.** Eight slabs are one mapping
  (`0093-slabs-from-one-mapping.patch`), so that a small program makes few
  system calls. And most of what is free is in slabs that are not empty.
- **One list of freed blocks for the slab**, as before, looked through for
  empty units once most blocks are free. The lock of the block's size is
  held meanwhile. In a trial that freed 64 MiB of 64-byte blocks in a
  random order each `free` took nine times as long, and another thread
  waited up to a tenth of a second. A list for each unit costs 256 bytes
  of each slab.
- **Giving memory back after a while**, as jemalloc and mimalloc do. It
  needs a clock read at `free`, and a thread or a timer for a program
  that is at rest, which is the one that should have given it back.
- **Giving it back at once.** A program that allocates and frees a
  megabyte over and over would take a page fault for each page each time:
  blocks of 4 KiB took ten times as long.
- **`malloc_trim` in the programs that need it.** Each would have to know
  when, and ports would not call it.

## Consequences

- A program that needed much once is small again afterwards. Of what it
  freed it keeps the idle pages of 32 slabs (8 MiB at most) and 16 MiB of
  large blocks (ADR 0810), less than a quarter of each other slab, the
  first page of each, and every page in which a block is still in use: 64
  MiB of which one block in each page stays are 64 MiB as before.
- A program that frees and allocates what 32 slabs hold over and over takes
  no page fault for it, as before. That is 8 MiB if few sizes fill them.
  One that uses more slabs takes a page fault for each page that went
  back, and one that frees in no order gives back most of them.
- A `malloc` and a `free` out of a thread's cache take the same path as
  before. Those that go through a slab take a twentieth to an eighth more
  instructions.
- A block that was freed may read as zeros instead of what it held. A
  program that reads one is as wrong as before, and may fail sooner.
- A block that is freed twice, past the thread's cache, which catches
  most, counts as two: its page can go back while another block in it is
  in use, which then reads as zeros. Before, the block was handed out
  twice. To find it, each page's list would have to be walked before it
  goes back, which made a `free` in a random order take two to three times
  as long.
