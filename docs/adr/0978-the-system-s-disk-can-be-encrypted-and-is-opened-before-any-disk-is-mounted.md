<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0978. The system's disk can be encrypted, and is opened before any disk is mounted

- Status: Accepted
- Date: 2027-01-01

## Context

Dukovo opens encrypted disks (ADR 0975), but the disk it starts from was
plain: whoever takes the computer reads every file. The startup files have
to stay readable to the firmware and the boot manager, and everything that
finds the root finds it by its Btrfs's UUID: the boot manager's entries, the
slot state, updates and Rescue.

## Decision

Encryption of the system's disk is offered at the install and later
(`encrypt system`, ADR 0982). It is off unless a person turns it on.

- **The root partition is a LUKS2 volume and its Btrfs is on the unlocked
  device**, `<partition>-unlocked`. The EFI system partition and Rescue on
  it stay plain. `root=UUID=` still names the Btrfs: a token `dukovo-root`
  in the volume's header says which one it holds, so no startup file
  changes when a disk is encrypted.
- **`unlock-root` opens it.** It is a program in the startup archive, and
  Spark runs it before it mounts a disk, only if one starts as LUKS2 does.
  The archive is mounted on `/system` for it, and unmounted again before
  the root goes there.
  A computer with a plain disk pays one read of each disk. The header is
  not authenticated, so nothing in it can do more than make the start fail
  or ask; only AES-XTS is opened.
- **What opens it:** a passphrase, a recovery key of 48 digits shown once,
  the machine's own key and, if chosen, the TPM (ADR 0979). cryptsetup
  opens it with either of the first two, as typed.
- **A mirror's disks are volumes of their own** that the same secrets open,
  so that one question opens both and either alone starts the system. A disk
  that joins later gets a copy of another's header.
- **Nothing takes the locked partition for a disk.** The kernel and Spark
  pass over a device whose unlocked one is there, and the tools that list
  disks show the unlocked device under its partition.
- **Swap** on such a system is encrypted with a random key made at each
  start, by Spark and by `swapon`, and `swapon` refuses a partition it
  cannot encrypt.
- **Backups leave out** `/system/state/encryption`, and a restore keeps the
  one the machine has.
- **UEFI only.** GRUB on a BIOS computer reads the slot from the root, which
  it could not open. The installer and `encrypt system` refuse with that
  reason.
- Discards are passed on, as other systems do: an SSD stays fast, and shows
  which of its sectors are free.

## Consequences

- A lost computer that is turned off keeps its files to itself. One that
  runs or sleeps has its disk open.
- Rescue, Repair startup and a replaced slot ask for the passphrase or the
  recovery key. A release without `unlock-root` cannot be put in a slot of
  an encrypted disk.
- The startup archive grows by `unlock-root`, built for size, and one
  font, to some 3 MiB. Both are packed (ADR 0939), and the
  `installed-uefi` boot test holds the archive to 3.5 MiB.
- **The archive's memory is given back.** It used to stay where the boot
  loader put it for as long as the computer ran (ADR 0307), which took
  3 MiB from every computer, encrypted or not. Once a disk is `/system`,
  Spark calls `release_boot_archive` of its platform capability
  (radix-platform(2), version 4), and the kernel ends the archive's filesystem and
  gives its pages to the frame allocator. It does so only where nobody has
  the filesystem or a file of it, which the reference counts of its nodes
  say, and refuses with `busy` otherwise. The live system and Rescue run
  from the archive and keep it.
- Growing the disk of a virtual machine takes a restart between the
  partition and the filesystem, as an unlocked device keeps its size.
- Turning encryption off again is not offered: a backup restored to a plain
  install does it, and a second direction would double the cases a power cut
  can leave.
