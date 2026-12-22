<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0866. A runner brings its app's socket to each window server in turn

- Status: Accepted
- Date: 2026-11-29

## Context

A sandboxed app has no path to the desktop's socket. Its runner makes
a listening socket of the app's own and hands it to windowd, with the
app's ID and its clipboard grant, on a connection it keeps for the
run; windowd listens there, and whatever connects is that app (ADR
0841).

The runner handed the socket over once, as it started the program.
When `desktop` started the window server again (ADR 0847), the
runner's connection ended with the old one, and nothing told the new
one of the app. Its program lost its windows, as every program does
then, connected again to its socket, and waited for an answer that
never came: nothing listened there, and the runner still held the
name. `docs/deferred.md` kept the gap for the first bundle whose
program connects again.

## Decision

- **The runner keeps the app's socket open** beside its connection,
  for the whole run.
- **When the connection ends while the program runs, the runner
  connects again** to the socket for runners, which `desktop` keeps
  through the restart, and hands the same socket over with the same
  line. A connection made before the new window server listens waits
  there for it, and so does the answer. In a screen session authd makes the
  connection each time the runner asks for one, as only root's are taken
  there (`app-desktop`, ADR 1098).
- **It tries for 30 seconds**, every 250 ms where a try fails at
  once: as long as windowd awaits a session's windows (ADR 0848), and
  as long as the terminal tries (ADR 0865).
- **What the app's programs connect meanwhile waits at the app's
  socket**, which stays open, and is that app to the new window
  server, with the grants the runner names: the same as at first.
- **A runner that finds no window server lets the socket go**, says
  so on its standard error, and waits for its program as before. The
  desktop has ended; the program's next connection is refused at
  once, as it would be had it started without a desktop. So does a
  runner the new window server refuses.
- **A thread of the runner's own waits for the connection's end** in
  `poll`, beside the one that waits for the program, and for the
  run's end with it. Nothing wakes on a clock while the desktop is
  well, and a run that ends is not held up by a window server that is
  being looked for.
- **The thread starts once the program runs.** The sandbox is built
  with descriptor slots the runner holds free; a connection opened
  before they are let go could land in one (the keyring's thread
  waits for the same).
- **The lines are the same as at first** (`display::apps`), authd's among
  them: a window server cannot tell a runner that comes again from one that
  comes first, and need not.

## Alternatives

- **`desktop` keeps each app's socket**, as it keeps its own two,
  and hands them to the new window server itself. The keeper would
  then know the apps, their IDs and their grants, and a run's end
  would have to reach it too; it is meant to know sockets and nothing
  of what connects to them (ADR 0847).
- **windowd writes the apps it listens for into the session's file**
  and listens again by path. The grant would be read from a file a
  person's programs can write, and the socket's name is in a folder
  only the runner can vouch for.
- **The program asks its runner** for a new socket when it loses the
  old. A program in a sandbox has no way to its runner, and should
  need none: it connects again where it connected first.

## Consequences

- A sandboxed app that connects again after an update of windowd has
  its windows back, under its names, as a program of the person's own
  has (ADR 0848). The boot test `desktop-apps` has a bundle's
  program do so.
- A runner holds one more descriptor for the run, and has one more
  thread, which sleeps.
- A grant changed while the app runs still holds from its next start:
  the runner says again what it said first.
- If the desktop ends for good, each runner wakes every 250 ms for 30
  seconds, and then never again.
