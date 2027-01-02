<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1481. An app runs in a resource domain of its own that keeps its signals in

- Status: Accepted; amends [0029](0029-resource-domains-and-out-of-memory-policy.md), [0526](0526-a-process-may-signal-its-user-s-processes-in-its-own-resource-domain.md), [0630](0630-each-person-s-sessions-run-in-a-resource-domain-of-their-own-which-they-may-divide.md) and [1098](1098-authd-starts-every-app-and-every-terminal-of-a-session.md)
- Date: 2027-01-01

## Context

A bundle's sandbox gives its program the files, the network and the devices
that its permissions name. A program also has to do with processes: it lists
them, signals them and shares memory and CPU time with them. ADR 0630 gives
each person a resource domain to divide, and `linux run` and containers divide
it. An app runs in the person's own, with everything else of theirs.

A sandbox should settle the processes as it settles the files: what an app
finds and reaches is its own. An app is also the natural thing to count and to
limit, and an app that runs part of itself with less needs a domain to put
that part in.

A domain alone does not settle what a process may signal. ADR 1098 starts an
app beside whoever asked for it, in the same process group and POSIX session,
so that a shell's job control sees one job, and processes of one session
signal each other (ADR 0214).

## Decision

- **Each run of an app has a domain, `app-N`, below its person's.** N is the
  number of the runner, `bundle run-started`, which makes the domain before
  anything else of the sandbox and keeps every right to it. The app holds no
  capability to it. The runner can make domains below it, with limits of their
  own, for parts of the app.
- **A domain can be enclosed.** `enclose`, a method of
  radix-resource-domain(2), does it for good. From then on no process in the
  domain or below it does to a process outside what `kill`'s rule lets it do:
  signal it, and change its limits, its priorities or its scheduling. Neither
  the session, nor the user, nor the place in the process tree makes an
  exception, and neither does SIGCONT. It also joins no process group that has
  none of its own in it, since a terminal stops a group as one. A call that
  names a process by its number to look at it, or to join a namespace it is
  in, finds none outside; `kill` alone says that it may not.
- **The other way stays open.** For a process in the domain where an enclosed
  one was made, what is in the enclosed one counts as in its own domain. So a
  person ends an app from any of their terminals, as before, and an app reaches
  a part of it that runs in an enclosed domain below its own.
- **`/processes` in an app's view is its domain's** (ADR 0473): the files about
  the machine, and the folders of the app's own processes.
- **A Linux app is the same** (ADR 0625). Its `linux-N` is enclosed, and its
  linuxd gets a root that holds the system's own places and that domain's
  `/processes`, which is what `/proc` lists. A program that `linux run` runs,
  and a bundle's command that runs with the person's access, are the person's
  own and stay as they were.
- **No domain, no app.** Where authd starts a runner and the domain cannot be
  made, the app does not start and the runner says why. A program that a
  service runs in a bundle's sandbox holds no domain to divide and runs in the
  service's, which holds nobody else's programs.
- **A domain without a capability stays in the kernel's table while a thread
  runs in it.** An app can leave a process running when its runner has ended. A
  stop of the person's domain then still holds it, and so does the choice of
  what to stop when memory runs out.
- **More domains.** A script may run many commands of bundles at once. A
  person has room for 1,024 domains below their own, where they had 64, and
  the kernel's table has 4,096 places, 512 of them for services and people,
  where it had 512 and 128.

## Alternatives

- **Never let a signal leave a domain upward.** Services that Spark starts
  share its session and signal each other across their domains, as on Linux.
- **A new session for each app.** It would lose the terminal, and the shell its
  job.
- **Filter `/processes` by who reads it.** Every reader would pay for it, and a
  folder handed to another process would show different things to each.

## Consequences

- An app's threads together get a share of the CPU as one child of the
  person's domain, beside the person's other programs together, rather than a
  share for each thread. A CPU tells 32 domains in its queue apart; with more
  there at once, threads go by their own weights.
- When memory runs out, the kernel still stops all that a person runs, since
  what an app uses counts for its person's domain too.
- reportd names the person for a crash in a run of an app or of `linux run`, as
  for one in the person's own domain.
- A terminal still takes an app for a part of the job it was started in, as on
  Linux: an app that puts a group of its own in front and then reads from the
  terminal stops the rest of that job, which `fg` starts again.
- In a help screen, whose sessions are one level deeper in the tree, an app's
  domain has no room for domains below it.
- An app that lists processes sees its own. The permission to see others,
  `processes.debug`, cannot be given yet.
- A run makes one more kernel object, and the kernel's log says so in a line.
- radix-resource-domain(2) is version 9.
- The `bundle-run` boot test starts one program in the shell's session and one
  in another, and checks that an app finds and ends neither and that the shell
  ends the app; and netgrant, which that app carries, that no call finds its
  parent. `linux-view` checks the first of a Linux app, and the kernel's own
  tests the rule between domains and when one leaves the table.
