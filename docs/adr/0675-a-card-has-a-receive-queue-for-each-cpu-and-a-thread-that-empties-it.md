<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0675. A card has a receive queue for each CPU, and a thread that empties it

- Status: Accepted
- Date: 2026-12-22

## Context

A network card was driven through one queue each way and one interrupt, and
its interface's thread did all the work (ADR 0180): it copied each frame out
of the card's memory, checked it, joined it to the one before (ADR 0674),
and ran the stack. At 10 Gb/s that is more than one CPU can do, and the
others had nothing to do.

A server's card can spread what it receives over several queues
(receive-side scaling). It hashes each frame's addresses and ports, so all
the frames of a connection come to one queue, in their order. Linux and
FreeBSD give each CPU a queue. Their stacks then work on many CPUs at once,
each connection with a lock of its own. Dukovo's stack is smoltcp's, under one
lock.

## Decision

- **A card that can has as many lanes as the machine has CPUs, up to
  eight.** A lane is a receive queue, an MSI-X interrupt and a thread
  (`net0-rx0` and on), the last two on a CPU of the lane's own: one of each
  core first. A machine with one CPU, or a card with one queue or without
  MSI-X, is driven as before.
- **A lane does everything that does not need the stack**: it takes frames
  from the card, checks their checksums if the card did not, and joins those
  of each connection, up to eight connections at a time. It hands the stack
  batches: a large packet, or many small ones.
- **The stack exchanges buffers instead of copying.** A large packet comes in
  a buffer of 64 KiB, which the stack takes as its receive buffer and gives
  the lane its old one.
- **A lane runs the stack itself if no other thread does**, so that a frame
  that comes alone is answered without a switch of threads. If another thread
  has the stack, the interface's own thread is woken to run it, and the lane
  goes on with the card.
- **A lane has only the batches it needed so far**, up to 16, 1 MiB. If the
  stack does not keep up, all are waiting for it. The lane then waits too, and
  its card drops what the queue has no room for, which slows the senders down.
- **A poll of the stack reads at most 16 batches**, the lanes taking turns, so
  that a lane that runs the stack gets back to its own queue.
- **A lane's interrupt turns itself off as it is raised** and is turned on
  again when the lane has found its queue empty. A full queue drops its own
  frames and holds up no other.
- **The hash's key is random** each time a card is set up. No one outside can
  pick addresses that all come to the same lane.
- **Sending stays one queue.** The stack hands the card packets of 64 KiB,
  which the card cuts: one CPU does that for more than 10 Gb/s.
- **The card's other events have an interrupt of their own**, which is only
  for room to send. A change of the link is seen when the interface's thread
  asks the card, every 10 ms.

Eight lanes are enough to feed one stack: more would wait for its lock.

## Consequences

- Intel's 82576, 82580, I350, I210, I211, I225, I226, 82599, X540 and X550
  receive over lanes.
- virtio-net keeps one queue each way. The host has joined the frames and
  checked their checksums before the guest sees them, so little is left for a
  lane to do. Several virtio queues are in `docs/deferred.md`.
- What is left for the stack's lock is TCP itself and the sockets' copies.
  Several stacks to a card, or a lock for each connection, would be the next
  step, if a card faster than 10 Gb/s needs it.
- The CPUs are picked without looking at the card's NUMA node. ACPI tells it
  only after the cards are set up. `docs/deferred.md` has it.
- A lane's batches are never given back to the system. A card with eight busy
  lanes holds 8 MiB.
- The drivers' tests check on simulated cards that each queue feeds its
  lane alone, that no interrupt is lost, and that a lane that is let go stops
  its queue.
