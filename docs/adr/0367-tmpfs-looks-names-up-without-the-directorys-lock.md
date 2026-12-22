<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0367. tmpfs looks names up without the directory's lock

- Status: Accepted; the map holds its nodes weakly; the map finds the
  entries, which are kept in pieces; a rename replaces a name in one store
- Date: 2026-11-04

## Context

A tmpfs lookup took its directory's mutex, searched the index sorted by
name, cloned the node and let go: three locked instructions of the 16
that the open+close bench row pays (0.94 of Linux on an EPYC 9V45,
#210). Linux's path walk looks a name up in RCU mode, with no lock and no
reference until the end. ADR 0366 gave Radix's RCU deferred frees, which
a lock-free structure needs to free what a reader may still be looking
at.

## Decision

- `radix_sync::rcu_map::RcuMap` maps byte strings to values. It is a
  table of hash chains (FxHash) that readers walk in an RCU read section
  with no lock. Writers take the map's own mutex and publish a link with
  one store. A link taken out goes to a deferred call, which frees it
  once no reader can see it.
- A table grows to twice the chains once it holds more names than
  chains. The new table holds copies of the links and is published
  whole. The old one, which no writer changes again, goes to a deferred
  call with its links. A reader walking the old table still finds every
  name it held. Putting a name in cannot fail: its link is made first
  (`pending`), so the directory's entries and the map change together.
  A table without memory to grow stays as it is.
- Every tmpfs directory keeps such a map of its names beside its entries.
  It changes them together, under its lock, in `add_name`, `remove`,
  `rename` and `rename_within`. `lookup` reads the map alone.
- The map holds each node weakly. A removed name's link is freed after a
  grace period, and a strong reference in it would keep the node alive
  that long, with the bytes its file is charged for, where Linux gives
  the space back when `unlink` returns. The entries and the open files own
  the nodes. `lookup` upgrades the reference it finds.
- **A rename over a name leaves no moment without it.** POSIX asks that a
  name another file is renamed over exist throughout, and programs that
  save by writing a new file and renaming it over the old one rely on
  that. The map replaces the value of a name with one store (`put`),
  where it took the old link out before the new one went in, and a
  lookup in between found nothing. The entry replaced keeps its node
  until the map leads to the new one. A lookup whose upgrade fails met a
  name on its way out, which may lead to another node by now, so it looks
  again rather than answer that there is none.
- **The map finds the entries, and they are kept in pieces.** A
  directory kept its entries in one array in the order they were made,
  with an index sorted by name. The array outgrew the heap's largest
  block, 4 MiB (ADR 0524), at 32,768 entries, so a directory held no
  more, where Linux's tmpfs holds as many as memory allows; PHP's suite
  and Go's `TestTempDirInBenchmark` make more. Taking an entry out also
  moved every entry after it and renumbered the index: for `rm -r` of a
  directory of 120,000 entries, the same steps take some 24 seconds on
  a build machine. Now each name in the map also holds its entry's
  sequence number, which finds the entry, and the entries are in pieces
  of at most 112 (8 KiB). A new entry goes at the end of the last piece,
  taking one out moves at most a piece's worth, and two pieces side by
  side that fit in one are joined, so the pieces have room for at most
  about twice the entries. A piece's room starts at 4 entries and
  doubles as it fills, so a directory of a few entries, as most are and
  as a view's are (ADR 0215), takes a few hundred bytes rather than a
  whole piece's 8 KiB. The list of pieces, the one allocation that
  grows with a directory, holds some 3.7 million entries in the largest
  block, more than a tmpfs's file limit allows on a machine of 28 GiB.

## Consequences

- Open+close does two locked instructions fewer (16 to 14), and a stat
  by name does too.
- Listings, and every change to a directory, still take its lock.
- Each name is kept twice, in the entries and in the map.
- A change to a directory finds its entry through the map: a hash of
  the name and a search of the pieces by sequence number, where it
  searched the sorted index before.
- `/devices/shm`'s directory still keeps one array with an index sorted
  by name (`docs/deferred.md`).
- A lookup that races a change finds the name as one of the two states
  had it.
