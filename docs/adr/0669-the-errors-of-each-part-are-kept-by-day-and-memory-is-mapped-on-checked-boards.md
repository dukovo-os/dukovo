<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0669. Hardware errors are kept by day, and memory is mapped only on checked boards

- Status: Accepted
- Date: 2026-12-22

## Context

The kernel counts hardware errors from the time it starts (ADR 0668 adds
the processors' own). A server's administrator asks whether a memory module
is getting worse, which needs weeks, across restarts. They also ask which
slot to open the case for, and whether the memory is filled well. The
firmware's tables name the slots, but not in any one way that says which
processor, channel or row a name stands for.

## Decision

- **A ledger by day.** metricsd(8) keeps `errors-by-day.json`: for each
  memory device and processor a total, and each local day's count for 400
  days. It is written whole, by rename, when a count grew, and once when
  there is none, so that "none since" has a date.
- **Nothing twice, nothing lost.** The file holds the kernel's counts that
  are already added and the start they belong to. A file in the live
  folder, which a start of the machine empties, says that this start is
  that one. The boot time cannot say it alone: it moves when the clock is
  set. The keys of the hardware errors' alerts carry the same mark.
- **A new module starts at none.** A module's part keeps its serial and part
  number from the firmware's tables, which metricsd reads with the platform
  capability to read only, and begins anew when another is in the slot.
  Locators that two devices share are told apart by their SMBIOS handles.
- **A slot's place only from a checked board.** Which processor, channel and
  row a slot is comes from a table of boards read against the board itself.
  On any other machine the slots are listed as the firmware names them.
- **Advice only where it is known.** A processor with no memory is told from
  the kernel's NUMA nodes on any machine. Empty channels and uneven amounts
  are told on checked boards alone, and are not faults. The advice says the
  share of channels in use as a limit, never as a measured speed.

## Consequences

- hardware(8) and the console can show each module's last 30 days.
- A new board needs a row in the table, checked on the machine or its
  manual, before it gets a map.
- Errors that came while metricsd did not run are added on the day it reads
  them. Those of a start during which it never ran are lost with the
  kernel's counts.
- A damaged ledger is begun again, and its history is gone.

## Alternatives considered

- **Reading slot names by their pattern.** A wrong guess sends a person to
  open the wrong slot.
- **The history's series.** It keeps the minute for two weeks and the hour
  for a year, by UTC, and drops series past its limit; a count that decides
  whether to replace a part wants its own small file. The warning about the
  last 24 hours does use it, as the ledger's days are local dates.
- **A count kept by the kernel across starts.** The kernel would have to
  write to a disk or the firmware's storage.
