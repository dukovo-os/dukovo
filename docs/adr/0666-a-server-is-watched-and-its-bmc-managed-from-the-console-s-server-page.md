<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0666. A server is watched and its BMC managed from the console's Server page

- Status: Accepted
- Date: 2026-12-01

## Context

The kernel talks to a server's BMC through IPMI (ADR 0661), keeps one record
of the hardware's errors (ADRs 0662 and 0663) and drives its RAID controller
(ADR 0664). bmc(8) reads the BMC's sensors, event log, FRU and network port,
and metricsd writes a line to the log for each new entry of the event log.

What an administrator of a rack server does with the BMC itself still meant
its own web page: give it an address, add an account and change the maker's
password, set the next start to the firmware's setup, cap the power, set the
asset tag, clear a full event log. Nothing in Dukovo drew the server as it
stands in the rack (its bays, slots, supplies and fans), what it draws and
what that costs, or which firmware each part runs. A person who may not
administer the machine should still see its health, and should not need the
BMC device to do so.

## Decision

- **The page is one read as the person.** `hardware server --json` gives the
  whole picture: the BMC's snapshot that metricsd writes every minute
  (`/system/live/metrics/bmc`: the sensors, supplies, fans, power, the
  newest 200 entries of the event log and how full it is, the identify
  light), the machine and its bays, slots and ports from the firmware's
  tables and the kernel's files, and server.toml(5). It runs as the person,
  so a person who may use the console sees it all, and it never opens the
  BMC's device. `hardware firmware --json` lists the firmware each part
  runs, where it was read. The page reads both again every minute. A
  machine with no BMC gets one line that says so.
- **An administrator reads the BMC itself.** Its network settings and clock,
  its accounts, its FRU with the serial numbers, its power reading and
  limit, and the next start are read live through bmc(8), elevated, when
  the console is unlocked, and are not in the snapshot.
- **Each change is a command, shown and logged (ADR 0515).** The next start
  (`bmc boot next`), the identify light for a length or until turned off,
  the BMC's address (static or DHCP), its clock, a reset, its accounts
  (add, password, on, off), the power limit and the asset tag through DCMI,
  and clearing the event log are bmc(8)'s; where the server stands and what
  its electricity costs are `hardware server set`'s. Each has an undo
  where one exists: the next start back to none, an added account turned
  off, an account turned on or off back again.
- **The next start survives the restart.** The boot flags are set with the
  "valid past the 60-second timeout" bit (IPMI boot option parameter 3, bit
  3), so a restart from the console that takes longer than a minute to
  reach the firmware still starts where it was asked to.
- **An address is checked before it is kept.** With `--check` (the console's
  default), bmc asks the BMC at its new address for up to two minutes and
  puts the old settings back when it does not answer, so a wrong address
  does not cut the server off. The person may turn the check off for an
  address this machine cannot reach. An address that already answers and is
  not the BMC's is refused before anything is written, and a change that
  fails part way or is stopped by a signal is undone, with or without the
  check.
- **A password goes only to the BMC.** bmc reads a new password from its
  input, never from its arguments; the console sends it only in the body
  of the change and keeps nothing; the buffer is wiped once sent. A name
  is 1 to 16 printable characters, and a password 1 to 20: up to 16 bytes
  it goes in IPMI's 16-byte form, and longer in IPMI 2.0's 20-byte form.
- **The maker's password is found and named.** `bmc users` tries the maker's
  factory password once, for the maker's own account only (root on a Dell,
  ADMIN on a Supermicro, USERID on a Lenovo), with IPMI's test operation,
  which changes nothing. An account that still has it is flagged in the
  list and on the page, with the way to change it.
- **Clearing the log keeps a copy.** `bmc events --clear --keep FILE` writes
  the entries to the file before it erases the log, reads the log again if
  it gained entries meanwhile, and leaves the log as it was when the copy
  cannot be written; the console keeps it in
  `/system/state/hardware/bmc-events-cleared.json`. The lines metricsd wrote
  of the entries stay in the log (ADR 0667).
- **An event is said in a sentence.** Each entry of the event log carries
  `said`, a plain sentence built from its sensor type and offset ("A power
  supply failed (PS2 Status).") where the specification gives one, and
  metricsd's line and the page use it; the entry as the BMC recorded it is
  kept beside it.

## Consequences

- A server is managed from the console without the BMC's own web page for
  the everyday tasks, and each of them can be typed as the command the
  console shows, or written in Ansible.
- The snapshot is up to a minute old. A change reads the BMC again before
  the page draws it, and the probe of a change compares what bmc(8) reads
  live, never the snapshot.
- A BMC that counts failed password tests toward a lockout counts the one
  test of the maker's password per `bmc users` run, and only for the
  maker's account.
- What IPMI does not tell (a supply's rating, a network card's firmware,
  the BMC port's speed, stacked power) is not on the page until a driver
  or Redfish gives it; each is a row in docs/deferred.md.

## Alternatives considered

- **Redfish instead of IPMI.** Every server BMC Dukovo targets speaks IPMI
  over the in-band KCS interface the kernel already drives, with no
  network, account or certificate; Redfish needs the BMC reachable over
  the network from the host and an account on it.
- **The page reads the BMC live for everyone.** It would give
  /devices/ipmi0 to every person who may use the console, and many pages
  open at once would each poll the BMC, which answers slowly.
- **Keep the cleared entries in the journal.** The entries are already
  lines of the log; a file holds the whole log as the BMC recorded it, in
  one place, readable by root.
