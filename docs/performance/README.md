<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Dukovo against Linux: the published results

dukovo.org's performance page shows how fast Dukovo is against Linux, as
people install it, on the same machines (ADRs 1000 and 1001). This folder
holds what the page shows:

- `rows.toml`: the rows the page shows, in its order and under its
  headings, and those it leaves out, each with the reason. Every row that
  `ob bench` measures on both systems is in one of the two lists.
- `<release>/<label>.json`: the result files of one release, one for
  each machine, named by the machine's public label in lowercase with
  hyphens (`office-desktop.json`, `cloud-virtual-machine.json`), in the
  format below. The page shows the newest release that has any, and
  every release's for the history.

## How a result is measured

- Both systems run on the same machine, in turn: in a virtual machine,
  `ob bench --public` boots Radix and then Linux in each run; on a real
  machine the lab boots Dukovo and the machine's Linux twin.
- The Linux is the generic kernel a default install of Ubuntu 26.04 LTS
  boots, at the release `tools/xtask/src/baseline.rs` pins, with
  Ubuntu's default command line.
- Each side's row comes from the same program on both: the POSIX
  benchmarks of `userspace/posix/bench.c` built for each system, or the
  same static Linux program.
- Every run is kept, and no run is measured again because a row was
  slower. A run is thrown away only when the two sides ran at different
  clocks: the POSIX benchmarks time one dependent add as they start
  (`cpu_cycle`) and as they end (`cpu_cycle_end`), and each time must be
  within 2% of the other side's, as a share of the slower. A run thrown
  away is named in the file with the reason.
- The rows under "Using every core" are the open/close scaling
  benchmark's (`ob bench --scaling`): 1, 4 and 8 workers, and a worker
  for each CPU on a machine with more than 8. The lab measures them on
  its machines; the virtual machine's file has none, as its 2 CPUs show
  nothing of what a machine with many cores does.
- On a real machine, each run boots the machine's Linux and then Dukovo,
  so the two take turns, and both hold the CPUs at their base clock. A
  machine's file is made of every run of the measuring test with the
  release's build: no run is chosen, and one whose test did not finish is
  named with the rest. At least 5 runs must be kept.
- The virtual machine's file comes from the Benchmarks workflow, run by
  hand on the release's commit with `public` set: it runs
  `ob bench --public` on the CI runner and uploads the file as the
  `performance-vm` artifact.

## The result file

JSON, UTF-8. Times are nanoseconds for one operation, or for the unit a
row's `per` names in `rows.toml` (a MiB).

| Field | What it holds |
| --- | --- |
| `format` | `"dukovo-performance/1"` |
| `measured` | The date the runs were measured, `YYYY-MM-DD`, in UTC |
| `machine` | `label` (the class the page names it by, such as "Office desktop"), `class` (`vm`, `desktop`, `workstation`, `server`, `laptop`), `cpu` (the CPU's model, as its maker names it), `cpus` (the CPUs the systems ran on: a virtual machine's, or those Linux's POSIX benchmarks found on a real machine; left out when unknown), `memory` (as "16 GiB") |
| `dukovo` | `version` and `commit` measured |
| `linux` | `distribution`, `kernel` (as `uname -r` gives it) and `packages`, each a `name` and `sha256` |
| `method` | `runs` (how many runs are kept), `clock` (`"host"` when a virtual machine's host sets the CPUs' speed, `"base"` when both systems held the CPUs at their base frequency), `clock_tolerance` (0.02) |
| `clock` | `dukovo_ns` and `linux_ns`: each kept run's `cpu_cycle`; `dukovo_end_ns` and `linux_end_ns`: its `cpu_cycle_end`; in run order |
| `source` | Where the runs can be seen: `ci_run`, the address of the CI run, for a virtual machine's file; `run_ids`, every run the file was made from, kept or not, in order, for a real machine's. Left out when unknown |
| `discarded` | Each run not kept: `run` (its number among every run measured, from 1) and `reason` |
| `rows` | Each row both systems measured: `name` (its name on Dukovo's side), `linux_name` (Linux's operation, only where it differs), `dukovo_ns` and `linux_ns` (each kept run's time, in run order) |

A machine's file never names the machine itself: no maker, model, host
name or serial number. The lab's export refuses a machine whose machine
file gives no public label.

## How the page reads a row

- Each side's number is the median of its runs; the page shows the lowest
  and the highest run beside it.
- The row is "about even" when the two sides' ranges overlap, or their
  medians are within 5% of each other, whichever side's median is lower.
  Otherwise the faster side's lead is the slower median over the faster,
  "1.4x faster".
- Each heading gives how many rows each system leads and how many are
  about even; the page gives no single number across headings.
