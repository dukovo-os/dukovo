<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1449. A local socket has the most time its calls wait

- Status: Accepted
- Date: 2027-01-01

## Context

*SO_RCVTIMEO* and *SO_SNDTIMEO* set the most time a receive and a send of
a socket wait. Dukovo's network sockets had the two (ADR 0183); its local
ones, *AF_UNIX*, failed with ENOPROTOOPT, and so did a Linux program's.
Dukovo's own programs waited by *poll* instead, and a lint kept
`UnixStream::set_read_timeout` out of them, since a call that failed only
on Dukovo passed every test on Linux.

That ended with Dukovo built and tested on itself (ADR 1445): the boot
tests talk to QEMU and to the machine in it through local sockets, and
many of them set a limit, as the SDK's tool does for the machines it
starts.
Programs from elsewhere do it too, and most take the failure for a broken
connection.

## Decision

- **The kernel keeps the two limits of a local socket of any kind**, as
  `receive_timeout` and `send_timeout` of radix-file(2)'s `socket_option`,
  the options a network socket has. They are the socket's, so every
  descriptor and every process that shares it has them, as on Linux.
- **The first holds for a receive and an `accept`, the second for a send
  and a `connect`** that waits for room in the listener's queue. A call
  that waits longer fails with would_block, EAGAIN; a stream's send that
  some bytes went with gives their count.
- **The end is a time on the clock, set as the call starts**: a call that
  wakes, finds another took what it waited for and waits again does not
  start over. A call with a limit that a signal handler interrupts is
  never made again by itself, *SA_RESTART* or not, for the same reason.
- **A socket in a checkpoint keeps its limits**, in an entry of its own
  that is there only when it has one, so that checkpoints made before
  read as they did.
- **The lint is gone**, and so are the remarks beside each wait by *poll*.
  Those waits stay: most are for a whole answer, which a peer that sends
  a byte now and then must not draw out, and a socket's limit is for each
  call.

## Alternatives

- **The C library waits by *poll* first.** What *poll* saw another thread
  may have taken by the time of the receive, which then waits without an
  end; and a process that got the socket from another would not know its
  limits.
- **The boot tests and the SDK's tool wait by *poll*.** It is the same
  change in many places, and the next port has the fault again.

## Consequences

- A call on a pipe or a socket without a limit does what it did: the
  kernel looks at one more number of the socket's.
- `SO_LINGER` and the options that are the network's stay unknown to a
  local socket.
