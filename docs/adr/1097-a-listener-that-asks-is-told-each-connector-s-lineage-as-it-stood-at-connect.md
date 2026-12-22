<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1097. A listener that asks is told each connector's lineage as it stood at connect

- Status: Accepted
- Date: 2026-12-22

## Context

The service that lets AI clients use a person's apps (section 43 of the
DukUI design) has to say on a card who is asking: "A program you ran in
Terminal", with its path. The connection report of ADRs 0840 and 1121
names one process, its account and its login session. A client is often a
script run by an interpreter, started by a shell, started by a terminal,
and only the whole chain says which of them the person knows.

A service could read `/processes` (`radix-proc`(5)) after the connection
is made, but by then a parent may have ended, a process may have run
another program, and the answer would be put together from many moments.
A program could also put itself between the reads.

## Decision

- **`keep_lineage`** (`radix-file`(2), interface version 17) is called on
  a listening Unix stream or record socket, by its holder with the write
  right. From then on the kernel keeps the lineage of each process that
  connects. Connections made before it have none, so a service asks before
  it says it is ready.
- **`socket_lineage`** reports it, on the accepted end: the process that
  connected, then its parent, and so on to the first process, 32 at most,
  with `cut` set when there were more. Each entry has the process's
  number, its account, its login session and kind (ADR 1121), its
  controlling terminal's file number (0 for none), whether it is in that
  terminal's foreground group, how many programs it has run, and its
  program: the mount and file number of the file `exec` opened, which
  name one file on the machine while it runs, and the path `exec` was
  given it by.
- **One moment.** The entries are written down in `connect`, under the
  process tree's lock, before the listener can accept. Nothing in the
  report changes later: not when a process ends, runs another program or
  joins another group.
- **The path is for showing.** It is at most 104 bytes, with `path_cut`
  when it was longer, and it says how the program's view of the files
  named it, which a program can choose. Whether a program is a certain
  file is told by the mount and file numbers alone, which a listener
  compares with the ones it reads itself.
- **The count of programs** is 1 for a process that has run what its maker
  gave it, one more after each `exec`, and 2 for a process restored from a
  checkpoint (ADR 0952), whose past the kernel does not know. A process
  made by `fork` that has run nothing has 0 and names its maker's program.
  The maker of a process keeps every right to it after `exec`, so a
  program's file never proves what a process does. A listener trusts a
  process for who started it, and the count tells a shell that a terminal
  started from a process that did something else first.
- **What was not run is not named.** `exec` now sets a process's program
  and credentials only when nothing of the old program can run again.
  Before, an `exec` that failed late could leave the new program's
  identity on a process about to end.
- **A socket that never asks pays nothing.** `connect` looks at one field
  under the lock it takes for the listener's process. Where lineages are
  kept, the entries are allocated before the tree is locked.
- **Whoever asked last pays**, from then on, for the entries and the paths
  they hold: at most 32 of each, about 6 KiB for a connection, until its
  accepted end goes. A program that makes a socket for a service, as authd
  does for `actionsd`, asks first, so that no connection comes without a
  lineage; the service asks again before it accepts, and its clients are
  charged to it and not to authd. Those kept before stay with who paid for
  them. A connector is refused with `no_memory` when the payer's account
  has no room, so a service that is flooded ends its own service alone.

## Consequences

- `sysapi::lineage` has `keep` and `of` for programs on Rust's standard
  library.
- `std-test`'s part `lineages` checks the report in the boot tests: a
  chain, an orphan, a script, a copied program, a program that its view
  gives another name, a failed `exec`, 33 processes, the terminal's
  foreground and background groups, and who pays before and after a second
  process asked.
- The lineage only tells who a client is. What a client may do is decided
  from which process the system itself started (ADR 1098).
- A connection does not carry its lineage through a checkpoint: a restored
  service asks again and new connections have theirs.
