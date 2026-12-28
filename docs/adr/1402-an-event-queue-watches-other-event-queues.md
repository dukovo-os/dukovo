<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1402. An event queue watches other event queues

- Status: Accepted
- Date: 2026-12-28

## Context

A program with two event loops puts one inside the other: a library has an
epoll instance of its own and gives its descriptor to the program, which
watches it in its main loop. libwayland's servers and clients do so, and with
them Chromium. The event queue refused to watch a queue (ADR 0353, ADR 0612),
so such a program heard nothing.

`poll` found a queue readable whenever a watch waited on its ring for a look,
though the look might find nothing ready. A loop that polls a queue then turned
for nothing, and a queue that watches one would do the same.

## Decision

- **A queue can be watched for reading**, by the filters `read` and `poll`: it
  can be read while a `wait` on it would return an event. For writing, with
  `exclusive`, or by itself, the add fails with invalid_argument.
- **Readable means that something is ready.** The queue looks at the watches on
  its ring, in order, until one is ready. That one stays where it is, and those
  before it go: the change that next makes one ready puts it back. `poll` and an
  outer queue get the same answer. The look takes the queue's lock, so `poll`
  looks at a queue with the capability space's lock let go, as at a socket.
- **A change climbs.** A watch put on a queue's ring is a change of that queue,
  which puts the watches of the queues above it on theirs, by the lists that
  every description has.
- **It climbs if the ring was empty, or if someone has looked at the ring since a
  change last climbed.** Otherwise those above were told and have not looked, so
  they will find this change too. A look leaves a ready watch on the ring, and a
  program may then read what is watched without a wait on the queue. The next
  change puts nothing on the ring, but an edge-triggered watch above has to hear
  of it. So a look notes that it was there (`peeked`), and the first change after
  it climbs whether or not it puts a watch on the ring. `EventQueueNested.tla`
  checks that nobody sleeps on a change it was not told of.
- **At most 32 watches of other queues are on one queue, and 4 on one that watches
  a queue itself.** An add past that fails with invalid_argument, as Linux's does
  where a file has too many ways up. A change climbs with interrupts masked, so
  what it costs must not grow with what a program can pay for: a program that
  puts one pipe in a queue thousands of times, and that queue in others as often,
  would hold a processor for seconds. With both rules a change tells at most 32
  watches for each watch it puts on a ring, and goes on from those only where
  someone has looked.
- **A queue that closes lets go of the queues that watch it.** The watch of a
  closed queue stays with what it watched until that has another watch added.
  Were that a queue too, closed queues would hang on each other in a chain, and
  the end of the last would free them all by calls within calls.
- **At most five queues stand one above the other,** as on Linux, and none
  watches itself through others: such an add fails with too_many_links (ELOOP).
  One lock is held while an add looks at the queues above and is made, so two
  adds make no loop between them. A look goes down and a change climbs by nested
  calls, which the limit bounds. Each queue above is looked at once, however many
  ways lead to it.
- **A queue remembers the most queues that stood under it since it last watched
  none.** An add takes that number for the depth below, which would otherwise
  need the locks of the queues below in the wrong order. A program that shortens
  a stack from below and then puts its upper queue under others can be refused
  where Linux allows it.
- **The locks of two queues are taken from the outer to the inner for a look,
  and the lists' from the inner to the outer for a change.** The lock checker
  tells them apart by the number of queues below.

## Consequences

- libwayland's event loops work inside another loop, and so do those of other
  libraries that hand out an epoll descriptor.
- `poll` of a queue may wait for the queue's lock, as a wait on it does: while
  another thread looks at the queue or changes it. A `poll` that does not wait
  can find a queue not ready while another thread's wait has a ready watch in
  hand, as two waits at once can.
- What a change costs grows with the watches above it, as with those of a pipe
  that many queues watch, and by no more than the limits above for each.
- The lock checker can take two locks for one class while another thread's add
  raises the number of queues under both. That needs adds beside looks on
  queues of three levels, and is a false report, not a deadlock.
- An edge-triggered watch of a queue may be reported once more than on Linux,
  when a level-triggered watch in the inner queue is reported and stays: the
  inner queue is looked at again and found as it is.
- A checkpoint refuses a queue that watches a queue (not_supported), as it does
  one that watches a notification.
- The `posix` test runs `epoll.c`, which passes on Linux first, and `events.c`;
  `linux-programs` runs `epoll.c` as a Linux program.
