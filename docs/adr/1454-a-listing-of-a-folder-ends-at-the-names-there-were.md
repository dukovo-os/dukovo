<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1454. A listing of a folder ends at the names there were

- Status: Accepted
- Date: 2027-01-01

## Context

Btrfs and the tmpfs list a folder in the order its names were added, and
the cursor a program goes on from says how far it is. A name added
meanwhile comes after all others, so a listing that is under way meets it
too. `find -exec sed -i` writes each file anew and renames it over the old
one: on Btrfs the new one comes last, is found again and is written again,
for ever. The sources of a port were changed this way when Dukovo was built
on Dukovo (ADR 1445), and the build stood still for an hour without an
error.

POSIX leaves open whether a name that is added during a listing is in it.
Linux had the same fault in Btrfs until 6.5, and in its tmpfs until 6.11.

## Decision

- **A listing begins when a folder is read from cursor 0 and ends at the
  last name there was then.** Reading from 0 again, as `rewinddir` does,
  begins another, which has the names added since.
- **The kernel keeps the end with the open folder**, where the copies of a
  descriptor share it, for Dukovo's `list` and Linux's `getdents64` alike.
  Programs and the C library need no change.
- **The filesystem says where the end is** (`Node::list_end`). One that
  puts a new name where an old one was has none to say.

## Alternatives

- **The C library keeps the end.** Programs for Linux, and those on Rust's
  standard library, list folders without it.
- **Read the whole folder when it is opened.** A folder of a million names
  would take the memory for them in each program that opens it.

## Consequences

- A program that reads on at a listing's end, to wait for new files, finds
  none until it begins again. `inotify` is for that.
- A listing from 0 costs Btrfs one more search of its tree.
