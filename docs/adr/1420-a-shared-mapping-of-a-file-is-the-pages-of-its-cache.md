<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1420. A shared mapping of a file is the pages of its cache

- Status: Accepted; amends [0060](0060-anonymous-memory-in-the-kernel.md), [0110](0110-shared-mappings-keep-their-pages.md), [0490](0490-shared-memory-is-a-filesystem-that-keeps-system-v-ipc-too.md) and [0511](0511-sqlite-is-a-library-dukovo-s-programs-link-and-its-shell-a-bundle.md)
- Date: 2026-12-29

## Context

A mapping of a file gave the process a copy of its pages (ADR 0060). For a
program or a library that is right. For a file that programs share and
write it is not, so a writable shared mapping failed with ENODEV, outside
`/dev/shm` (ADR 0490).

Databases need it. SQLite keeps the index of its write-ahead log in a file
that every connection maps shared, and any program that opened such a
database got "disk I/O error": `rpm` and `dnf` in a Fedora container among
them, and Python's `dbm`. LMDB, and the linker of Go, map their files the
same way. A read-only shared mapping worked, but showed the file as it was
when each page was first touched.

## Decision

- **There is one copy of a page.** A shared mapping's page table entries
  point at the frames of the file's page cache, which `read`, `write` and
  every other shared mapping use. Nothing is ever made the same again, so
  nothing can be out of date.
- **The cache decides.** It keeps a list of the file's windows, the runs of
  addresses that show it. An entry is made, loses write access or goes only
  while the cache is locked, and that lock settles every race between a
  fault, a write-back, a cut of the file and reclaim.
- **The entries are not counted.** A page leaves the cache only after every
  window has taken its entry away and no CPU can use one. A count would have
  to be right on each path that ends a mapping, and a mistake would hand a
  frame to another program while the first still writes it. The walk of the
  windows is spared a page that no program mapped, and the list is kept in the
  order of the file, in groups that know how far they reach, so that a walk
  passes over the windows of other pages.
- **A window belongs to one run of addresses in one space.** The pieces that
  `munmap` and `mprotect` make of a region share its window. A fork's child
  and a moved mapping get one of their own, and fault their pages in.
- **A fault holds no lock of the space while it waits for the disk.** It
  looks the region up, has the cache read the page, and looks again. After
  eight rounds in which the page went before it was mapped, it waits with
  the regions locked, so that it ends.
- **Reads map around the page** they touch, up to 16 pages that are in
  memory (ADR 0799).
- **Futexes in a mapped file** are named by the file's cache and the place in
  it, so a process-shared mutex works between any mappings of the file.
- **What a program may do** is what its descriptor allows. A mapping may be
  written if the file was opened to write, and `mprotect` never adds that.
  Such a mapping counts among those that may write the file, so it is not run
  as a program with shared pages meanwhile (ADR 0658).
- **A filesystem says that it takes part**, for each file, by giving its page
  cache (`Node::map_file`). Btrfs, ext4, FAT, exFAT, NTFS and tmpfs do, and
  ISO 9660 and UDF for reading. One that a program serves over FUSE has no
  pages in the kernel: a mapping of its files that may be written still fails
  with ENODEV, and a read-only one is a copy.

## Checked by

The TLA+ model `kernel/fs/vfs/tla/Mapped.tla` has programs that store at any
moment, faults, write-back, cuts and reclaim, on two CPUs with translation
caches. It checks that no program uses a frame that the cache has let go of,
that no byte changes while the disk reads it, and that no store is lost. Each
rule above, left out, is a mutant that it finds.

## Consequences

- SQLite's WAL works between processes, native and in a container.
- A read-only shared mapping costs no memory of its own. Its reader sees
  later writes, as on Linux.
- A store into a file that another program cuts short ends in SIGBUS, as on
  Linux.
- `msync` has work to do ([1421](1421-a-mapped-page-is-writable-only-while-it-is-dirty.md)).
- Raw transfers do not lend the pages of a mapped file to a device: the
  kernel copies, as for any memory that is not the program's own.
