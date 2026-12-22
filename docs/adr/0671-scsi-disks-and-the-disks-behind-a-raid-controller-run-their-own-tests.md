<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0671. SCSI disks, and the disks behind a RAID controller, run their own tests

- Status: Accepted
- Date: 2026-12-22

## Context

A disk can test itself while it is used: a short test of a minute or two,
and an extended one that reads every block. `SELF_TEST` (ADR 0488) starts
and follows these on SATA and NVMe disks. A server's disks are mostly SAS
disks, or sit in volumes behind a RAID controller, where the kernel has no
block device for them at all.

## Decision

- **SCSI disks answer `SELF_TEST`.** `radix_scsi::selftest` starts and
  aborts the background tests with SEND DIAGNOSTIC and follows them with
  REQUEST SENSE, whose sense data count a running test's progress, and with
  log page 0x10, whose first 512 bytes are the log handed on
  (`HEALTH_SCSI`). The time an extended test takes is the disk's own, from
  its mode or INQUIRY data. The disks of every SCSI adapter that shares the
  block queue answer it.
- **A SATA disk behind a SCSI layer is a SATA disk.** It takes the SMART
  commands AHCI sends, wrapped in ATA PASS-THROUGH(16), and answers with
  the same log. One function serves both, so they cannot come to differ.
- **A disk behind a RAID controller has a file.**
  `/kernel/raid/<n>/test/<device id>`, root's, reads `SELF_TEST`'s answer
  for a member disk, a spare or an unused one, asked through the firmware's
  pass-through each time it is opened. A test is started and stopped by the
  `test` request of `control` (ADR 0670), since the disk may be at work in
  a volume.
- **What a disk would refuse is not sent.** A disk that keeps no log of its
  tests is said to run none. A second test while one runs is refused as
  busy, and nothing is aborted when none runs.

## Consequences

- `diskhealth`, `hardware test` and the console's Storage page test every
  disk of a server by the same names they show its health under,
  `raid0:bay4` for a member disk.
- An extended test of a member disk slows the volume while it runs, as the
  controller's own patrol read does. The console starts one disk of a
  volume at a time.
- QEMU's SCSI disks keep no log, so only the refusal is tested on a
  running kernel; the commands and the logs are tested against bytes laid
  out by hand.

## Alternatives considered

- **Start a member disk's test through the file that shows it.** Reading
  and starting would then have different rights on one file; every change to
  a controller's disks goes through `control`.
- **Leave member disks to the controller's patrol read.** It reads the
  blocks but does not run the disk's own test of its heads, motor and
  memory, and it says nothing of a disk that is a spare or unused.
