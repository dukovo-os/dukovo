<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0784. A canary is installed in a virtual machine from the signed install stick, written to its machine by the lab, and alone reaches the internet

- Status: Accepted; installs the canaries of [0533](0533-canaries-report-each-hour-and-a-failing-or-silent-canary-holds-the-waves.md) on the lab's machines, and opens the lab network of [0429](0429-real-lab-machines-are-written-fresh-by-a-writer-booted-from-the-lab-network.md) for them alone
- Date: 2026-11-30

## Context

A canary (ADR 0533) takes each release on the beta channel first and
reports every hour; while one is red or silent, the waves wait. It must
run the release as people install it: from the signed install stick,
with the server's root, and no key, account or service of the lab's.
The lab's machines are written with lab images, which hold the lab's
SSH key and settings, and a lab run writes a machine afresh, which would
wipe a canary and its enrollment. And the lab network gives its
machines no gateway and no DNS (ADR 0429), so no lab machine reaches
updates.dukovo.org.

## Decision

- **`./ob lab canary NAME` makes a lab machine a canary.** It takes the
  release the server serves on beta, and its install stick from
  `out/release-images/VERSION` or from the release's GitHub page,
  checked as a tester checks it. It installs it in a virtual machine,
  from the stick's serial console entry, with an answers file typed into
  the live system's shell on the serial port and checked by its SHA-256:
  the guided layout, the machine's name, UTC, and the lab's account with
  the hash of the lab's password. It boots the installed disk, signs in
  on the serial console, and runs `sysupdate channel beta` and
  `sysupdate canary enrol NAME`. It puts the canary on the update
  server's list with the key that prints, as `./ob release canary add
  NAME KEY` does, in place of the entry an earlier install left, because
  the server refuses a report signed by a key that is not listed. The
  lab then writes that disk to the machine, as it writes a lab image,
  and waits until its sign-in shows on the machine's serial console.
  `ob lab canary` then asks the update server until it has the canary's
  first report, which the canary sends once its updater has asked beta
  for updates, and counts it green. It updates dukovo-lab first, as
  `ob lab` does, and stops when the update fails, since the write comes
  last. When this PC has no /dev/kvm, it loads the CPU's KVM module with
  sudo.
  Dukovo Ops' Add a canary runs it in a terminal, where the lab PC's
  sudo and the update server's ask for their passwords.
- **A canary is its machine file's role.** `ob lab canary` sets `role =
  "canary"` and takes the machine out of its pool. dukovo-lab refuses
  every run on a canary but the one `ob lab canary` makes, and leaves
  canaries out of schedules, the fleet view and every pick of machines.
- **The canaries alone get a way out, through the lab PC.** dnsmasq
  names the lab PC a canary's router and Quad9 its DNS server, and no
  other machine's. A service of the lab PC, `dukovo-lab-canaries`,
  loads an nftables table that forwards a canary's DNS, time (NTP and
  NTS) and HTTPS to addresses outside the private and shared ranges,
  masqueraded as the lab PC, and drops everything else the lab PC would
  forward into or out of the lab card. Where a firewall's forward policy
  drops, as Docker's does, it is given a rule that accepts the lab
  card's packets, which the table has filtered. `ob lab` sets this up
  with sudo when a machine file names a canary, and takes it away when
  none does.

## Consequences

- A canary runs the release as published, installed by its installer,
  and takes each beta release as any computer online does.
- The lab reads a canary over its serial console alone: it has the lab's
  account for a person at that console, and no SSH key. The sign-in is
  the last the lab sees there, since a port that holds a sign-in carries
  no log, so whether the canary reports is the update server's to say.
- Making a canary again is the same command; the new enrollment has a
  new key, which takes the old one's place on the server's list.
- From the listing to the first report, about half an hour, the canary
  is not green, and the server holds the waves as it does for any
  canary with no report. A write that fails leaves it so until `./ob
  lab canary NAME` runs again or `./ob release canary remove NAME`
  takes it off.
- The lab PC forwards packets while a canary is enrolled, and the
  canaries' traffic leaves as the lab PC's. The rest of the lab network
  stays closed: no other machine is offered a router, and the table
  drops what it would forward for them.
