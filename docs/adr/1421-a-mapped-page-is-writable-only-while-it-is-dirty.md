<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1421. A mapped page is writable only while it is dirty

- Status: Accepted
- Date: 2026-12-29

## Context

With the cache's pages in programs' hands (ADR 1420), a page can change at
any moment, without a call. Three things depend on the kernel knowing.

- **Room.** A `write` takes room on the disk before it changes a page, and
  fails with ENOSPC. A store has no way to fail, and a page that changed
  without room is data that cannot be kept.
- **Checksums.** Btrfs computes a checksum of a page, or compresses it, and
  then writes it. If the page changes in between, the disk holds bytes that do
  not match their checksum, and the next read of them fails.
- **What is still to be written.** `fsync`, the limit of unwritten pages (ADR
  0547) and reclaim go by the pages that are marked dirty.

## Decision

- **The first store to a clean page faults.** The entry of a clean page never
  allows writing, whatever the program asked for. The fault does what a
  `write` does first: it checks that the filesystem may be written, holds the
  program back when too much is unwritten, sets the file's modification time
  and takes away its privileges where a `write` would, and takes room. Only
  then is the page marked dirty and given write access. Later stores cost
  nothing.
- **A store that cannot be kept is SIGBUS**, with the page as it was: the disk
  or a quota is full, or the filesystem has become read-only. A copy by the
  kernel into such memory gives EFAULT or a short count.
- **A page that is being written to the disk cannot change.** Write-back takes
  write access from every entry of the run, waits until no CPU has the old one,
  and only then reads the bytes, for a checksum, for compression or for the
  disk. A store meanwhile waits in its fault until the write has ended.
- **Bytes past the end of the file** in its last page may be written by a
  program, as the hardware protects whole pages. They are zeroed when the page
  is written back, and before the file grows over them, so they reach neither
  the disk nor a reader.
- **`msync` with MS_SYNC is `fsync`** of each file mapped shared in the range.
  It goes over the whole range, and says ENOMEM at the end if a part was not
  mapped. MS_ASYNC and MS_INVALIDATE have nothing to do, as on Linux: the
  writeback thread writes within five seconds anyway, and there is one copy of
  a page. Programs reach it as `sync` of radix-address-space(2).
- **A page that could not be written stays dirty.** Every `fsync` and `msync`
  says so until it could, where Linux says it once.
- **A file without a name is written back like any other**, for as long as a
  program has it open or mapped, so that its pages can be dropped when memory
  is short.

## Not done

- **Letting go of the cache between the runs of a write-back.** A first store
  to a clean page of a file waits while the file's dirty pages are written, as
  `read` and `write` of it do. Linux holds up only the pages of the run. What a
  power failure may leave of a growing file rests on the lock being held, so it
  is a change of its own, for when a measurement asks for it.
- **Room for holes on ext4 and FAT.** A store into a hole takes none there, as
  a `write` does not, so a full disk shows at the `msync`.

## Consequences

- A page that is stored to again and again costs a fault for each time it is
  written back, every five seconds at most, or after each `msync`.
- After `msync` returned 0 the stores before it survive a power failure. There
  is no order between pages without it, as on Linux: a database that maps its
  data to write it needs a log, as SQLite and LMDB have.
- A snapshot, and the image that `btrfs send` reads, never hold half of a
  store's page from before and half from after.
