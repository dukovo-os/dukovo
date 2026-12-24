<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1261. What a filesystem holds beside the pages of files counts toward the limit writers wait at

- Status: Accepted
- Date: 2026-12-24

## Context

Writers wait once the dirty pages of files pass a fifth of memory (ADR
0547). Those pages are not all that waits for a disk. A Btrfs keeps every
tree block of its running transaction, 16 KiB each, until the commit, and
the node of every file that was written or cut until the next sync. Neither
was counted, and only `write` looked at the limits.

The `atlas-small` boot test showed what that allows. On a machine of 1 GiB
`touch` made 100,000 empty files in a few seconds, 1.4 KiB of kernel memory
each, half of it tree blocks and half nodes, with 52 KiB of dirty pages. A
Btrfs commits every 30 seconds, and the commit then copied every tree block
into its disk's cache, once for each of the two copies that go to the disk,
before it wrote any. No memory was left for that, and the out-of-memory
policy stopped the person's session. Unpacking a large archive, or deleting
a large folder, does the same.

Linux holds a Btrfs to a share of memory too: its tree blocks are pages of
an inode of the filesystem's own, so they are dirty pages to
`balance_dirty_pages`, which `btrfs_btree_balance_dirty` calls after each
change of a tree.

## Decision

- **One count of what waits for the disks**, `radix_vfs::unwritten::pages`:
  the dirty pages of files, as before, and what filesystems hold beside
  them. A filesystem keeps a `Held` beside each list of changes, under the
  list's lock; it is taken out of the count when it goes, so a filesystem
  that is unmounted leaves nothing in it.
- **A Btrfs counts its running transaction's tree blocks and the nodes kept
  for the next sync.** They also have it commit early, over the 64 MiB that
  dirty pages do (ADR 0130).
- **Whoever changes names or nodes waits as writers do.** Every method of a
  directory or file that makes, removes, renames, links, cuts or marks a
  file, or clones data into one, looks at the limits when it is done, with
  no lock held, as `write` does. Calls that only read do not.
- **A commit goes to the disk in pieces.** Each 8 MiB of blocks, their copies
  counted, are written before the next are copied into the disk's cache,
  which then drops them as it drops any clean page. They are free blocks
  until the superblock names them, and the flush before the superblock makes
  all of them durable (ADR 0129), so nothing about a power cut changes. A
  commit under 8 MiB waits for its disks once, as before.
- **What can be seen.** `dirty` in `/processes/meminfo` stays the pages of
  files, as Linux's `Dirty`. kdb's `mem` says what filesystems hold beside
  them.

## Consequences

- A program that makes or removes files faster than the disk takes them
  runs at the disk's speed once a fifth of memory waits, and memory does not
  run out.
- The count of a node is its own size. What hangs from it, such as the names
  a directory keeps, can be dropped at any time and is not counted.
- FAT, exFAT, NTFS and ext4 write every change at each look of the writeback
  thread, every five seconds, so what they hold beside pages stays small.
  They count nothing yet, and a filesystem that comes to hold more needs
  only a `Held`.
