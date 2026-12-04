<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0963. An installed system moves from GRUB after one start through BootNext

- Status: Accepted
- Date: 2026-12-04

## Context

Every installed 1.x system on a UEFI machine starts through GRUB at
`EFI/BOOT/BOOTX64.EFI`. Dukovo's boot manager (ADR 0960) replaces it, and
the replacement has to reach machines that are already running, with no
person at the console and no way to know beforehand what each firmware
does with a new boot entry. A firmware that cannot start the new loader
would leave a machine that does not start at all, which an update must
never cause (ADR 0450).

Release 1.1 writes no slot folder on the EFI system partition (ADR 0962),
so a machine that updates from 1.1 to 1.2 holds a release in each slot
only after its second update, and a boot manager started over a slot
that has no startup image has nothing to start.

## Decision

- **The system moves by itself, after a start is seen through.** The
  health check (ADR 0453) calls the move once a start of the running
  release is seen through, with the stage's lock held, when all of these
  hold:
  1. The machine started with UEFI, and GRUB started it: the kernel's
     command line has no `loader=dukovo`.
  2. Every slot that exists holds a startup image, `startup/dukovo.efi`.
     A machine updated from 1.1 to 1.2.0 keeps GRUB until its next update
     proves itself, since the slot it left holds no startup image. A stage
     refuses an older release, and Rescue and Repair startup follow the
     running release, so after the move no slot holds a release without
     one.
  3. No earlier try of the move gave up for this version of the boot
     manager (`/system/state/boot/move`).
- **Everything is written first, and none of it changes what starts.**
  The move writes both slots' folders (ADR 0962), `boot/grub/start.env`
  from the root's UUID and the console, machine flags and timeout of
  `grub.cfg`, and `EFI/Dukovo/boot.efi`, on every partition, and reads each
  file back. GRUB stays at `EFI/BOOT/BOOTX64.EFI`.
- **One start goes through the boot manager, by `BootNext`.** The move adds
  the firmware entry "Dukovo" for `\EFI\Dukovo\boot.efi`, not in
  `BootOrder`, and sets `BootNext` to it. The next start alone goes through
  the boot manager; any start after goes back to `BootOrder`, which still
  starts GRUB. A firmware that refuses the entry or never starts it costs
  one start, and the next goes where it always went.
- **A start the boot manager sees through keeps it.** The first start seen
  through with `loader=dukovo` puts the entry first in `BootOrder`, deletes
  the firmware's other entries named "Dukovo" (an earlier install's, or
  the one that started GRUB's fallback path, which would show twice in the
  firmware's menu), and replaces `BOOTX64.EFI` with the boot manager, by
  the two steps that keep it current (ADR 0962).
- **A start GRUB sees through after the try gives up.** It means the boot
  manager did not start on this computer. The move records the version in
  `/system/state/boot/move`, deletes the unused entry, says so once in the
  log of `sysupdate`, and does not try again until a boot manager of a
  newer release comes. `boot-setup status` shows it. GRUB keeps starting
  the machine and updating it as before.
- **A computer whose variables cannot be written moves at once.** Some
  clouds and virtual machines have a store that is read only, and the
  kernel cannot add an entry or set `BootNext` there. The move then
  replaces `BOOTX64.EFI` directly, after everything it writes first has
  been read back.
- **`boot-setup` is the one code path.** `boot-setup put`, `slots` and
  `settings` write what the move writes, and the installer, Repair startup
  and the move all call them, so the three write the same files in the
  same order, the boot manager last, so that a stop part way never leaves
  an entry or the fallback path starting a boot manager with nothing to
  start. `boot-setup status` says what started this system, where the move
  is, the firmware's entries that start the boot manager and what each
  partition holds.

## Consequences

- The move costs a machine one start through a loader that may not work,
  and that start is the one with the usual safeguards: the slot's try is
  counted before it starts, and a failure falls back (ADR 0960).
- A machine whose firmware ignores `BootNext` is not stranded and not
  moved. A newer release of the boot manager tries once more.
- The install stick carries the boot manager at its own
  `EFI/BOOT/BOOTX64.EFI`, so a machine whose boot manager is gone can be
  repaired from the stick: Repair startup puts it back
  (dukovo-install(8)).
- BIOS machines never move: GRUB stays.
- The health check, which makes the move, holds the platform capability
  (`admin.hardware` in its service file) for the firmware's variables,
  and writes the move's state in `/system/state/boot`.
- A machine that moved has the boot manager at both paths and one entry,
  "Dukovo", first in the firmware's order. Another operating system's
  entries are left as they are.
- The boot tests `boot-manager-move` and `boot-manager-move-refused`
  start the move and its give-up on QEMU, and the host tests of
  `keep_boot` take every step with variables that refuse writes. QEMU has
  no firmware that refuses them: OVMF keeps the writes to a read-only
  variable store in memory, where they last until the machine is turned
  off. What only hardware or a cloud confirms is a firmware that refuses
  `BootNext` or every variable write.

## Alternatives considered

- **Replace `BOOTX64.EFI` in the update.** Every start after it depends
  on the new loader on a firmware nobody has tried it on.
- **Make the boot manager the first entry at once.** A firmware that does
  not start it would fall to the next entry, and a firmware with one entry
  to nothing.
- **Move only when a person asks.** The 1.1 machines that are still on GRUB
  would stay on it, and every step after this one that needs the boot
  manager would need a second way to start.
