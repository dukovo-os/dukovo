<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0830. A read wakes only who waits to write

- Status: Accepted
- Date: 2026-11-28

## Context

Everything a poll looks at keeps the threads that wait in `poll` on it
and wakes them after it changes (ADR 0558). A pipe did so after each
write, for the polls that wait to read, and after each read, for those
that wait for room to write. It kept one list for both, so either woke
every poller it had.

Each direction of a Unix socket is a pipe, and a poll on a socket waits
on both: the pipe it reads from, and the pipe it writes to, whose room
and whose reader's going it reports. A thread that waited in `poll` for
the other end to write was therefore among the pollers of the pipe it
had written to itself, and was woken each time the other end read from
it. It looked at all its descriptors, found nothing and slept again.

Two programs that talk over a socket and poll do this at every turn. A
window's program sends the desktop its frame and polls for the answer;
the desktop reads the frame, which woke the program; the desktop
answers, and the program's read of the answer woke the desktop, which
by then waited in its own poll. At each frame the window's program ran
three times, one of them for nothing, and the desktop 3.27 times
(counted under KVM on a Ryzen 9 9900X3D).

Linux's wake-ups say what changed (`pipe_read` wakes with `EPOLLOUT`),
and a poll's entry on a wait queue skips a wake-up for what it did not
ask for.

## Decision

- **A poller says whether it asks for writing.** The list of an
  object's pollers holds, with each thread, whether its entry asks
  whether the object can be written, and the object counts those apart
  as it counts its watches for writing (ADR 0777).
- **A read from a pipe wakes the pollers that ask for writing, and no
  others** (`Polled::made_room_by_rmw`). Of what a poll waits for, a
  read can bring only room to write: it makes no pipe readable, and it
  ends neither side of a socket. A read that nobody waits to write
  after costs two loads, as before.
- **Everything else a pipe does wakes all its pollers as before**: a
  write, and an end's going.
- **The watches are told as before**: all of them after a read that
  leaves bytes, since a watch for reading reports that the object is
  still readable, and those for writing after a read that leaves the
  pipe empty (ADR 0777).

## Alternatives

- **Two lists in each pipe, of the pollers for reading and for
  writing.** A poll that asks for both would be on both, and every
  other object that a poll looks at has one. A flag with each poller
  and one more count say the same.
- **The woken poll looks and sleeps again, as it did.** It is correct,
  and it is the run for nothing above, on another CPU at each turn.
- **The desktop and the window's library do not poll the socket while
  they have nothing to read.** They wait for exactly that.

## Consequences

- A frame of the desktop runs the window's program 2.00 times, where
  it ran 3.00, and the desktop 3.00 times, where it ran 3.27. The
  frame's time does not show it by itself: 567 to 650 µs of the
  host's processor time in three runs (`ob bench --desktop`), where
  it was 512 and 576 in an hour in which the machine ran about 15%
  faster.
- A reader goes on with what it read, so the thread its read woke went
  to another CPU at every turn, and the two programs followed each
  other from CPU to CPU. A program that hands on and waits keeps its
  peer on its own CPU only without that wake-up (ADR 0831): the
  frame's time falls with that rule, which needs this one.
- A poll that asks whether a socket or pipe can be written is woken by
  every read from it, also by one that leaves less room than its next
  write needs: it looks and sleeps again, as on Linux.
- No wake-up is lost for the reason none was before: a poller adds
  itself, with its flag, before it looks, and the count of the pollers
  that ask for writing is stored and read with the same barriers as
  the count of all (`kernel/radix/tla/Poll.tla`).
- The POSIX test program `poll` reads a socket a byte at a time beside
  a thread that waits to read the other end, which must sleep through
  it, and checks that a poll for writing is still woken by the read
  that makes room.
