<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1186. `power usage` says which programs use the power

- Status: Accepted
- Date: 2026-12-22

## Context

When a laptop's battery empties faster than it should, one program is
usually to blame, and often one that hardly computes: it wakes a hundred
times a second to look at something, and the CPU never rests. `top`
shows such a program at the bottom of its list. Linux has powertop for
this, which reads trace events that are root's alone and guesses at watts
from a model it calibrates on the machine.

Processors from Intel and AMD count the energy they use. The count is
exact and fast enough that a program that reads it can tell what another
one computes, down to the bits of a key (the PLATYPUS attack, 2020).

## Decision

- **`power usage` counts for ten seconds** and says what the machine drew
  from its battery, what its processors used, how much of the time they
  rested and how often they woke, and then the programs, the one that
  costs the most first: its wake-ups a second, its time on the CPUs, its
  share and what that is in watts.
- **It needs no counter of its own.** The kernel already counts each
  process's CPU time and how often it waited, and each processor's stays in
  its idle states. Anybody may ask.
- **A program's share is an estimate, and is called one.** It is its CPU
  time and its wake-ups out of those of all programs, with each wake-up
  counted as 100 microseconds of CPU time, about what leaving a deep idle
  state and going back costs. A wake-up of a processor that had other work
  counts as well.
- **The battery is counted by its energy** from five minutes on. In
  less time that moves too little, and the power the battery gives at the
  start and the end is taken.
- **The processors' energy is in `/kernel/class/powercap`,** where and how
  Linux has it, so that its tools read it. Only root reads the counters,
  as on Linux since that attack. The counters are read, never written:
  no limit on the power is set through them.

## Alternatives

- **Counting wake-ups in the scheduler,** for each thread that ends a
  processor's rest. It is exact, and it puts a write on the way out of
  idle, the path ADR 0831 made short. The order of the programs is the
  same either way.
- **A model of what each part draws,** as powertop's. Its numbers look
  exact, and are off by half on a machine it was not calibrated on.

## Consequences

- A plugged-in machine whose processors count nothing, or that asks
  without being root, sees shares and no watts.
- The web console's Hardware page shows the same list, as root's service
  reads it.
- The lab's laptop tests write down which programs a build wakes for
  (ADR 1187).
