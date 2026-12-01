<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0633. A local socket may keep the bounds of the records sent on it

- Status: Accepted
- Date: 2026-11-30

## Context

Radix's Unix sockets are stream sockets (ADRs 0085, 0091) and datagram
sockets (ADR 0525). A sequenced packet socket (`AF_UNIX`,
`SOCK_SEQPACKET`) is the third kind Linux has: connected as a stream
socket is, but keeping the bounds of each send as a datagram socket does
(unix(7)). `socket` and `socketpair` refused it with `ESOCKTNOSUPPORT`,
and docs/deferred.md said that no port asked for it. conmon and Podman
do: their sync pipes are `socketpair(AF_LOCAL, SOCK_SEQPACKET)`, and so
is a container's attach socket.

A connection between stream sockets is two pipes, one each way. A pipe
holds bytes in a ring, with the files sent with them riding on the byte
they came with (ADR 0525).

## Decision

### The socket

- **A stream socket whose pipes keep records.** radix-process(2)
  version 15 gives `PipeFlags` `records`: `socket` and `socket_pair`
  with it make sequenced packet sockets, which the C library and the
  Linux table make for `SOCK_SEQPACKET`; the other calls that take the
  flags ignore it. Such a socket is a stream socket in all else: it is
  named, listens, connects, accepts, shuts down and gives `SO_PEERCRED`
  as one does. `accept` gives a socket of the listening one's type.
  `connect` from a stream socket to a sequenced packet socket's name, or
  the other way round, fails with wrong_type (`EPROTOTYPE`), as a
  datagram socket's name does, as Linux's `unix_find_other` has it.
- **`SO_TYPE`.** radix-file(2)'s `unix_kind` option gives a new
  radix-network(2) `SocketType`, `sequenced_packet` (4). A network
  socket of it fails with not_supported, and the C library and the
  Linux table keep `ESOCKTNOSUPPORT` for `AF_INET` and `AF_INET6`, as
  Linux has no such network sockets without SCTP. The network interface
  keeps its version: the type is a Unix socket's alone.

### Records in a pipe

- **The record queue.** Each pipe of such a connection keeps, beside its
  bytes, a ring of the lengths of the records it holds, under the pipe's
  existing lock. The ring is made with the pipe, 512 entries (as many as
  a datagram socket's queue, `DATAGRAM_QUEUE_MAX`), so a send allocates
  nothing for it under the lock. The files a send brings ride on its
  record, by the record's number among all sent, as an empty record has
  no byte to ride on; the entry for them is reserved under the lock as a
  stream's is.
- **A send is one record, all or nothing.** It is of 0 bytes or more. It
  waits, or fails with would_block (`EAGAIN`), until the pipe has room for
  the whole record and an entry for it. A record larger than the 64 KiB a
  pipe holds fails with message_too_long (`EMSGSIZE`) at once: Linux's
  limit is its send buffer less 32 bytes, 212,960 by default. A copy from
  the program's memory that fails takes back what went in. The bytes and
  files of a send that holds a Unix socket are copied into the kernel
  first and go in under the rule of ADR 0525, as a stream's first bytes
  do.
- **A receive takes one record.** What the buffer has no room for is
  lost. With radix-file(2)'s `whole_size` flag the count is the record's
  whole size, as a datagram's is; the C library and the Linux table set
  `MSG_TRUNC` in `msg_flags` when it is more than the buffers hold, and
  return it when the program asks with `MSG_TRUNC`, as Linux's
  `__unix_dgram_recvmsg` does. `MSG_PEEK` leaves the record, with copies
  of its files; `MSG_WAITALL` waits for no more than one record. A
  receive into no bytes takes a record, as on Linux, while `read` of no
  bytes takes nothing (Linux's `sock_read_iter`). A copy to the program's
  memory that fails leaves the record queued, where Linux loses it.
- **Empty records and the end.** An empty record is received as 0, with
  the connection still open, and so is the end of the connection, as on
  Linux, even where the receive may not wait: programs tell the two apart
  by `POLLRDHUP` or by the next receive.
- **No SIGPIPE.** A send to an end that is gone or shut for reading, or
  from one shut for writing, fails with gone (`EPIPE`) and never raises
  SIGPIPE: Linux's sequenced packet sends go through
  `unix_dgram_sendmsg`, which raises none. One with no connection fails
  with not_connected (`ENOTCONN`).
- **An address is not asked.** Linux's `unix_seqpacket_sendmsg` drops
  `sendto`'s and `sendmsg`'s address. radix-directory(2)'s
  `send_datagram` refuses a sequenced packet socket as it refuses a
  stream socket, and the C library and the Linux table send without the
  address instead. `MSG_EOR` is taken and changes nothing, as every send
  ends a record.
- **Poll.** A sequenced packet socket is readable while a record waits,
  an empty one too, and writable while what waits in the pipe it writes
  is at most a quarter of what the pipe holds and an entry is free:
  Linux's `unix_writable`, the rule `unix_dgram_poll` gives these
  sockets, so that a send a poll lets through finds room for any record
  of up to three quarters of 64 KiB. `FIONREAD` gives every byte that
  waits, as Linux's `unix_inq_len` does for this type.

### What the design asked for and this does otherwise

The receive results were to gain a `truncated` word. radix-file(2)'s
`receive_unix` already returns eight, the most a method returns, so the
`whole_size` flag that datagrams use says it, and the C library compares
the whole size with its buffers, as it does for a datagram.

## Consequences

- conmon's and Podman's sync pipes and attach socket can be made.
- The posix test `seqpacket` checks records, truncation, empty records,
  the limits, files riding with their record, a named socket that
  listens and accepts and refuses the other type, the end, shutdown and
  SIGPIPE, and poll; linux-core's `seqpacket` case checks what Linux
  promises, on Linux and on Dukovo.
- docs/deferred.md loses its row for sequenced packet sockets and gains
  one for their limits: a record of at most 64 KiB, 512 records each way,
  and a failed copy that keeps the record.
- A record's bytes are copied once into the pipe and once out, as a
  stream's are; each pipe of a sequenced packet connection takes 2 KiB
  more for its ring.
