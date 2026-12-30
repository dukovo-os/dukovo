<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1344. A mirrored chunk may take its place on a missing disk

- Status: Accepted; replaces what [0153](0153-btrfs-on-several-disks-mounts-with-one-missing-and-warns.md) says of too few disks left for a profile, and amends [1343](1343-a-write-takes-room-in-block-groups-that-are-there.md)
- Date: 2026-12-28

## Context

A Btrfs whose disks keep copies of each other goes on when one is lost (ADR
0153). But where too few disks were left for the profile, such as the one
left of a two-disk RAID1, no new chunk was made. Writes failed with
`NoSpace` once the chunks there were had filled up, though `df` had shown
room when the disk was lost. On a new system most of the disk is not in a
chunk yet, so a machine that lost half its mirror could stop saving files
within hours, on a disk nearly empty.

Linux makes chunks of the single profile then. They hold one copy for good:
after the disk is replaced, the filesystem is mirrored again only once
someone runs a balance that converts them, and until then the loss of that
disk loses data on a volume that looks repaired.

## Decision

- **The profile stays.** A chunk of RAID1, RAID1C3, RAID1C4 or RAID10 may
  take a stripe on a disk that is missing, in a range that the disk's device
  extents leave free. The trees record it as any other.
- **Disks that are there come first.** A missing one is taken only when too
  few of the others have room, and never for a chunk's only copy. Single,
  DUP and RAID0 chunks never go on one.
- **Such a chunk is as those made before the loss.** It lacks a copy until
  `replace` puts a new disk in the place of the missing one, or the disk
  comes back and a scrub catches it up. Both write every copy that the chunk
  tree names, so nothing is to be converted and no step is new.
- **A disk that is being rebuilt counts as missing**, whether the one whose
  place it took was missing or there. It has no superblock till then, and a
  power cut leaves the filesystem without it.
- **Not while a disk is removed** (ADR 0159). The disks left are to hold as
  many copies as before, so the removal fails with `NoSpace` where those that
  are there lack the room.
- **`df` counts the room by the same rule.** Of a two-disk RAID1 it shows the
  same after a disk is lost as before. With more disks than copies it may show
  less, as those left fill each other first.
- **The newest disk's chunks count.** Disks that each ran alone now have chunk
  trees that differ. Which of them missed commits is settled by their
  superblocks before the first tree block is read. Where two are of the same
  generation and differ in more than their own device item and the log of
  fsyncs, the one the mount names counts, and the other is behind.
- **A scrub makes copies the same.** Disks that each ran alone hold blocks at
  the same address that are both sound, of the same generation, and differ.
  The copy of a disk that missed nothing is kept, and the others are written
  over.
- **A scrub catches up only the disks that were there when it began.** One put
  in while it runs waits for the scrub that `replace` makes.
- **Nothing is durable on disks that are all behind.** When the last disk that
  has every commit fails, a commit or an fsync fails with `Io`, and the
  filesystem goes read-only: those left keep their old superblocks, so nothing
  would name what was written.
- **An fsync commits when a disk was left out since the last commit**, rather
  than write a log. The disk may have that commit's superblock as well, and
  would pass for up to date at the next mount without the log.
- **A disk that is there is not replaced while the others lack what it has.**
  `replace` counts on no copy of a disk that is behind then.
- **Disks alike fill alike.** Of those with room for equal stripes, the one
  with more unallocated bytes comes first, as Linux sorts them. Before, three
  equal disks could end with room on one that no other had the copy for.
- **A tree block is cleared past its items** when it is written, as Linux
  does. Linux's scrub reads the key past a leaf's last item, and one left by
  an edit there could have it skip up to a few blocks' checksums.
- **The warnings name the disk** by its device ID, which `replace` takes: the
  kernel log, `/kernel/fs/btrfs/<uuid>/missing_disks`, and metricsd's alert.

## What can go wrong

- **Power cut.** A chunk on a missing disk is recorded in the commit that
  first uses it, as every chunk is. A cut leaves the last commit, whichever
  step it comes at.
- **The lost disk comes back.** Its superblock is older, so it is read last
  (ADR 0153), and what it holds in the ranges of new chunks fails its checksum
  or is written over. A scrub fills them.
- **A second disk is lost.** What had one copy left is gone, as for every
  chunk since the first loss. The mount then fails with `NoDevice`, or the
  filesystem stops taking writes. The warning says so. A second disk lost
  after the first came back, and before it is scrubbed, is the same.
- **Linux mounts the disks.** With `degraded` it reads and writes them. Its
  scrub fills a disk that came back, and its `btrfs replace` a new one; on a
  nearly full disk that needs room for a new chunk of each kind first.

## Consequences

- A mirrored volume that lost a disk goes on being written until the disks
  left are full.
- What is written meanwhile has one copy fewer, and on a two-disk RAID1 only
  one, until the disk is replaced. With Linux's single chunks it is the same,
  but for longer.
- A balance of such a volume may move data from a chunk that lacks no copy to
  one that does, as writes go to it too.
- Two disks that each ran alone, made equally many commits and have the same
  superblock to the byte still pass for one at a mount. That takes as many
  bytes used at the same addresses on both, and the next scrub finds it.
- The first fsync after a disk fails takes as long as a commit.
