<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0960. Dukovo's boot manager replaces GRUB under UEFI

- Status: Accepted; the boot manager, the startup images and the memory test are signed for Secure Boot since [0966](0966-boot-programs-are-signed-with-authenticode-in-dukovo-s-own-rust-after-the-three-builds-agree-and-a-signed-release-strips-back-to-ci-s-build.md)
- Date: 2026-12-04

## Context

Since ADR 0008 every Dukovo machine starts through GRUB 2.12, built from
source, which loads the Radix kernel through Multiboot2. GRUB reads the
slot's kernel and startup archive from Btrfs (ADR 0451) and keeps the slot
state in two environment blocks on each EFI system partition (ADR 0452).
That has worked, and it has four costs that grow with release 1.2, which
makes a machine trustworthy from power-on to the running system:

- **GRUB is GPL-3.** Everything else on the start path that Dukovo writes
  is Apache-2.0 OR MIT (ADR 0002). A loader of Dukovo's own can be signed,
  measured and extended without GRUB's license and without carrying a
  fork.
- **Its relocator copies without asking.** GRUB's 32-bit relocator moves
  the kernel to the address its program headers name and does not check
  what the firmware keeps there. OVMF keeps ACPI NVS at 8 MiB, inside the
  range the kernel, linked at 1 MiB, was copied to, so a start overwrote
  memory the firmware still owns.
- **It has no way back from a start that fails.** A file that cannot be
  read, or a kernel that will not load, ends at GRUB's error message and
  a wait for a key. A machine nobody is at stays there. Everything GRUB
  does after a failure is written in its configuration language, where a
  fall back to the other slot cannot be tested on the host.
- **Secure Boot and measured boot need a loader Dukovo controls.** Under
  Secure Boot GRUB's lockdown removes the Multiboot2 loader that Radix
  starts through, so GRUB cannot be used there at all. Measuring what
  starts into the TPM (release 1.2, step 2) and checking each file by hash
  (step 1b's signed startup images) are things the loader does, so the
  loader must be code Dukovo can change.

The menu is a fifth reason: GRUB draws the install stick's and the
installed system's menu in the console's font on a theme (ADRs 0402 and
0505), a plainer look than the rest of the start (ADR 0426). A program of
Dukovo's own draws it as the locked design shows.

## Decision

- **Under UEFI, Dukovo's own boot manager starts every system.** It is a
  UEFI application written in Rust (`x86_64-unknown-uefi`), at
  `EFI/Dukovo/boot.efi` and, as a second copy, at the firmware's fallback
  path `EFI/BOOT/BOOTX64.EFI`. The firmware's entry "Dukovo" starts the
  first; a disk with no entry of its own starts the second. The boot
  manager reads the slot state and the machine's start settings from the
  EFI system partition, shows the start menu when it should, and starts a
  system's startup image with the firmware's `LoadImage` and `StartImage`
  (ADR 0961). It keeps every promise of GRUB's menus (ADRs 0314, 0426,
  0452, 0459, 0460, 0475, 0481, 0501): the quiet start, the entry chosen
  last, the slot state's reads and writes in GRUB's order, the try
  counted before it starts, Rescue and its count of starts not seen
  through, Windows, the firmware's settings, the Troubleshooting entries,
  and the menu on the serial ports. The menu's look, keys and screens are
  ADR 0964.
- **After a start that fails, it starts something else.** What it
  could not start is shown with the reason; ten seconds later the other
  slot starts when it holds a whole release, and after a second failure
  the menu shows with Rescue chosen. No failure waits for a key.
- **The boot programs are a workspace of their own, `boot/`.** `efiapi`
  holds every call into the firmware as safe functions and the hand-off to
  the kernel; `startup-image` and `fatmap` hold the formats and are tested
  on the host (`ob test unit`), and `ob` links them to make the images;
  `boot-manager` and `boot-stub` are the two programs. The decisions
  (`plan`, `menu`, `words`) are a library with no firmware call, one test
  for each rule of GRUB's menus.
- **BIOS machines keep GRUB.** The boot manager is a UEFI program, and
  nothing in it runs under a BIOS. A BIOS machine starts GRUB from the
  boot sector and its BIOS boot partition as before, from the slot on the
  root. Every disk keeps GRUB's files and the slot state in
  `boot/grub`, and the files for the boot manager are written beside
  them on every disk (ADR 0962), so a disk that moves from a BIOS machine
  to a UEFI one, or the other way, still starts.
- **`efiapi` is part of the trusted computing base, and ADR 0730 is
  amended.** The boot programs reach the firmware through `efiapi`'s safe
  functions as programs reach the system through `sysapi`: it is the only
  crate of `boot/` that may use `unsafe`, for the firmware's calls
  (function pointers the firmware gives, tables it lays out), the
  processor's own instructions and the assembly of the hand-off to the
  kernel. Every other crate of `boot/` starts each of its targets with
  `#![forbid(unsafe_code)]`. `tools/xtask/src/unsafe_code.rs` lists
  `efiapi`, and the coding standard's list of crates names it with this
  reason.
- **Dukovo has a vendor GUID for its UEFI variables,**
  `96c96c7b-f041-4575-9b13-5ab2e0f528ae`. The boot manager keeps two
  volatile variables under it, `StartMenuWaitUSec` and `StartLoaderUSec`
  (ADR 0964), which `startup`(8) reads. Later steps keep their variables
  under the same GUID.
- **The boot manager is ready for a Microsoft-signed shim and does not
  have one.** It is a single PE the firmware loads and starts, it names
  every file it starts by SHA-256 in a PE or has the firmware check it,
  and its startup images carry an `.sbat` section (ADR 0961). A shim of
  Microsoft's signing would let PCs and clouds that trust only Microsoft's
  keys start Dukovo with Secure Boot on. The certificate costs money and
  waits until Dukovo's use justifies it (`docs/deferred.md`).

## Consequences

- One UEFI path to test, with Secure Boot on or off, and the loader of
  every later step of release 1.2 (signing, lockdown, measurement) is code
  in this repository.
- A start that fails ends in another start, not at a prompt. Each rule is
  a test on the host, and the boot tests `boot-manager-fallback` and
  `boot-manager-memory` start the stub and the manager on QEMU.
- The kernel is linked at 16 MiB and the stub refuses a range the
  firmware holds (ADR 0961), so the overwrite GRUB's relocator allowed
  cannot happen.
- Dukovo carries a second workspace and a second target, and its first
  assembly outside the kernel (the hand-off). `ob` builds the boot
  programs in release mode only: a debug build of them crashes LLVM on
  `sha2`.
- GRUB stays in the tree for BIOS machines, and its menus stay in step
  with the boot manager's words by tests that compare the two
  (`command_line_order`, the boot tests for each).
- The TLA+ specification of the slot state (`SlotState.tla`) holds as it
  is: the boot manager makes the writes the specification calls `Grub`,
  in the same order, and the comment there says `Grub` is the boot loader,
  GRUB under a BIOS and the boot manager under UEFI.
- Revisit when a firmware leaves memory in the kernel's range that the
  stub cannot take: the kernel's base moves above it, which the linker
  script allows, and the format does not fix.

## Alternatives considered

- **Keep GRUB and sign it.** GRUB's lockdown removes Multiboot2, and a
  signed GRUB would still copy the kernel without checking, stop at an
  error, and keep the GPL on the path every later step changes.
- **systemd-boot or another loader's code.** It starts Linux's boot
  protocol and its own file layout, not Multiboot2 and the slot state of
  ADR 0452, and takes its menu from files rather than from the decisions
  Dukovo tests. The work to make it keep every promise above is most of
  the work of writing it.
- **Load the kernel as a PE of its own.** The kernel's 32-bit entry and
  boot information parser stay as they are (ADR 0008): the stub gives it
  the Multiboot2 state it expects, tag for tag as GRUB does.
