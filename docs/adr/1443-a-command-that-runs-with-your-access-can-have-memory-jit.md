<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1443. A command that runs with your access can have memory.jit

- Status: Accepted
- Date: 2027-01-01

## Context

A program may make machine code as it runs only with `memory.jit` (ADR
0624). The capability that gives it is held by a sign-in session, and
gives it to another process, never to the one that holds it. `bundle run`
gives it that way to a confined program, which it starts as its child,
and to a command of a bundle for Linux.

A command that runs with your access, as a compiler or `git` does, has
no child: `bundle` becomes it with `exec`, so that it keeps the process
number, the group and the terminal it was started with. So its bundle
could ask for `memory.jit`, and it was not given.

QEMU is such a command (ADR 1444). It emulates a computer by making
machine code of that computer's, and it reads the disk images and
writes the logs its person names, so it runs with their access.

## Decision

- **A command that runs with your access gets `memory.jit` when its
  bundle asks for it and you allowed it**, under the same question and
  the same record as any other bundle's.
- **`bundle` gives it to itself through a child.** Just before `exec` it
  forks. The child has a copy of the session's capability and one to its
  parent, gives its parent `memory.jit` and ends. The kernel's rule is as
  it was: no process gives it to itself.
- **Where the session holds no such capability**, a bundle that requires
  it does not start and says why, and one that asks for it as optional
  runs without.

## Alternatives

- **The kernel lets a holder give it to itself.** Then any program of the
  session that got hold of the capability could, where now it needs a
  second process, which the kernel's log of it names.
- **The command as a child of `bundle`.** Each shell's jobs, `kill` and a
  script's `$!` would name `bundle` and not the command.
- **QEMU without machine code of its own** (its interpreter, TCI). It is
  some ten times slower again than TCG.

## Consequences

- What the command starts has it too, as `fork` and `exec` keep it (ADR
  0624).
- It is one `fork` more at the start of such a command, and none at the
  start of any other.
