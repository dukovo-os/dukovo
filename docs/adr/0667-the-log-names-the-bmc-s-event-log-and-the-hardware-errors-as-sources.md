<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0667. The log names the BMC's event log and the hardware errors as sources

- Status: Accepted
- Date: 2026-12-01

## Context

A server's hardware writes to the log in two ways. metricsd reads the BMC's
event log and writes a line for each new entry (ADR 0661): a failed supply,
a fan that stopped, a drive fault. The kernel writes a line for each error
the firmware reports, each machine check and each PCIe error (ADRs 0662 and
0663). A person who wants to see what went wrong with the hardware has to
know that the first are metricsd's lines that start with "BMC event log",
and that the second are some of the kernel's, among its thousands of others.

log(1) narrows by service (`-s`), by program and by `--kernel`. None of these
says "the hardware": `-s metricsd` gives metricsd's other lines too, and
`--kernel` every line of the kernel. The web console's Logs page has the same
filters, in its From menu.

## Decision

- **Two sources.** `log --source bmc` gives metricsd's lines of the BMC's
  event log, and `log --source hardware` gives the kernel's lines of
  hardware errors. A source is a From of its own: it goes with no service,
  program or `--kernel`. logd checks each record against the source asked
  for, so the source is a filter of the read and of the follow, and the
  console's actions (`logs.read`, `logs.read-all`, the follow) take it as
  `source`.
- **A source is a form of line, kept in one place.** A BMC line is a service
  line of metricsd's whose text starts with `BMC event log, record `
  (`logd::BMC_LINE`), which metricsd writes its lines with; the rest of the
  line is `ID, WHEN: WHAT`, the record's number in the BMC's log, when the
  BMC logged it, and what happened. A hardware line is a kernel line that
  starts with one of the kernel's own starts of an error's line (`Hardware
  error`, `Machine check: CPU `, a page taken out of use, a storm of
  corrected errors), or a PCIe error's line, which names a device's address
  after `PCIe: `. A test reads the kernel's sources for the format strings
  of each line that APEI, the machine-check banks and AER log, and checks
  that the source takes every one of an error and none of the others (the
  lines that say how the error handling started).
- **logd marks each record it sends with its source.** A record of one of
  them carries `"source": "bmc"` or `"source": "hardware"` in `log -o json`;
  the kept files do not hold it, so a record of an earlier boot is marked
  too. The console shows a BMC line as the BMC's ("BMC" where the service's
  name goes, what happened as its text) and opens its record number and the
  BMC's time in its details, with the entry as the BMC recorded it when
  the Server page's snapshot still has it; it reads none of this from the
  text itself except through the form above.
- **The console's From menu groups them.** Everything, the machine itself, a
  Hardware group (BMC event log, on a machine with a BMC, and Hardware
  errors), and a Services group.

## Consequences

- A line of hardware trouble is one filter away, from the command line and
  in the console, and an opened line links to the Server page or to the
  Hardware page's errors.
- A change to the start of one of the kernel's error lines, or to
  metricsd's line, has to keep the source's test passing: the test fails
  when a new error line is not taken.
- The follow's request to authd carries the source as a field of its own;
  an older authd refuses a follow with eight fields, and the console and
  authd ship together.

## Alternatives considered

- **A field in each record saying where it came from, written at the
  source.** The kernel's log line has no room for it, and metricsd's lines
  go through Spark's like every service's.
- **Searches saved in the console.** A search on words is a pattern the
  person can change and break, and `log` would not have it.
- **A separate log for the hardware.** It would be one more place to look,
  with its own keeping, and the hardware's lines belong beside the
  services' that they explain.
