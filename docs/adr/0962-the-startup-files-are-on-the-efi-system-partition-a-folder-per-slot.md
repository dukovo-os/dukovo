<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0962. The startup files are on the EFI system partition, a folder per slot

- Status: Accepted
- Date: 2026-12-04

## Context

ADR 0451 put everything the loader starts inside the slot: GRUB reads
Btrfs, so a slot's kernel, startup archive and menu appeared at the same
instant as the rest of the slot, and the EFI system partition held only
GRUB, a fixed configuration, the slot state and Rescue. A UEFI program
cannot do that. The firmware reads only FAT, so Dukovo's boot manager
(ADR 0960) and the startup image's stub (ADR 0961) can read nothing from a
Btrfs subvolume, and the files a slot starts from have to be on the EFI
system partition.

Writing files on a FAT partition has costs that a Btrfs snapshot has not:
FAT has no journal, a file written is not whole until its last cluster is,
and the firmware's FAT driver is not to be trusted with writes (it changes
directory entries and caches what it reads). The design of ADR 0451 and
ADR 0452 gives the way to deal with each: the spare slot is built aside and
sealed before anything names it, and nothing that starts a system is
written while a copy of the slot state names the slot.

## Decision

- **Each slot has a folder on every EFI system partition of the root:**
  `EFI/Dukovo/a` and `EFI/Dukovo/b`. It holds `startup.efi` (the slot's
  startup image, `/system/startup/dukovo.efi`), `radix` (the kernel) and
  `archive` (the startup archive), which the image names by hash, and
  `memtest.efi` where the slot has memtest86+. When the slot names a
  firmware set (ADR 0468), it holds `firmware.env`, which gives the set's
  name for the boot manager's titles, and `microcode` where the set has
  CPU microcode, which takes the place of the partition's microcode file.
  Rescue's own startup image is `boot/rescue/startup/live.efi` beside
  Rescue's kernel (ADR 0459), written as it is today. This replaces ADR
  0451's rule that everything the loader starts is inside the slot, and
  the slot's `/system/startup` is the copy that `sysupdate` writes the
  folder from. BIOS machines are not changed: GRUB starts them from the
  slot on the root, as before, until a later step.
- **The stage writes the spare's folder before the state names the
  slot.** `sysupdate stage` writes it after the spare slot is sealed and
  after every copy of the slot state that named the spare has been
  rewritten, and before the write that names the spare as the update to
  try. For each partition it checks the room first, then removes the
  folder, writes each file, and reads each back and compares its SHA-256
  with the release's signed list (the firmware set's list for
  `microcode`; `firmware.env` against the bytes written). A failure stops
  the stage as any other, and the state still names the running slot. The
  folder is written only while no copy names the slot, which is the window
  in which the TLA+ specification already lets the spare change
  (`SlotState.tla`), so a power cut at any instant starts the slot that
  ran. `sysupdate firmware` does the same after its own seal. `unstage`,
  rollback, the health check and `changes bisect` only change the state,
  and the folders are already there.
- **What starts is checked by hash as it loads.** A folder that is
  damaged, whether by a write that went wrong or by a person, stops its
  start: the stub names the file and "damaged", and the boot manager falls
  back to the other slot (ADRs 0960 and 0961). The stage
  checks the same files against the signed list so that this cannot
  happen through an update. A folder whose startup image names files that
  are not beside it is refused by the stage, and shown by the boot manager
  as a slot that is not whole.
- **The start state stays in `boot/grub`.** The two copies of the slot
  state (`state1`, `state2`), the try (`trial`), Rescue's count
  (`rescue.env`), the entry chosen last (`grubenv`), the serial settings
  (`serial.env`) and the choice of one start (`once`) stay at their paths
  in the formats of ADRs 0452, 0459, 0475 and 0481, and the machine's
  start settings join them as `boot/grub/start.env`. A BIOS machine's
  GRUB, the 1.x release in a slot that has not been updated, and the boot
  manager all read and write the same files, so there is one slot state on
  a partition and the TLA+ specification holds as it is. The folder keeps
  GRUB's name for that reason, not because the boot manager is GRUB's.
- **State is written in place, never through the firmware's FAT driver.**
  The boot manager reads files through the firmware's file system, opened
  read only, and writes the env blocks through `fatmap`, which finds each
  block's sectors in the FAT and writes them through Block I/O: the file
  must already exist at its full size, only its data sectors are written,
  and the FAT and the directory are never touched, as GRUB's `save_env`
  writes. A media marked read only, or a write that fails, is a write that
  did not happen, and the boot manager does not start the slot whose try it
  could not count (ADR 0452).
- **The boot manager follows the proven release.** After a start is seen
  through, the health check replaces `EFI/Dukovo/boot.efi` and then
  `EFI/BOOT/BOOTX64.EFI` with the running release's `boot.efi` where they
  differ: the new copy is written beside the old, read back, the old is
  removed and the new takes its name, so one of the two is whole at every
  moment and the firmware has both. Only a release that proved itself
  replaces the boot manager, so the boot manager is never older than the
  previous version it may start.
- **A partition with too little room refuses the stage.** The stage counts
  the room in whole clusters, with the old folder's room counted as free,
  before it removes anything, and stops with `UPD-110`: the EFI system
  partition has so many MiB free, and the slot's startup files need so
  many. Nothing on that partition is changed.

## Consequences

- A slot folder takes about 13 MiB: the startup image about 150 KiB, the
  kernel about 9 MiB without its debug information, and the startup
  archive about 4 MiB. On the 512 MiB partition the guided layout makes,
  two folders, the boot manager twice, Rescue's single copy (about 230 MiB
  with its archive, ADR 0543), GRUB's files (about 5 MiB) and the room for
  the state (8 MiB) come to about 270 MiB. Rescue's switch to a new copy
  needs another 230 MiB, does not fit and is written in place, as ADR 0543
  has it.
- A partition made before this release has the room if the guided layout
  made it. One that is smaller, or that holds other systems' files,
  refuses the stage with `UPD-110` until room is made.
- An update writes about 13 MiB on FAT where 1.1 wrote a few KiB: the
  folder is the one write of an update that is not a Btrfs snapshot.
- A machine updated from 1.1 has no folders until its first stage of a
  release with a startup image, and does not move to the boot manager
  until both slots have one (ADR 0963).
- The folders, the file names inside and `start.env` are promises
  (dukovo-start(5)).

## Alternatives considered

- **Read Btrfs from the boot manager.** A Btrfs driver in the loader is
  code Dukovo would sign, measure and keep correct for every feature of
  the filesystem the root uses, where a FAT reader is a few hundred lines
  that `fatmap` holds.
- **Keep one folder and swap it.** A power cut during the swap leaves no
  start. Two folders, written only while no copy of the state names the
  slot, leave the running slot's folder alone.
- **Move the start state to a folder named for Dukovo.** BIOS GRUB and 1.1
  slots read `boot/grub`, and two places for the state would make two
  states.
