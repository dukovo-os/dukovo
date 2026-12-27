<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1342. A service that comes to rest gives its freed memory back

- Status: Accepted
- Date: 2026-12-26

## Context

findd(8) keeps the index of a person's files and serves their questions. While
somebody searches it holds all names in memory, 16 MiB for 200,000 files, and
lets them go a minute after the last question. It rests far more than it works,
one for each person who is signed in, so what it keeps at rest is its cost.

A search for a letter among 200,000 files left it with 25 MiB, though 200 KiB
were in use. The C library's allocator keeps what was freed last for the next
that is asked for: the idle pages of 32 slabs, 8 MiB at most (ADR 1340), and
16 MiB of large blocks (ADR 0810). For a program at work that saves a page
fault for each page. For one that has nothing to do for hours it saves nothing.

The allocator cannot tell the two apart. Only the program knows that its work
is done.

## Decision

- **The C library has `malloc_trim`**, as glibc has
  (`ports/mlibc/patches/0163-malloc-trim-gives-back-what-is-kept.patch`). It
  gives back the pages of the slabs that are kept, the large blocks, and the
  cache of the thread that calls it. No lock is held while the kernel is
  asked, so other threads go on. The `library` program of the `posix` boot test
  has what it leaves.
- **Programs in Rust call it as `sysapi::memory::give_back_freed`**, once they
  come to rest after much work.
- **findd calls it** as it lets the names go, and as the thread that keeps the
  index rests after a tenth of a second of work or more. That is after the
  first look at all files, and not after each file that changes.

In the trial above findd has 7.5 MiB at rest afterwards, of which 5 were there
as it started.

## Alternatives

- **Keeping less for every program.** It is what makes a program that draws a
  picture for each frame as fast as on Linux (ADR 0810).
- **Giving memory back after a while**, in the allocator. ADR 1340 left that
  out: a program at rest calls nothing, so it would take a thread or a timer in
  each.
- **An allocator of findd's own for the names.** They are five blocks, which
  would then go back at once. SQLite's memory and the lists of what is found
  would stay, about as much again.
- **Ending findd when it rests**, as docd(8) could start it again. It watches
  the folders for changes, and would have to look at each of them at every
  start.

## Consequences

- A service that works in bursts can be small between them, by one call where it
  knows that a burst is over. A program that calls it while it works is slower:
  every page of what it frees and takes again costs a page fault.
- What a program freed among blocks that stay is still held page by page, as
  ADR 1340 says. `malloc_trim` finds no more than the allocator had set aside.
- A port that calls `malloc_trim` where it finds it, as some servers do, now
  does so here too.
