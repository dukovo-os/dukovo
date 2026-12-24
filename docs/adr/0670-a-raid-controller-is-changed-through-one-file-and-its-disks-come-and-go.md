<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0670. A RAID controller is changed through one file, and its disks come and go

- Status: Accepted
- Date: 2026-12-22

## Context

ADR 0664 drives MegaRAID controllers and shows what they have. Changing
one (making a volume, replacing a disk, taking in the disks of another
machine) still means restarting the server into the controller's own setup
screen, and a volume made there, or a disk plugged in, was a disk from the
next boot only.

The changes are DCMDs, as the questions are. A wrong one loses data: the
firmware deletes a volume that is mounted and takes offline the last good
copy of one if it is told to. Broadcom's own tool sends frames through an
ioctl that takes any opcode.

## Decision

- **One file takes the changes.** `/kernel/raid/<n>/control`, mode 0600 and
  root's, takes one request in a write: a verb and TAB-separated
  `key=value` fields, as the record files beside it have (radix-sysfs(5)
  lists them). The write ends when the controller has ended the change, and
  fails with an error if it was not made. The same handle then reads the
  outcome: what was made, or the reason in words. Each open has its own
  outcome, so two programs do not read each other's.
- **The kernel builds every command (ADR 0157).** A request names a change,
  never an opcode or a frame. `radix_megaraid::change` reads it, asks the
  firmware about the disks and volumes it names, refuses what would do
  harm, and builds the command, whose sequence numbers the firmware checks
  against a change made in between. It is refused to delete a volume or
  give up a disk that the machine uses, to take offline a disk that a
  volume needs, to build with a disk that is in use, foreign or of another
  kind, and to spin down a disk at work. One change holds the controller's
  management channel from its first question to its last command.
- **A request says what was seen.** A target number or a device ID passes
  to whatever takes the place next, and a person may take minutes to type
  a name. So a request to delete a volume can carry its name and size, and
  one that changes a disk its serial number, as `volumes` and `disks` show
  them. The kernel compares them with what the firmware says at that
  moment. `storage raid` sends what it read before it asked, and the
  console's actions pass what the page showed (`--size`, `--serial`).
- **Asking for confirmation is for the programs people use.** `storage raid`
  and the console have the volume's name typed before it is deleted; the
  file does as it is told.
- **Only commands that open drivers document are sent.** FreeBSD's and
  OpenBSD's drivers give the numbers and layouts of all of these. None
  gives the ones that start a consistency check or a copyback, so there is
  no request for them.
- **The kernel's disks follow the controller.** After a change, after a
  burst of events that may have changed them, and every five minutes, the
  kernel asks for the volumes and passed-through disks there now. A new
  one becomes a disk and has its partitions read. One that is gone fails
  its requests, leaves `/devices` and gives its `sd` letter back, as a USB
  disk that is pulled out does (ADR 0163). A target whose serial number is
  another now is another disk. If the controller does not answer, nothing
  is taken away, and it is asked again after 5 seconds, then less and less
  often, whether or not a task runs. A write to `control` returns after this, so its outcome
  names the new disk.
- **`/kernel` is no longer mounted read-only.** Its other files are
  read-only themselves and its folders refuse a change, so that a write to
  them still fails with EROFS, and services and apps still see all of it
  read-only.

## Consequences

- `storage raid` and the Storage page change a controller while the server
  runs, and a disk that is replaced or added is used without a restart.
- QEMU's models answer most changes with success and change nothing, and
  send no events. The checks, the commands and the outcomes are tested
  against a model of the firmware that keeps disks, arrays and volumes; the
  `megaraid` boot test covers the file. The commands' effect on a real
  controller is for the lab's tests.
- A volume that grows keeps its old size as a disk until the next boot.
- A new kind of controller needs its own `change`, and can keep the file's
  language.

## Alternatives considered

- **A passthrough ioctl, as Linux has.** Any program that is root could
  then send any frame, and the checks would be each program's to make.
- **A file for each setting, as Linux's sysfs has.** Making a volume takes
  a dozen values at once, and a value written has no place to say why it
  was refused.
- **A capability with typed calls.** The controller's state is already text
  in `/kernel/raid`, which scripts read; one more file lets the same
  scripts change it.
- **Taking a disk away only when nobody uses it.** It is gone whatever the
  kernel says, and a mount that hides it fails later and further from the
  cause.
