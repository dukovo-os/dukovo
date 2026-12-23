<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0680. A card that is its firmware's is driven in two parts

- Status: Accepted
- Date: 2026-12-22

## Context

Until now a driver set a network card up with registers. Intel's X710 family,
which has the ports of many servers of the last ten years, leaves only the
queues and the interrupts to those. For the rest a driver asks the card's
firmware, with commands on a queue: what the link is, which frames the port
takes, what the module in its cage says. The newer cards of every maker
(Intel's E810, Broadcom's NetXtreme-E, NVIDIA's ConnectX) work this way too.

The firmware takes from a tenth of a millisecond to a tenth of a second to
answer. The kernel asks a card for its link, and tells it which frames to take,
while it holds the lock of the interface's stack, under which nothing may wait.

## Decision

- **The driver of such a card is two objects.** The card sends and receives, by
  registers and memory alone, and never waits. The jack (ADR 0678), which has a
  lock of its own and is used by a thread that may sleep, has the firmware to
  itself. So no two parts of the kernel give commands at once, and no command
  holds the lock of the stack. The interface's own thread is the one that
  tends the jack, once a second: while the firmware takes its time to answer
  it, that thread sends nothing (docs/deferred.md).
- **The jack tells of the link,** and the interface's thread hands that to the
  card. The firmware writes an event to memory when the link changes; the
  thread looks there at each turn, which costs no access to the card, and asks
  the jack at once. So a link that goes down is known within 10 milliseconds,
  as it is on other cards, which a bond (ADR 0677) needs.
- **Which frames a port takes is asked of the card first, and of its jack if the
  card cannot say.** A bridge or a container's own address on the network works
  the same on both kinds.
- **While somebody reads a module's memory, which can take tens of
  milliseconds, the thread does not wait for the jack,** and looks again at its
  next turn.
- **The driver never asks for what makes the card stop a queue.** The X710 takes
  a driver that sends a frame of under 17 bytes, or has a packet cut into pieces
  of under 64, for a malicious one. The code that writes descriptors makes such
  a frame longer and such pieces larger, whoever asks, so that nothing a program
  sends can stop the port.
- **The firmware's own LLDP agent is stopped where it can be.** It would keep
  the neighbor's frames from the kernel (ADR 0678), and do what they say.
- **The version of the card's firmware is told** in `card` of
  `/kernel/class/net/<name>`, by `nic -i`, by `hardware firmware` and on the
  Hardware page, as it decides which modules the card takes.

## Consequences

- The drivers of the E810, NetXtreme-E and ConnectX have a place for what waits,
  and the kernel needs nothing new for them.
- A card that is reset as a whole, which any of its ports' drivers can ask for,
  has its queues off. The driver sees that and gives the interface up, with a
  line in the log.
- No emulator has such a card. The tests have a simulated one that is as strict
  as the datasheet, whose firmware answers the commands. The hardware page says
  that the family was not yet tried on hardware until it was.
