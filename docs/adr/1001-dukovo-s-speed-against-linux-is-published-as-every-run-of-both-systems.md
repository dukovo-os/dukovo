<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1001. Dukovo's speed against Linux is published as every run of both systems

- Status: Accepted
- Date: 2026-12-07

## Context

dukovo.org is to show how fast Dukovo is against Linux on the same
machines. `ob bench` already measures both, for the performance gate,
which keeps each operation's fastest run and measures an operation again
while Radix is slower at it (ADRs 0046 and 0107). That suits a gate,
whose question is whether a change made something slower. It does not
suit a published number. A reader expects the typical result, and a
number measured again until it came out ahead is a choice among runs.

Two runs of the lab, a day apart in November, showed how easily a
comparison misleads: in the second, the machine ran its Linux twin at a
higher clock than Dukovo (a CPU cycle took 0.40 ns on Linux and 0.58 ns
on Dukovo), and Linux came out up to 1.8 times faster at rows where the
first run had it slower.

## Decision

- A public measurement keeps every run whole, both systems' numbers from
  it, and publishes the runs themselves: `ob bench --public FILE` for
  the virtual machine (nine runs unless told otherwise), and the lab's
  export for its machines, in one format, `dukovo-performance/1`,
  described in `docs/performance/README.md`.
- No run is measured again because a row was slower. The one run that is
  thrown away is one whose two sides ran at different clocks: the POSIX
  benchmarks time one dependent add as they start and as they end, and
  each time must be within 2% of the other side's. Such
  a run is named in the file with its reason, and another is measured in
  its place, up to twice the runs asked for, after which the measurement
  fails.
- The page takes each side's median and shows the range beside it. A row
  is "about even" when the ranges overlap or the medians are within 5%.
- `docs/performance/rows.toml` lists the rows the page shows and the ones
  it leaves out, each with the reason. A unit test fails when a row that
  both systems measure is in neither list, so no row is left off
  silently. Only rows from the same program on both systems are shown:
  Dukovo's own interfaces against Linux's nearest calls are left out.
- The result files of a release go in `docs/performance/<release>/`, and
  the website reads them from main, as it reads the roadmap.

## Consequences

- A public run takes longer than the gate's three runs, and is made once
  a release, from the release's commit.
- In a virtual machine the host sets the CPUs' speed, and a host whose
  clock wanders fails the measurement rather than publishing it.
- The gate is unchanged: it keeps its fastest runs and its reruns, and
  its verdict is not a published number.
