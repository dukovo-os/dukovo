<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1236. A rename may be told to replace nothing

- Status: Accepted
- Date: 2026-12-23

## Context

A rename replaces a file that has the new name. A program that must not
lose one, as a file manager that puts a finished copy in place, has to look
first, and another program can make the name between the look and the
rename. Hard links close the gap for files on the filesystems that have
them, `link` failing if the name is there, but not for folders, nor on FAT
and exFAT.

Linux has `renameat2` with `RENAME_NOREPLACE`, which each filesystem takes
under its own lock. Dukovo's Linux table refused every flag of the call
(docs/deferred.md), since the directory's `rename` has none.

## Decision

- **`rename_new` stands beside `rename`** in radix-directory(2), with the
  same arguments, and fails with `exists` if the new name is there. Each
  filesystem looks and moves under the lock it renames under, so a name
  made meanwhile is seen: tmpfs, Btrfs, ext4, FAT, exFAT and NTFS. In the
  kernel one method of a node, `move_entry`, does both, told whether it may
  replace, so the two cannot drift apart.
- **As on Linux, a name that is there is said first**, before whether the
  caller may rename there: `exists` even for a folder the caller may not
  write, on another filesystem or a read-only one. A caller who may not
  search the folder learns nothing.
- **A name that differs only in its case is not in the way of its own
  file** on FAT, exFAT and NTFS, which take the two for one: `Notes` may be
  renamed `notes`, which replaces nothing.
- **A filesystem a program serves is asked with FUSE_RENAME2** and the flag.
  One whose program does not know the request, or refuses the flag with
  EINVAL, as libfuse's example programs do, answers `not_supported`,
  and nothing is renamed: the kernel does not make up for it with a look
  and a rename.
- **The Linux table's `renameat2` takes `RENAME_NOREPLACE`.** What cannot
  promise it is EINVAL, which is what Linux answers there and what callers
  fall back on. `RENAME_EXCHANGE` and `RENAME_WHITEOUT` stay EINVAL.
- **Programs on Rust's standard library have `Dir::move_new`** in `sysapi`,
  the kernel's call on Dukovo and `renameat2` on Linux, so that the
  programs that use it are tested on the host with the same promise.

## Alternatives

- **A flags word on `rename`.** Programs already built pass four words, and
  the kernel would read a fifth from a register they left as it was.
- **`exchange` too.** No program of Dukovo's asks for it, and it is a
  different change on disk in each filesystem.

## Consequences

- Phase 26's file jobs put each finished copy in place with `move_new`, and
  ask what to do about a name that is there without a moment in which one
  can be lost.
- A share served over FUSE whose server takes no flags answers
  `not_supported`: a program that puts files there has to choose what to do
  then, and a user is not told a promise was kept that was not.
