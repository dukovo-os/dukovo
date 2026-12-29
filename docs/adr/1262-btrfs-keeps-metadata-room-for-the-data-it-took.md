<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1262. Btrfs keeps metadata room for the data it took

- Status: Accepted; and room in block groups that are there since [1343](1343-a-write-takes-room-in-block-groups-that-are-there.md)
- Date: 2026-12-24

## Context

ADR 0131 has a `write` fail when data has no room for it, so that a sync
never does. It counted only the bytes. Writing them back also takes
metadata: an extent item, a file extent item and a checksum for each
extent. Two things could take that room after the `write` was answered.

- **Small files.** Each change started when metadata had room for itself
  and the commit after it, so making empty files used all but that. The
  write-back of a page needs as much as such a change does, and found less.
- **Chunks.** The unallocated bytes of the device count as room for data.
  A metadata chunk made for small files took them.

The `atlas-small` boot test makes 140,000 files on a disk of 512 MiB. The
last ones were refused as they should be, and then the logs and the state
files that services had written moments before could not be written back:
"no space left on the filesystem; changes stay in memory". They would have
been lost with the power.

Linux reserves metadata for each dirty extent as it is made
(`btrfs_delalloc_reserve_metadata`), the most it could take, and when that
runs short it writes dirty pages back to learn what they really take.

## Decision

- **A `write` also takes room for its items**: an eighth of its bytes. A
  page that is an extent of its own takes 160 bytes, and twice that in
  leaves that have just split, which is a thirteenth. It fails with
  `NoSpace` when metadata's block groups have no room for that.
- **Three kinds of change need three amounts.** Freeing needs the commit's
  paths, as before. Writing back needs a change's beside them, as every
  change did. Any other change needs a change's more, and the eighth of
  the data that waits. So whatever it takes, the write-back of what was
  accepted before has its room.
- **What is promised gets its chunks first.** Before a metadata chunk is
  made, data gets the chunks that the waiting bytes will need.
- **What waits makes way.** The eighth is far more than large files take,
  and should not have a call refused that would fit. Each call that changes
  something looks, before it takes any lock, whether the data that waits is
  more than half of what may. If it is, metadata gets a chunk ahead when the
  device has room for one, and else what waits is written back.

Mixed block groups keep a 32nd of the data's room for its items, as before.

## Consequences

- A full filesystem fails the call that finds it full, and what it took
  before is on the disk after a sync, whatever filled it.
- With 16 KiB nodes a change needs 6 MiB of metadata free, where it needed
  4 MiB.
- Where metadata has 16 MiB more than that, 128 MiB of data may wait, which
  is more than has the writeback thread commit early. Writers wait for a
  write-back of their own only when metadata is nearly full and the device
  has no bytes left for a chunk.

## Alternatives

- **Counting each extent**, as Linux does. The page cache takes room a page
  at a time and gives it back the same way; which pages end up in one
  extent is known only at the write-back.
- **Writing back when a change finds no room.** The change's caller may
  hold locks that the write-back takes.
