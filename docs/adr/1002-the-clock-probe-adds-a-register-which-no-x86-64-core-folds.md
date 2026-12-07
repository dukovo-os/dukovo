<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1002. The clock probe adds a register, which no x86-64 core folds

- Status: Accepted
- Date: 2026-12-07

## Context

The POSIX benchmarks time the CPU's clock with a chain of additions, each
waiting for the one before (`cpu_cycle_cold`, `cpu_cycle` and
`cpu_cycle_end` in `userspace/posix/bench.c`, and `cpu_cycle` in
`serverbench.c`). The lab holds Dukovo's rows to Linux's only when the two
clocks agree (ADR 0557), and a public measurement throws away a run whose
two clocks differ by more than 2% (ADR 1001). Both rest on one addition
taking one clock cycle.

The chain added a constant, `addq $1`. Intel's cores from Golden Cove on
(Alder Lake's performance cores, Sapphire Rapids, Granite Rapids) fold a
chain of additions of a constant as they rename it, several in a cycle,
and how many depends on more than the clock. The first public measurement
of the virtual machine ran on a Xeon 6975P-C: `cpu_cycle` read 0.044 ns,
as if the clock ran at 22 GHz, and 8 of 17 runs were thrown away, Dukovo's
reading 2.2% to 3.7% shorter than Linux's each time. On a core of the same
family, three timings of the constant chain read 0.066, 0.048 and
0.047 ns; a chain that adds a register read 0.27, 0.26 and 0.28 ns, the
clock.

## Decision

- Every clock probe adds a register holding 1 (`addq %1, %0`): a register
  addition is never folded, and takes one cycle on every x86-64 core.
- The virtual machine's measurement made with the constant chain is not
  published: the runs it threw away were thrown away on a reading that was
  not the clock.

## Consequences

- On the lab's machines (Skylake, Skylake-SP and Zen 3) a constant addition
  already took one cycle, so their clock rows read the same as before.
- A Golden Cove or later core, the Precision 3660's among them, now gives
  the lab a clock it can compare.
