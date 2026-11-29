<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0820. A service waits for its work, and its signals wake it through a pipe

- Status: Accepted
- Date: 2026-11-28

## Context

Spark tells a service to stop with SIGTERM and to read its settings
again with SIGHUP (service(8)). Its handler can only set a flag
(`sysapi`'s `Caught`), which the service looks at in its own time. A flag cannot be
waited for: a signal that comes between the look at the flag and the
wait that follows is not seen until the wait ends. So a service whose
work is rare slept a short time, looked at its flags, and slept again:
logforward and brailled every 100 ms, metricsd and wgd every 250 ms,
admind, alertd and reportd every 500 ms, logd, certd and timed every
second. Each had nothing to do almost every time.

A settled desktop with no one at it ran about ten such services. Each
wake brings a CPU out of its halt and puts it back, about 21 µs of a
host's time under KVM, and together they kept the machine at about twice
the time Linux spends at rest beside the same desktop (the
`desktop_idle` row of `ob bench --desktop`, ADR 0724). On a laptop the
same wakes keep a CPU out of its deep idle states.

The signal handler already writes a byte to a pipe if it is given one
(`Caught::wake_through`), which consoled, windowd and wgd poll with
their other descriptors.

## Decision

- **A service waits for what it does next, for as long as that takes.**
  It does not wake to look whether something happened. What it waits
  for is a descriptor in a `poll`, with the time of the next thing it
  has to do as the timeout, and no timeout when nothing is due.
- **Its signals wake it through a pipe** (`systools`' `Wake`). The
  handler writes the pipe, the service polls its read end with whatever
  else it waits for, empties it, and then looks at its flags. A byte
  written before the wait ends the wait at once, so the order of the
  signal and the wait does not matter. A wait that a signal interrupts
  fails once the handler has written its byte, so the pipe is emptied
  after that wait too (`Wake::after`): a byte left there would end the
  next wait with nothing to do, and timed would ask its servers twice
  for one reload. certd, timed, logforward, metricsd, alertd, reportd,
  logd, wgd, brailled and audiod wait so.
- **Another thread wakes the waiter through the same pipe** (a `Poke`):
  a request for a trim wakes logd's writer, and metricsd stops the
  thread of its Prometheus endpoint so.
- **A thread that waits for a time of its own is told when the time
  changes.** alertd's sender waits on a condition for the next message
  that is due, and each change to the outbox tells it. While a message
  waits it looks at least once a minute: the outbox's times are the
  clock's, and a clock that is set forward makes a message due sooner
  than the wait knew. With an empty outbox it waits for as long as the
  outbox stays empty.
- **admind's runtime is told by a thread.** A signal handler cannot wake
  the runtime, so one thread waits on the pipe and notifies the task
  that serves. The task wakes for a signal and for its upkeep, every 30
  seconds, and twice a second only while a terminal has a rule that is
  timed in seconds: an administrator's pane, which ends when its
  session locks, or a socket that takes its output too slowly. The pane
  or socket that first gives the terminals such a rule notifies the task
  as a signal does.
- **Work that is not there is not timed.** wgd runs its peers' timers
  and its handshake limiter only while it has an interface; logd times
  its flush to the disk only while something it wrote is not flushed.
- **A settings file is read when it is used, and a signal says it
  changed.** audiod reads audio.toml before it gives the outputs their
  volume and before a volume key changes it, since audio(1) writes the
  file too, and SIGHUP has it apply a file changed by hand. braille(1)
  sends brailled SIGHUP when it changes braille.toml. Neither looks at
  its file's time on a timer.

## Alternatives

- **Longer sleeps.** A service that looks every ten seconds wakes a
  hundredth as often and takes up to ten seconds to stop or to read its
  settings again, and it still wakes with nothing to do.
- **A sleep that a signal interrupts** (handlers without SA_RESTART,
  and `nanosleep` that fails with EINTR). The signal that comes after
  the look at the flag and before the sleep is the one that is lost.
- **Signals blocked, and taken with `sigtimedwait` or `ppoll`'s mask.**
  It closes the same gap with no pipe. It needs every thread of the
  service to keep the signals blocked, which a library's thread does
  not, and a service that also waits for descriptors needs `ppoll` in
  every such wait; the pipe is one more descriptor in the `poll` the
  service has already, and the handler that writes it is in place.
- **Watching the settings files for changes.** Dukovo's file watches
  (inotify) come with the containers' work and are not in this branch;
  a service that is told by a signal needs none.

## Consequences

- A settled machine's services run when there is something for them to
  do. On the host the desktop's rows are measured on, a second of the
  settled desktop takes 879 µs of the host's time beside 1578 µs for
  labwc on Linux, 0.56 of Linux's time; before, it took 2698 µs beside
  1374 µs, 1.96 of it. What still wakes on a timer at rest is listed in
  `docs/deferred.md`: resolved's look at its files every two seconds
  and netd's at the interfaces every five, which want file watches;
  alertd's question to Spark every ten seconds; and the kernel's own
  look at the removable drives (ADR 0430).
- A service stops and reloads as soon as its signal comes, where it
  took up to a second.
- A file changed by hand takes `service audiod reload` or `service
  brailled reload` to be applied, where the services found it within
  two seconds on their own. audio(1) and braille(1) apply their own
  changes.
- A new service waits on a `Wake` from its first line; a short sleep
  between looks at a flag is a defect.
