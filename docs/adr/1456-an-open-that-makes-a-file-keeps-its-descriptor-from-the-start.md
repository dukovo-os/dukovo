<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1456. An open that makes a file keeps its descriptor from the start

- Status: Accepted
- Date: 2027-01-02

## Context

A program's C library chooses the lowest free descriptor for an open and
names its slot to the kernel, which fills it when the open is done
(ADR 0403). The kernel chooses too: a file received through a socket goes
in the lowest free slot. It can't see what the C library has chosen, so a
file that one thread received could take the slot of another thread's open.
The kernel then answered *occupied*, and the C library opened again with the
next descriptor.

By then the first try had made the file. With `O_EXCL` the second found it
and failed with EEXIST, for a name that nobody else had. With a mode that
doesn't let its owner write, such as 0400, it failed with EACCES. An open of
a named pipe had met the other end, whose program then wrote to a reader
that was gone. One of about 37,000 unit tests failed this way, now and then,
when Dukovo's tests ran on Dukovo (ADR 1445).

Linux sets a call's descriptor aside before the call does its work, and the
calls of Linux programs on Dukovo claim their slots for the same reason
(ADR 0611).

## Decision

- **An open that may make a file claims its slot before it looks the name
  up**, in the list that Linux programs' calls use. It gives the claim up
  once the slot is filled or the open has failed. A received file goes in
  the next free slot.
- **An open of a named pipe claims its slot before it takes an end.**
- **A slot that is full or claimed is *occupied***, before anything is made
  or taken, and the C library chooses the next, as it did.
- **Other opens claim nothing.** What they open again is the same file, and
  they stay as fast as they are. `accept` gives a connection that has no
  slot back to its queue.

## Alternatives

- **The C library tells the kernel what it has chosen.** One more system
  call for each descriptor, or memory that both write.
- **The C library chooses for received files too.** It would have to choose
  as many as a message may bring, 253, before each receive.
- **Remove the file again when its slot is taken.** Another program may have
  opened it, and a name that comes and goes is a change of its own to those
  that watch the folder.

## Consequences

- An open with `O_CREAT` takes a lock of its process twice more.
- The C library and the programs need no change.
