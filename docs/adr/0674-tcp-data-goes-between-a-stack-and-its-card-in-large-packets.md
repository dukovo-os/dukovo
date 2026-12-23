<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0674. TCP data goes between a stack and its card in large packets

- Status: Accepted
- Date: 2026-12-22

## Context

A card at 10 Gb/s carries 800,000 full frames a second each way. The network
stack (ADR 0180) handled each frame on its own: it found the connection,
went through TCP's receive or send path, made or checked the checksum byte
by byte, asked the hooks and the firewall about it, and copied it. All of an
interface's work is under its stack's lock (ADR 0183), so that is what one
CPU can do, and it was a small part of what such a card carries.

Linux, FreeBSD and Windows meet the same limit in the same way: the stack
handles packets of up to 64 KiB, and only the wire sees frames. The card cuts
them if it can (TCP segmentation offload), and a small piece of code beside
the stack does if it cannot.

## Decision

- **A stack writes TCP data in packets of up to 64 KiB**, on every link but
  the loopback one, whose packets were that long already. smoltcp can do
  that; its `segmentation-offload` feature is on.
- **Each packet carries a note** of what it still needs: its TCP or UDP
  checksum, and to be cut into frames of so many bytes. A link says what its
  card does itself (`Link::offloads`). Whatever the card does not do is done
  just before the frame is handed to it.
- **Frames that follow one another in a connection are joined to one
  packet as they are taken from the card**, when their headers say the same
  but for the numbers that count. The packet's note says how it was cut, so
  that it is cut the same way if it is sent on.
- **A large packet stays whole inside the machine.** VLANs, bridges and the
  links of containers on the machine's network hand it on with its note, and
  the last link cuts it. Between two stacks of one machine it is never cut,
  and its checksum never made.
- **TCP's and UDP's checksums are checked once, as a frame is taken**, by the
  card if it does or by a sum of eight bytes at a time. The stack does not
  look at them again. A frame whose checksum is wrong is dropped after the
  bridge and the captures have seen it, and is counted in `rx_errors`.
- **A packet the card has no room for the whole of waits**, and goes on where
  it stopped. Nothing is written over it, and answers to what comes in are
  written beside it.
- **A capture sees a large packet whole, with its checksum made**, as on
  Linux but for the checksum, which Linux leaves unmade.
- **The counters count frames**, as Linux's do.
- **The cutting, the joining and the sums are a crate of their own,
  `radix-packet`**, without unsafe code. It is tested with every kind of
  header and with frames changed at random.

## Consequences

- The stack, the hooks and the firewall do a tenth to a fortieth of the work
  for the same data, with every card.
- Each interface has two buffers of 64 KiB more.
- A frame that a bridge sends on is checked first. One that is wrong is sent
  on as it is, as before.
- TCP and UDP fragments over IPv4 are dropped before the stack, which never
  put them together.

## Alternatives considered

- **More stacks for an interface, one for each CPU**, so that each handles a
  part of the frames. A socket would be on one of them, and a listening
  socket on all; the sockets' owners, the captures and the address changes
  would have to go to each. A stack that handles few, large packets is fast
  enough for the cards Dukovo drives.
- **Joining in the card (large receive offload).** The older cards that do it
  join frames whose headers differ and lose how they were cut, so that they
  cannot be sent on. Linux turns it off on a bridge.
