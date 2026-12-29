<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1423. A checkpoint keeps where a shared mapping's file is, and refuses one that has moved

- Status: Accepted; amends [0952](0952-a-container-is-checkpointed-by-records-the-kernel-reads-and-makes-again-and-hull-writes-the-image.md) and [0955](0955-a-space-s-memory-is-saved-as-regions-and-pages-shared-pages-stay-shared-and-the-vdso-has-an-entry-table.md)
- Date: 2026-12-29

## Context

A container that uses a database with a write-ahead log maps files shared (ADR
1420), and so do most programs of glibc, which map a cache of converters. Such
a mapping has no pages of its own: the bytes are the file's. A checkpoint has
to say which file, and a restore has to find it, on another machine perhaps.

## Decision

- **The kernel's record names the file**: its path in the process's view, the
  offset, the rights, whether it may be made writable, the number of its node,
  and whether it has a name left (`RegionKind::shared_file`,
  radix-checkpoint(2)).
- **The image holds no page of it.** The bytes are in the container's files,
  which `podman volume export` and the snapshot of a move carry, with what was
  stored through the mapping, as there is one copy of a page.
- **A restore opens the path in the container** and maps the file it finds,
  shared, at the same addresses. It checks no digest, unlike for the libraries
  a program maps for itself (ADR 0955): others may write a shared file at any
  time.
- **A file that is not at its path is refused, when the checkpoint is made.**
  The path is the one that the file was opened by. If a database was replaced by
  a rename while a process still maps the old one, the path leads to the new
  file, and a restore would let the process write what it knows of the old one
  into it. So Hull looks each path up and compares the numbers, as it does for
  open files. A file without a name is refused as well. The refusal names the
  process, the path and the address, and the container runs on.

## Consequences

- Containers with databases, and with ordinary programs of glibc, can be
  checkpointed, moved and restored.
- A program that maps a temporary file which it has already removed cannot be
  checkpointed. An open file of that kind can, as its content is in the image;
  that a mapping and a descriptor show one file without a name could be carried
  the same way when a program needs it.
