<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0668. The kernel says where each processor and card sits and the power a processor uses

- Status: Accepted
- Date: 2026-12-22

## Context

A two-socket server's administrator asks questions a desktop never raises:
is the memory of both processors filled the same way, which processor is a
network card wired to, did a card get the lanes and the speed it can use,
which processor corrects errors, and how much power each one draws. The
Hardware page had one line for the processors together and could not answer
any of them.

The kernel knew most of it and did not say it. It places every CPU by
package, core and NUMA node for its scheduler, keeps memory by node, and has
each PCI function's NUMA node (ADR 0660), but `/kernel` showed neither
the CPUs' places nor the nodes. The driver of a PCI function was shown for
network cards only; `hardware devices` guessed a disk controller's from
its class. The speed of a PCIe link, which tells a card in a slot too narrow
for it, was not read at all. And the processors count the energy they use in
registers the kernel did not read.

## Decision

- **Linux's files, where Linux has them.** `cpu<n>/topology`,
  `cpu<n>/microcode/version`, `devices/system/node`, `class/powercap`, and a
  PCI function's `driver`, `current_link_speed`, `max_link_speed`, their
  widths and a bridge's bus numbers have Linux's names, places and formats,
  so ported tools (node_exporter, hwloc, lspci) read them unchanged. A file is
  there only where the hardware has what it says: no `powercap` without a
  counter, no link files on a function integrated in the root complex.
- **A driver is recorded where it takes a function.** Each driver says so
  once its setup succeeded, by its crate's name (`radix-nvme`), as
  `/kernel/class/net/<name>/card` already names the network drivers. A
  function no driver took, or whose setup failed, has no `driver`. This is
  only the name: which driver takes which device is not changed by it.
- **The link is read when asked.** A link may be trained again while the
  system runs, so its speed and width come from the function's registers
  at each read, through the mapping the PCI scan made.
- **One CPU of each package reads its energy counters,** at most every 100
  ms, however many ask. Intel's processors and AMD's from family 17h on
  have the counter in registers of their own; one that cannot be read, or
  that stands at 0, means there is none, as under most hypervisors. Intel's
  also count the cores, the graphics, the memory and on laptops the whole
  platform apart, which are shown below the package as Linux shows them.
- **`energy_uj` is the administrator's alone.** Read often enough, it gives
  away what a processor works on, down to keys (PLATYPUS, CVE-2020-8694),
  which is why Linux closed it. Services that show power run as root and
  publish watts over a minute, which say nothing of the kind.
- **Processor errors are counted by package,** by the CPU whose machine-check
  banks reported them or whose APIC ID the firmware's record names, in
  `/kernel/ras/counts`, beside the memory devices.

## Consequences

- hardware(8), metricsd(8) and the console can show each socket, its memory,
  its cards and its power, and say when a card runs below what it can do.
- `hardware devices` says the driver of every PCI function, or that it has
  none, and no longer guesses from the class.
- Reading the energy interrupts one CPU of each package, for some
  microseconds.
- A card left to a program (ADR 0341) has the driver `program`, as its
  `card` file says.
- The kernel keeps the counts and the energy of the first 16 packages, twice
  as many as the largest x86-64 machines have.

## Alternatives considered

- **Names as Linux's drivers have them** (`nvme`, `igb`). They would promise
  Linux's modules and their settings, which are not there, and the network
  cards' `card` files already give the crates' names.
- **`energy_uj` for everyone, at a coarser grain.** Averages over seconds
  are thought safe, but no published limit says how coarse is enough, and
  nothing but root's services needs it.
- **Reading the nodes from the firmware's tables in programs.** The kernel
  has already read them, checked them and merged what they get wrong; a
  second reading could differ from what the scheduler uses.
