<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1245. An app under development says what it was refused, and where in its code

- Status: Accepted
- Date: 2026-12-23

## Context

An app in its sandbox (ADR 0225) that lacks a permission is not told so. A
folder it may not see is not there, a connection fails, and a notification
goes nowhere. The app shows an empty list, and its developer guesses. The
system knows more: it built the sandbox from the permissions, and it saw
each call it refused.

An app that `bundle develop` runs from its developer's folder (ADR 1244) has
somebody who listens. `dukovo run` shows them the permission, what it was
wanted for, and the line of the app's code that wanted it.

The kernel's trace (ADR 0095) shows a process's calls to the process that
started it. As it was, it did not serve this. It recorded every call, which
slows a program that makes many; and it said what was asked, never where in
the program. A call's own address is no answer: every connection of a
program is made from one place in its C library.

## Decision

- **A trace can tell of refusals alone** (radix-trace(2), flag `refused`):
  the calls that failed with an error that a missing right or a missing
  name gives, and requests for memory that is writable and executable. With
  `reached` it also has the first call that went through to each address and
  socket, which says that a permission was used. The kernel makes no record
  and copies nothing for any other call.
- **A record of a refused call can carry its caller** (flag `caller`): the
  instruction, stack and frame pointers, the files mapped to run, and up to
  16 KiB of the stack, in the form of a crash record's. Only the first
  refusal of each kind has it, told apart by the method, the error, the
  instruction and stack pointers and the first text or address it was given,
  and 1,024 in one trace. These three registers are all that the unwinder of
  problem reports (ADR 0531) follows.
- **Only a process's maker may ask for callers, and only before it runs.**
  radix-process(2) gains `trace_new`, which traces a process that the caller
  made and has not started, from its first call on, and which alone takes
  the flag. `trace`, which any ancestor may use on a program that runs,
  refuses it.
- **The runner unwinds, outside the sandbox.** It holds the app's program
  open, reads its `.eh_frame` and names as reportd does, and takes the stack
  for what it is: bytes the app wrote. The app is given nothing and does
  nothing. The result is addresses of the program's file, which mean the
  same on the developer's computer, where the program with its lines is. Of
  the files that the record names it opens those of the system below
  `/system` and no others: the app has its own view of the files, and a path
  in it is another file to the runner.
  `dukovo` finds the file and line there, and passes over the system's and
  the crates' code to the first line below the app's own folder.
- **The permission comes from the sandbox's own table.** Each permission of
  `permissions::LIST` is given alone to the function that makes a sandbox's
  contents, and what the sandbox then has more is what the permission opens.
  A refused call that falls in none of these is never said: programs look
  for much that is not there. A missing file is a refusal only if the person
  has it outside the sandbox. A permission that the manifest asks for and
  the person refused is marked so, and `dukovo` gives no advice on it.
- **What cannot be seen is said to be unseen.** For each permission whose
  lack or use shows in no call, one table has the reason, and a test holds
  that every permission is in one or the other. A permission whose use does
  not show counts as used, so that nobody is told to remove what an app
  needs. So does every permission the app has when its run was not seen
  whole: one that nobody could follow, one with records that the kernel
  lost, and one whose last calls were not judged in time.
- **An installed app is never followed.** Its run has no `Developed`, the
  one value that everything here starts from. Neither is an app under
  development that nobody listens to.
- **An app under development has the way to notifyd only with
  `notifications`.** An installed app has it either way, and notifyd takes
  what it sends (ADR 1210). The developer hears of the missing permission
  before the app is anybody else's.

### Why the stack is shown to nobody new

`ptrace`-like rights are what it takes to read a process's memory: on Radix,
control of the process. A process has control of one it made until it
starts it, and in that time writes its memory, chooses its program and
gives it each capability it holds. `trace_new` takes the same right in the
same time. So whoever is shown the stack could have run any program there,
one that sends its stack to them too, and learns nothing that it could not
have had.

That argument holds for that process and that person, so the kernel stops
where it stops:

- the children the process makes have no such part in their records;
- the process itself has none once it acts for another user than its maker;
- one that is running cannot be given such a trace, by its maker either, as
  others may have handed it their secrets since. One that starts while it is
  given the trace leaves it again before anybody could read it.

## Consequences

- A call that goes through costs an app that is followed a reading of the
  clock, two looks at a lock and the copy of its arguments: by the code,
  some tens of nanoseconds. A refusal costs about a microsecond, and one with its
  stack about ten, at most 1,024 times. An app that makes 100,000 calls a
  second is slowed by under one percent. These are estimates from what the
  code does, not measurements.
- The runner reads the trace on a thread that does nothing else, so an app
  waits for it only when 4,096 refusals wait to be judged.
- An app that has no permission for the network at all is refused its
  socket, before it says where it would connect. The news then has `open a
  network connection` or `look up a name on the network`, with the right
  line and no address. It has the address and port, and the name when the app
  looked one up just before, when the app may reach the local networks but
  not beyond, or the other way round.
- What such a socket was for shows only in who made it. A `TcpListener` of
  Rust's is `network.listen`; anything else is `network.outbound`, which
  most apps want. One that wanted the local network, or that listens
  otherwise, hears of `network.outbound` first and of the right one at its
  next refusal. When the person refused the app a permission of the network,
  that explains the socket, and nothing is advised.
- An app writes its own stack, so it can lie to its developer about where a
  call was made, and about nothing else: the permission comes from the
  call.
- Files opened with a permission are not told of, so `files.*` and
  `devices.*` count as used. So does `clipboard.read`: the window server
  does not offer the clipboard to an app that may not read it, and does not
  tell the runner when one that may does.
- Linux programs are not followed, since what they ask passes no traced
  call (ADR 0625).
- The boot test `sdk-advice` runs an app that is refused each thing, checks
  each permission, count and place, and checks that an installed app is not
  traced and that the kernel shows a stack to no other than it says here.
