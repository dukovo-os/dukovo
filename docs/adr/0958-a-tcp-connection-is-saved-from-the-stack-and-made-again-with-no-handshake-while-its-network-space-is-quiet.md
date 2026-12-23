<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0958. A TCP connection is saved from the stack and made again with no handshake, while its network space is quiet

- Status: Accepted
- Date: 2026-12-12

## Context

A container's inet sockets are smoltcp 0.14.0 sockets (patched,
`kernel/patches/smoltcp-0.14.0.patch`) of a network space (ADR 0638), and
published ports hand a machine port's traffic to one of them. To keep a
connection across a checkpoint, a restore must make a socket again in the
state it had, with its sequence numbers, windows and bytes, without a
handshake; and neither end may learn of the gap except through its own
retransmissions.

Linux's `TCP_REPAIR` (`net/ipv4/tcp.c`) takes a socket's sequence numbers,
queues, window scale, MSS, SACK and timestamp options and moves it to
ESTABLISHED without a handshake. CRIU drops the container's packets both
ways while it dumps and restores, closes the old sockets without a RST,
and lets a peer's retransmissions carry the connection over the gap. runc's
`--tcp-established` asks for this at checkpoint and restore, and
`--tcp-close` at restore makes the connections come back closed.

## Decision

- **The stack's repair.** The smoltcp patch gains `tcp::Socket::repair_save`
  and `repair_load`. A repair holds the endpoints, the state, the local
  and remote sequence numbers, the remote's last ack and window, the window
  scales and MSS, whether SACK is permitted, the timestamps and the TSval
  clock's offset (so values keep rising for the peer's PAWS check), Nagle,
  keep-alive, the timeout, the hop limit, and the receive and send
  buffers, unacknowledged and unsent. Kept states are ESTABLISHED,
  CLOSE-WAIT, FIN-WAIT-1, FIN-WAIT-2, CLOSING and LAST-ACK. SYN-SENT,
  SYN-RECEIVED and TIME-WAIT are dropped, and the peer's SYN comes
  again. Made fresh: the retransmit timer (armed if bytes are
  unacknowledged), the round-trip estimator, the out-of-order assembler
  (the peer sends those bytes again), the receive-window bookkeeping, the
  pending fast retransmit, the challenge-ACK timer and the congestion
  controller, which starts as on a new path.
- **A quiet space.** `set_quiet` (radix-network-space(2) version 4,
  method 19) makes the space's places drop every frame that comes for it,
  and its sockets send nothing, a closing one included: no FIN and no RST.
  A stack of the space's own is quiet whole; a stack of a segment, which
  other spaces share, keeps quiet the addresses of the quiet spaces on it,
  at most 8 at once (four spaces, each with an IPv4 and an IPv6 address), and
  `set_quiet` is `busy` when a segment is full. On a loopback link a packet
  is looked at as it is read back. Connections out through the machine's
  own stacks are not quieted and have no record. Hull quiets a container
  before it reads sockets with `--tcp-established`, and unquiets it after a
  `--leave-running` checkpoint or a restore (and, with `--frozen`, at
  `hull resume`).
- **Reading.** `describe` of a TCP or UDP socket (ADR 0957) writes the file
  record followed by a socket record of kind `socket`, and the bytes the
  connections have to read and to send into the data file; a connection is
  read only while the space is quiet (`busy` otherwise). A listening
  socket is carried with the connections made and not yet accepted, as
  repaired sockets in the restored listener's queue (without
  `--tcp-established` they refuse the checkpoint, named). A socket that no
  record carries is refused by a reason of its own, which Hull names: a
  ping socket as `ping_socket`; a TCP socket neither listening nor
  connected, a connection being made, ended or reset, and a listening
  socket with one of those waiting as `tcp_state`; and a socket of no
  network space, a connection out through the machine's own stacks (one a
  published port took on the machine's loopback, or one to the gateway
  that the gateway carries to the machine), and a listening socket with
  one of those waiting as `machine_stacks`.
- **Making them again.** `restore_socket` (method 20) makes a socket of the
  space from a socket record and its data: a UDP socket, bound or connected;
  a listening TCP socket with its waiting connections; or a connection in
  the state it had, which goes on without a handshake. A connection only
  while the space is quiet (`busy` otherwise), and only on an address the
  space holds (`address_not_available`), so a record cannot make a
  connection from an address the container does not have. It needs the
  control right of the network space, which the keeper holds and the
  container's processes do not. A record whose numbers do not agree, or a
  data file with fewer bytes, is `invalid_argument` with the field's tag.
  The keeper then gives the file its status flags, owner and locks with
  `restore` (ADR 0957).
- **Connections between two sockets of one container** (both on its `lo` or
  its addresses) come back both repaired. One to the outside comes back if
  the container keeps its address, which Podman arranges by restoring the
  static IP and MAC from `network.status`, unless it is told not to (ADR
  0959). Without `--tcp-established`, an established socket refuses the
  checkpoint, named, and so does a listening one with a connection waiting
  for its `accept`. A restore with `--tcp-close`, which would bring them
  back closed, is refused by name (docs/deferred.md).

## Linux, and where Dukovo differs

Dukovo matches `TCP_REPAIR`'s effect and CRIU's locked network: the peer
sees only its own retransmissions. It differs in these ways:

- **UDP's queued datagrams are not carried,** as a network may lose them
  too. A socket comes back bound or connected and empty.
- **A restored connection holds no port in the space's tables,** as a
  connection a listening socket took holds none. A listening socket made
  again after it takes its port as before.
- **On a same-machine restore, the machine may answer with a reset.** A
  connection through a bridge's masquerade to another machine survives a
  restore on the same machine and not on another, as on Linux. Quiet
  covers the space's own stacks alone (its `lo`, its addresses on the
  segments' stacks and its LAN ports), and the restored space is quiet
  before any connection is made again, so it sends no reset. The machine's
  own stacks are never quiet and hold no connection of a container's (a
  checkpoint refuses one), so a segment of the peer's that reaches them
  before the connection is made again may be answered with a reset, which
  ends that connection.
- **Receive and send queues' out-of-order bytes are dropped,** and the
  congestion controller starts again.
- **Raw and ping sockets are refused,** as are half-open and TIME-WAIT
  connections, which are dropped.

## Consequences

- A TCP transfer between a container and a peer carries on after a
  checkpoint and restore on the same machine, and after a move to another
  machine if the container keeps its address.
- The smoltcp patch's tests check that a repaired pair carries a transfer;
  host tests check that a quiet stack drops both ways.
- Hull's `--tcp-established` works as runc's does; it refuses
  `--tcp-close`.
- `docs/deferred.md` has rows for `--tcp-close`, UDP's datagrams, the port
  a restored connection holds, the connections the stack drops, and the
  raw and ping sockets.
