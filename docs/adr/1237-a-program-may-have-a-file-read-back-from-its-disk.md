<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1237. A program may have a file read back from its disk

- Status: Accepted
- Date: 2026-12-23

## Context

Whoever copies files to a stick may want to know that they are on it before
they erase the camera's card. A program that reads its copy back right away
learns nothing: the page cache still holds what it wrote, and a cheap stick
that kept only half of it says nothing. Linux has `posix_fadvise` with
`POSIX_FADV_DONTNEED` for this, which drops the pages after an `fsync`, and
`O_DIRECT`. Dukovo had neither, and the pages went only when memory ran
short.

## Decision

- **radix-file(2) has `forget`**: it writes the file out as `sync` does and
  then drops the pages the disk has. The next read comes from the disk.
- **It waits for whoever has the file's pages**, where the memory reclaimer
  passes a busy file over, so that a caller never checks what memory holds
  and takes it for what the disk has. A page written in the meantime stays,
  and so does every page of a file no disk has, as on tmpfs.
- **It needs the read right**, as Linux's call needs a file open for
  reading. It costs others who use the file no more than reads.
- **Btrfs, ext4, FAT, exFAT and NTFS have it.** On the read-only disc
  filesystems nobody writes a copy, and a filesystem a program serves is
  not cached by the kernel; there the call is `sync` alone.

## Alternatives

- **A flag of `open` that passes the page cache by.** Each read and write
  would have to come in whole blocks from aligned memory, and a file that
  another program has open would need both ways kept in step.
- **`fadvise` with all of Linux's advice.** Nothing else in it does
  something that Dukovo's page cache would act on.

## Consequences

- `sysapi::fs::forget_pages` is this call on Dukovo and `fsync` with
  `posix_fadvise` on Linux. "Check it after" in a file job reads each copy
  back through it.
- A stick's own controller may still answer from its memory. What is read
  back came over the cable, and that is as far as a computer can see.
