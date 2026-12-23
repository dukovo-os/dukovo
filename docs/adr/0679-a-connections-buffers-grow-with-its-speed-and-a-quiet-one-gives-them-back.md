<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0679. A connection's buffers grow with its speed, and a quiet one gives them back

- Status: Accepted
- Date: 2026-12-22

## Context

A TCP connection carries at most one buffer of data in a round trip: the
sender keeps what it sent until it is acknowledged, and the receiver offers
no more room than it has. Each socket had 64 KiB each way (ADR 0183). That is
26 Mb/s over a path of 20 ms, whatever the line can do, and 2.6 Gb/s in a
network where an answer takes 0.2 ms.

Longer buffers for all cost too much. smoltcp's buffers are there from the
start, so a server with 10,000 connections of 4 MiB each way would need 80 GB.

Linux's sockets take memory as data comes, and it moves the limit of each
connection by what it sees it do (`tcp_moderate_rcvbuf`, and the send buffer
with the congestion window).

## Decision

- **A socket starts with 64 KiB each way, and each of its two buffers
  doubles when it is what the connection waits for**, up to 4 MiB:
  - the receive buffer, when the program read more than half of it within a
    round trip;
  - the send buffer, when it is full and both the congestion window and the
    other end's window have room for more than half of it.
- **The round trip is the handshake's**, which nothing of the connection's
  own delayed. At least 1 ms is taken, and 100 ms for a connection whose
  handshake did not tell.
- **The program's own call makes the longer buffer**, in `receive` or `send`.
  The heap makes it and frees the old one without the stack's lock, which is
  held for one copy of what the buffer has.
- **All longer buffers together take an eighth of memory at most.** A
  connection that gets none goes on with what it has, and asks again after a
  second.
- **A quiet connection gives the memory back.** The kernel's reclaim thread
  looks at those with longer buffers. One that holds nothing and heard
  nothing for a minute gets its 64 KiB again; for a second, when memory or
  the eighth of it is short. The other end is told of the shorter window at
  once.
- **Connections on the loopback interface keep 64 KiB**: their bytes go from
  one program to the other as they are (ADR 0186).
- **SO_RCVBUF and SO_SNDBUF read the size the connection has now.** They
  cannot be set, as before.
- **A connection made again from a checkpoint** (ADR 0958) gets buffers that
  hold what it had and the window it had told.

## Consequences

- One connection over a path of 20 ms carries up to 1.6 Gb/s.
- The window scale a socket offers is 7, for 4 MiB, in place of 1.
- A program that reads or writes slowly keeps 64 KiB, however fast its line.
- A connection that was quiet for a minute takes some round trips to be at
  full speed again.
- Four faults in smoltcp came to light with longer windows, and are fixed in
  the patch: `kernel/patches/smoltcp-0.14.0.patch` tells of them.

## Alternatives considered

- **Buffers made of pages that come as they are needed**, as Linux's. The
  stack and the programs' copies would work on lists of pages, and smoltcp
  on none. A connection in use needs the whole buffer anyway.
- **A setting for the sizes.** The two rules find the size, and the share of
  memory bounds what they take. Nothing is left to choose.
