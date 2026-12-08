<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1060. A UDP socket holds as many unread datagrams as its bytes take

- Status: Accepted
- Date: 2026-12-08

## Context

A UDP socket has 64 KiB each way and, since ADR 0183, room for 16
datagrams each way, lent to smoltcp with it. Of datagrams that come in,
smoltcp keeps what both have room for and drops the rest; nothing tells
the sender, which UDP cannot make wait. Linux counts only a socket's
bytes, so a burst of small datagrams waits there until the program
reads it.

Sixteen is fewer than a burst of log records. The `log-forward` boot
test's syslog server on one machine takes each record the other machine
forwards over UDP as a datagram, and writes it to a file before it
reads the next. Its file held exactly 16 records of a burst of 19, and
the last three, the test's own record among them, were lost: on main now
and then for weeks, and every time once the desktop's work joined main.
TCP and TLS, which make the sender wait, lost nothing.

## Decision

- A UDP socket holds up to `UDP_BUFFER / 256` datagrams that its program
  has not read: 256 with 64 KiB, so that for datagrams of 256 bytes or
  more the bytes fill first, as on Linux. Each costs smoltcp 48 bytes of
  metadata, 12 KiB a socket on each interface it is on, beside its
  128 KiB of buffers.
- The send side keeps 16. A program that sends more waits for room
  (`udp::SendError::BufferFull`), so the count paces it and loses
  nothing.

## Consequences

- A server that reads datagrams more slowly than a burst comes keeps the
  burst whole while it fits in 64 KiB, as on Linux.
- The `posix` boot test sends 100 datagrams of 32 bytes over loopback to a
  socket that is not reading, and then reads all of them, in order.
