<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1343. A write takes room in block groups that are there

- Status: Accepted; amends [0131](0131-btrfs-makes-chunks-as-it-fills-and-reserves-room-before-a-change.md) and [1262](1262-btrfs-keeps-metadata-room-for-the-data-it-took.md); a mirrored chunk may have a copy on a missing disk since [1344](1344-a-mirrored-chunk-may-take-its-place-on-a-missing-disk.md)
- Date: 2026-12-28

## Context

ADR 0131 has a `write` take its room before its pages become dirty, so that
a sync finds it. The room was data's free bytes and the bytes that new data
chunks could hold, reckoned from the unallocated bytes of each disk. The
chunks themselves were made when the data was written back.

A reckoning is not a chunk. Stripes come in units of 64 KiB and are at least
1 MiB long, so the last unallocated bytes of a disk may fit none. With several
disks, chunks need their copies on distinct disks, and the last ones may leave
a disk with room that no other disk has the second copy for.

So a volume filled to its end could accept its last writes, up to 1 MiB of
them on one disk, and then find no place to put them. Every sync and `fsync`
failed with `NoSpace` until something was removed, and what was accepted last
was in memory only. What was synced before stayed whole.

Four other ways led there:

- Two compressed chunks go to the disk in one request, and so into one free
  range. When a nearly full disk had none so long, the write-back failed,
  though the free bytes were enough in pieces.
- A balance, a conversion and the removal of a disk move data to other
  chunks and close the ones they empty, without a look at the data that waits.
- Where data and metadata share block groups (`mkfs.btrfs --mixed`), small
  files took the room of data that waits: the eighth ADR 1262 keeps is for its
  items, and there it needs its own bytes from the same groups.
- With several disks, a chunk could go on one that failed after the disks'
  free ranges were first read, or that was missing and could not be removed.

Linux reckons only for `df`. A write that finds no free bytes in the block
groups there are makes a chunk at once, and fails with `ENOSPC` if it cannot
(`btrfs_alloc_data_chunk_ondemand`).

## Decision

- **A write takes room only in block groups that are there**: their free
  bytes, and those free once the commit is durable. When the data that waits
  goes past them, the write that asks has data chunks made, in memory, as
  metadata's already are (ADR 1262), and fails with `NoSpace` if there is no
  place for one. What waits is counted when that write's turn comes, as a
  sync may have written some of it back since it asked.
- **Compressed chunks that find no free range are written as they are**, in
  pieces as small as a page. They took their room uncompressed.
- **A balance takes room beside the data that waits**, for each extent before
  it copies it, and when it closes a block group, of metadata too. Without it
  the group opens again before anything else runs, the chunks made that hold
  nothing are taken out, and the call fails with `NoSpace`. A write that comes
  meanwhile sees what is left.
- **In shared block groups a change leaves the data that waits its bytes**
  and a 32nd of them for its items. As with ADR 1262, what waits is written
  back first when that would have the change refused.
- **The last data chunk does not go without another.** One is made before a
  balance or the removal of a disk moves it. A volume without any, as an older
  version could leave it, gets a single one at its next write.
- **No chunk goes on a disk that is not there** at the time: one that failed
  since the mount, or whose removal was refused, takes none. One put in the
  place of a missing disk takes none until it is rebuilt, as before.
- **`df` still reckons** what is unallocated, and leaves out what is too short
  for a stripe. It may say up to 1 MiB more than chunks come to, and on
  several disks more, as Linux's does.

## Consequences

- What a write was told it has room for does not depend on how a disk's size
  divides into chunks, on how its free space lies, or on chunks being moved.
- A volume that an older version left full, its syncs failing, mounts and
  takes writes again once a file is removed.
- Data chunks are made for what waits, not for what is written: files removed
  before their write-back, and what compresses, leave chunks behind that hold
  less. The most is what waits at once. Small files then find that much less
  room for their metadata, until a balance.
- A balance, a conversion or the removal of a disk may be refused while much
  data waits. It goes through after a sync if the disks have the room.
- A file that Linux made with its data in its extent item (inline) takes a
  page when it is cut short, cloned onto or grows. The first two fail with
  `NoSpace` on a disk without a free page. When it grows, that page is not
  counted (docs/deferred.md).

## Alternatives

- **Reckoning exactly**, by going through the chunks that would be made. On a
  large disk that is thousands of steps after each change, and it must stay in
  step with how disks are picked.
- **Leaving a margin** off the reckoned bytes. On disks unlike each other the
  difference has no small bound.
- **Compressing again into shorter frames** when no free range is long
  enough. It would save space on a disk that has none to spare for a moment,
  and take the transaction's lock while it compresses.
