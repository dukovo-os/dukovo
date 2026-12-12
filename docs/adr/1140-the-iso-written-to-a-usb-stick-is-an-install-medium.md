<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1140. The ISO written to a USB stick is an install medium

- Status: Accepted
- Date: 2026-12-12

## Context

ADR 0433 made the install DVD a live medium: Spark and the installer
take an ISO 9660 volume labelled DUKOVO_LIVE, but only on an optical
drive's disc. People write ISOs to USB sticks, as they do Linux's,
and the firmware starts Dukovo's ISO from a stick as it starts the DVD.
The live system then started, found no DUKOVO_LIVE partition and no
disc, and the installer stopped with *no disk has a DUKOVO_LIVE
partition, and no drive holds the install DVD*.

## Decision

- **An ISO 9660 volume labelled DUKOVO_LIVE on any disk without
  partitions is the live medium**, as on a disc: Spark mounts it
  read-only and never takes it as the root, and the installer reads the
  release on it, checking every file against the signed list, and never
  offers its disk to install onto. A partition never holds it.
- **The installer names it as the stick it is**: *Remove the install
  stick*, not the disc.
- **`ob run --media usb-iso`** and the boot test *install-iso-usb* start
  the ISO from a USB stick under UEFI.

## Alternatives

- **Only discs, and say what was written.** The message could tell the
  person to write the `.img`, but the ISO already started; refusing it
  then costs a second trip to another computer for nothing.
- **Only removable disks.** Some sticks and USB disks do not say their
  medium is removable, and the release is checked against the signed
  list whichever disk holds it.

## Consequences

- A fixed disk holding the ISO whole is taken as the live medium too. A
  disk like that is one the ISO was written to on purpose.
