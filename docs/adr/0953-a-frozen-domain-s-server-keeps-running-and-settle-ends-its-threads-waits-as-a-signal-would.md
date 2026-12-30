<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0953. A frozen domain's server keeps running, and settle ends its threads' waits as a signal would

- Status: Accepted; amends [0941](0941-a-frozen-or-throttled-thread-waits-on-its-way-back-to-user-mode.md)
- Date: 2026-12-12

## Context

A frozen thread (ADR 0941) waits on its way back to user mode. One that
is asleep in the kernel stays asleep: a thread in a `futex` wait, a
`read` with nothing to read or a forwarded call that linuxd has yet to
answer is counted frozen, and its registers say nothing about the call it
is in. A checkpoint needs each thread's whole state, which is its
registers and the call it will run again, as after SIGSTOP and SIGCONT
(signal(7)).

A container's linuxd is in its domain, and the freezer held its threads
too. A frozen linuxd cannot answer a forwarded call that a frozen
thread waits on, so the thread could not come to rest.

## Decision

- **A domain has a server.** `set_server` (radix-resource-domain(2)
  version 7) marks one process of the domain, not of a domain below it, as
  the server. A freeze never sets HELD on its threads, and `freezing` and
  `settle` leave them out of their counts. A domain has at most one:
  `occupied` for a second while the first lives. Hull marks linuxd when it
  makes it, at `create` and at each restart of linuxd. This amends ADR
  0941, under which linuxd was frozen with the rest; a paused container's
  linuxd now answers a call that was waiting, and the thread that wakes
  parks on its way back as any woken thread does. The server was never
  part of the container's figures (`LINUXD_THREADS`).
- **The server's memory** is charged to the domain with the rest, but may
  take the domain 16 MiB past its limit (radix-resource-domain(2) version
  8), and nothing else in the domain can use any of that: a page or a
  charge of the server's is refused at the limit and 16 MiB, every other at
  the limit. linuxd in a container at its limit would otherwise end at the
  next page it needs, and again each time it is started. The limits of the
  domains above hold for the server as for all. The limit a person set, and
  the `limit_pages`, `memory.max` and *hull*(1) that show it, stay what they
  are; `memory.current` may say more. A process made in a domain that has no
  server charges so until it runs, as Hull can mark linuxd only once it is
  made. linuxd keeps what a container can make it hold well below the
  reserve: the texts being read (4 MiB) and its netlink sockets' answers (1
  MiB, ADR 0621).
- **Settle is a thread flag.** `settle(wait_ns)` of a frozen domain sets
  `SETTLE` (bit 8) in the flags of each thread of the domain and of the
  domains below it. Interruptible waits end through `Thread::interrupted()`,
  which already tests `STOP` and `SIGNALLED` and now `SETTLE` too, so every
  such wait ends as a signal ends it, and a new one is refused, at about 80
  call sites with no change to any of them. The wait fails with
  `Interrupted` and the restart its call asks for. The way back to user
  mode parks a thread that has `SETTLE` without delivering a signal, keeps
  the restart and the end a relative wait keeps for it (ADR 0954), and
  applies the restart only when the thread next runs, as Linux does for a
  call cut short with no handler run. A call so ended runs again, or fails with EINTR, as each does on
  Linux after SIGSTOP and SIGCONT. Refusing a new wait is what keeps a
  thread that an event woke from sleeping again for good.
- **Settle reports** whether every thread of the domain and below, the
  server's aside, is parked, new (never run), stopped for job control or
  gone, polling every 1 ms as the freeze does, up to `wait_ns`, and how
  many threads are not. It is `invalid_argument` for a domain that is not
  frozen, and with detail 1 for one the caller is in. A thaw clears the
  flag. A signal sent to a parked thread wakes it to look whether it may go
  on; its flag `PARKED` (bit 16) stays set, by which it counts as parked, so
  that a save at that moment does not fail.
- **linuxd has no interrupt message, as it never waits.** A call that
  would wait is answered as a non-blocking one is (`linuxd/src/serve.rs`).
  A signal already cuts short a call still in the endpoint's queue
  (`user/linux/forward.rs`), and a call linuxd has taken runs to an
  answer that comes at once. Settle does the first the way a signal does
  and lets the second finish as a brief wait.
- **Waits that do not look at the flag are brief:** fork's wait for the
  pages it lends, the disk queue, the build of a network space, and the
  kernel's netlink request for a link. Settle waits them out.
- **`process_of`** (method 22) gives the caller a capability, with the read
  and control rights, to a process of the domain or below by its machine
  number, which radix-number-space(2)'s `list` gives; ADR 0954.

## Verification

`kernel/radix/tla/Settle.tla` models threads in user mode, in the kernel,
asleep, briefly waiting, in a forwarded call, parked or gone; a server that
takes, works on and answers calls; and freeze, settle, report and thaw. The
invariants are `SettledStill` (a settled domain has every thread parked or
gone), `RunAgainDidNothing` (a call that will run again had no effect, so
it cannot do its work twice) and `ParkedIsWhole` (no parked thread has a
call in flight); `SettleEnds` (a settle of a domain that stays frozen is
reported) is a property. Fairness is weak on settle's steps, which the
kernel does in one pass over the threads.

| Configuration | Threads | Distinct states |
| --- | --- | --- |
| `Settle.cfg` (CI), thaw included | `a`, `b`, two calls each | 10,539 |
| `SettleEnds.cfg` (CI), no thaw | `a`, `b`, two calls each | 8,667 |
| By hand, safety | `a`, `b`, `c` | 605,043 |
| By hand, liveness | `a`, `b`, `c` | 455,841 |

Each rule is needed. With a new interruptible wait allowed while settling,
`SettleEnds` breaks (a thread sleeps again for good); with settle taking
back a call the server has already taken, `RunAgainDidNothing` breaks;
and with the freeze holding the server, `SettleEnds` breaks. A fourth
rule, that the server tells a thread's call to give up, is not in the
model: linuxd never waits.

## Linux, and where Dukovo differs

Dukovo matches Linux in what a program sees: a call cut short by the stop
runs again or fails with EINTR as signal(7) says, and a thread that
slept in a call needs no signal handler to run. It differs in these ways:

- **No signal is queued or delivered.** Settle wakes a wait as a signal
  does but leaves nothing pending, so a program's handlers do not run.
- **A call linuxd has taken finishes** and does not give up, where a FUSE
  server may be sent an INTERRUPT. linuxd's answers come at once.

## Consequences

- A checkpoint reads parked threads whose state is whole.
- A container that has used all its memory still has its `/proc` and its
  netlink sockets, and may use 16 MiB of the machine more than its limit
  says, all of it linuxd's.
- A paused container's linuxd runs, so `/proc` reads of a paused
  container's files can be answered while it is paused.
- A thread that cannot be settled in the time given (a brief wait that
  does not end) is named by count in Hull's message, and the container is
  thawed.
