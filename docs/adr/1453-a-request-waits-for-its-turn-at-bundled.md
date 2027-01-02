<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1453. A request waits for its turn at bundled

- Status: Accepted
- Date: 2027-01-01

## Context

Each run of a bundle's command asks bundled which bundle has it (ADR
0225). bundled answered 16 connections of people's programs at once, and
told the next one that it is busy and to try again. Nothing tried again:
the run failed.

Dukovo's build on itself (ADR 1445) came to that in the kernel's part. A
build script there starts one Clang for each of 18 C files at the same
moment, beside Cargo's other jobs. Each needs bundled for a moment only,
and the seventeenth failed the build. Any build with more than 16 jobs
would end so on a machine with more processors.

## Decision

- **bundled answers 16 requests of people's programs at once, as before,
  and the next one waits for its turn.** One that is answered takes a
  moment, so a wait is one of milliseconds.
- **A wait lasts a minute at most.** Installs can take all 16 places for
  longer. The request is then answered that bundled is busy, as before.
- **An account has at most 256 requests there at once, and all accounts
  together 512**, those among them that wait for their turn, or for the
  person (ADR 1451). One more is told that bundled is busy. So one
  account's programs cannot keep everybody else's out.
- **Root's requests are not counted and never wait**, as before: authd
  makes one for each run of an app and for each desktop.
- bundled may have 4096 files open, as a request can take two.

## Alternatives

- **bundle(1) tries again.** Every other program that asks bundled would
  have to as well, each with a pause that is too long for a build or too
  short for the machine.
- **Answering all of them at once.** 256 installs at once would take
  bundled's memory, and no build needs more than a few answers at a time.
- **Build scripts start fewer compilers.** They may, but `make -j` and
  Ninja start as many as they are told to, on any machine.

## Consequences

- A build starts as many compilers at once as it likes.
- A request that waits costs bundled a thread and a file.
