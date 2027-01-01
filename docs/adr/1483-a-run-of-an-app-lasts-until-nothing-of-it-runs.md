<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1483. A run of an app lasts until nothing of it runs

- Status: Accepted; amends [0593](0593-a-catalog-or-a-bundles-feed-may-withdraw-a-version-and-machines-leave-it.md) and [1098](1098-authd-starts-every-app-and-every-terminal-of-a-session.md)
- Date: 2027-01-01

## Context

bundled tells each run of an app when a permission that it holds is taken away
or its version is withdrawn, and the runner then stops the app (ADRs 0224 and
0593). The runner found what to stop by who started whom, from the app's first
process down, and followed bundled for as long as that process ran.

An app may start a process that is no longer below it, as every daemon is, and
it may end while others of its processes go on. Since ADR 1481 all of them are
in the run's own resource domain, wherever they are in the tree, so there is
one answer to what belongs to a run.

## Decision

- **What is stopped is the run's domain.** Each process in it gets *SIGTERM*.
  Two seconds later, or once none is left, the runner stops the domain itself,
  which the kernel does at once for all that is in it: nothing can start a
  process that is missed.
- **The run lasts for as long as a process does.** When the app's first process
  ends, whoever asked for it has its exit status at once, and the shell goes
  on. If others are left, the runner stays for them: it lets go of the terminal,
  its streams and its folder, and follows bundled until none is left. Until
  then the app counts as running.
- **The first process's number is given back.** bundled says which app a process
  is by the number of its first process. The runner says when that has ended, as
  another process may get the number while the run goes on.
- **An app started again may leave some of each run.** The runner follows every
  one of them.

A run in a bundle's sandbox that authd did not start, as of a service's or of
root's, is stopped by its domain if it has one and from its first process down
if not, and is followed while that process runs, as before.

## Alternatives

- **End what is left when the app's first process ends.** A command that starts
  a helper to outlive it, as a compiler's cache or git's upkeep, would lose it
  each time.
- **Let bundled stop the domains itself.** It would need a capability to every
  person's domain. The runner has the one it made.

## Consequences

- A command that leaves a helper running keeps its runner too, a process that
  sleeps. It looks at the domain after 20 ms, and then ever less often, to
  every 5 seconds.
- An app whose window is closed can still count as running, when it leaves a
  process.
- `bundle-grants` and `linux-view` check that an app's processes outside its
  tree, and those left by a run that ended, stop when the permission is taken
  away.
