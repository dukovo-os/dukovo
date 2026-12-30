<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1422. Page tables count toward a memory limit, and mapped files do not

- Status: Accepted; amends [0060](0060-anonymous-memory-in-the-kernel.md)
- Date: 2026-12-29

## Context

A resource domain is charged for the pages of anonymous memory its programs
touch (ADR 0060). With shared mappings of files (ADR 1420) two more things
stand behind what a program maps: the pages of the file, and the page tables
that point at them.

## Decision

- **The pages of a mapped file are charged to no domain**, like the page cache
  they belong to. They can go at any time and come back from the file, so they
  are no hold on memory. A database that is larger than its container's limit
  can be mapped whole.
- **Page tables are charged to the space's domain**, for every kind of memory,
  4 KiB each. They are taken for as long as the addresses are mapped, and a
  mapping of a sparse file can need one for each 2 MiB that is touched, though
  nothing else of it stays in memory.
- **The next charge pays.** A space counts its tables. Whatever charges for a
  page also charges for the tables made since. A fault charges before it maps,
  so it leaves its own tables, three at most, to the next charge. What can make
  many at once, such as a fork or a mapping of frames, charges for them before
  it is done, and takes back what it did if there is no room. In this way the
  common fault pays with one comparison.
- **Empty tables go before a page is refused.** `munmap` leaves tables that map
  nothing in place, for the mapping that often follows. A domain without room
  first has the space free those.
- **The fault that finds no room fails as for a page:** the out-of-memory
  policy of the domain decides (ADR 0029).
- **Reclaim takes mapped pages last.** It drops clean pages that no program has
  mapped first. If those were not enough it goes through the caches again, and
  takes mapped pages that no CPU used since the last look, and only then any.
  Their entries go before they do. It passes over a cache that is locked and
  takes no memory, as before.

## Consequences

- `/processes/<n>/status` shows a process's page tables as `page_tables`, and
  Linux programs read them as `VmPTE`.
- A domain's use is a little higher than before for the same programs: 4 KiB
  for each 2 MiB of addresses in use, and some 16 KiB for each process.
- A limit that a program ran just under may be too small for it by that much.
- A container's own `/dev/shm` is charged to it as before (ADR 0490).
