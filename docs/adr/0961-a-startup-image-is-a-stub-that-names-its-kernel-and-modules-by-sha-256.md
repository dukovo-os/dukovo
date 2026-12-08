<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0961. A startup image is a stub that names its kernel and modules by SHA-256

- Status: Accepted; the images are signed, and the boot manager refuses one whose `.sbat` generation is below the machine's level, since [0966](0966-boot-programs-are-signed-with-authenticode-in-dukovo-s-own-rust-after-the-three-builds-agree-and-a-signed-release-strips-back-to-ci-s-build.md) and [0969](0969-the-boot-manager-refuses-revoked-startup-images-by-sbat.md)
- Date: 2026-12-04

## Context

Dukovo's boot manager (ADR 0960) starts a system with the firmware's
`LoadImage` and `StartImage`, so what it starts must be a UEFI program.
The kernel is not one: it is an ELF executable that Multiboot2 starts in
32-bit protected mode with paging off (ADR 0008), and its entry and its
boot information parser stay as they are. Something has to be the UEFI
program that reads the kernel and its modules, builds what GRUB builds,
ends the firmware's boot services and makes the transition GRUB's
relocator makes.

Release 1.2 also needs that program to be one file the firmware can
check. Step 1b signs it, and step 2 measures what it loads. A file that
holds the kernel and the startup archive inside it would be 13 MiB for
each slot and would copy the same bytes into every kind of start; a file
that holds nothing would leave the kernel and archive unchecked.

GRUB's relocator also copied the kernel to its link address of 1 MiB
without looking at what the firmware keeps there. OVMF keeps ACPI NVS at
8 MiB, and some BIOSes keep an ISA hole at 15 MiB, so a kernel that grows
past a few MiB is copied over memory the firmware owns.

## Decision

- **A startup image is the stub with four sections added by `ob`.** The
  stub is a PE32+ EFI application, `boot-stub.efi`; `ob` adds the sections
  `.about`, `.flags`, `.modules` and `.sbat` to it and nothing else, and
  changes no address in the stub. Each added section is initialized, read
  only (never writable or executable), aligned to 4096 in memory and 512
  in the file. `ob` refuses a stub that has a certificate table (signing
  comes after the sections are added) or a section of the same name.
  - `.about` is text, `key=value` lines: `name`, `version`, `date` (the
    release's date), `kind` (`slot`, `live` or `tests`) and `format=1`. A
    reader refuses a format it does not know and keeps keys it does not
    know.
  - `.flags` is the kernel words the image always starts with: a slot's
    own flags (none in a release), `live` for a live image, or a test
    image's machine flags.
  - `.modules` names the kernel and each module by SHA-256 and file name:
    one `kernel` line, first, and at most 8 `module` lines, each with the
    word the kernel finds the module by.
  - `.sbat` is two lines: the SBAT header and the stub's own entry, as
    shim's SBAT format has them, so that a revocation list can name a
    version of the stub when Secure Boot comes. The entry's generation is
    `STUB_SBAT_GENERATION` in `ob`, which a release raises when a flaw in
    the stub must not be started again; the boot manager refuses an image
    below the machine's level.
- **The image holds no kernel and no archive.** It names them by hash and
  the stub reads them from beside it, so an image is about 100 KiB, the
  kernel and the startup archive stay one copy each, and every kind of
  start (a slot, Rescue, the install stick, a test image) takes the same
  path. The stub checks each file as it reads it, in pieces of 1 MiB with
  the hash updated as each lands, and stops the start with the file's
  name and "missing" or "damaged". The processor checks the vendor's own
  signature on a microcode update, so the one module with no hash is
  `microcode`, which the boot manager's request names (dukovo-start(5)).
- **The stub loads Radix through its Multiboot2 entry.** It builds the
  boot information tag by tag as GRUB 2.12 does on `x86_64-efi`: the
  command line, the boot loader's name, one tag for each module, the
  memory map (touching descriptors of one type merged into one region,
  as GRUB does), the framebuffer from the graphics output protocol, the
  EFI system table, both ACPI RSDPs and the EFI memory map. The kernel
  sees no difference, and the tests read what the stub writes with the
  kernel's own parser. It then ends boot services and, from pages of its
  own, switches to 32-bit protected mode with paging off and jumps to the
  kernel's entry with the Multiboot2 magic in EAX and the information in
  EBX. It adds `loader=dukovo` and `image=<version>` to the kernel's
  command line, which Spark reads (spark(8)).
- **The kernel is linked at 16 MiB physical.** `linker.ld` places the
  boot code and its page tables at 16 MiB with equal virtual and physical
  addresses, above the 8 MiB where OVMF keeps ACPI NVS and the 15 MiB hole
  of some BIOSes, as Linux loads on x86-64 for the same reason. GRUB under
  a BIOS loads it there too.
- **The stub refuses a range the firmware holds.** Before it copies
  anything it walks the memory map over the kernel's range. Free memory,
  the firmware's boot services memory and the loader's own are taken with
  `AllocatePages` at their addresses, so that no later allocation lands
  there and boot services' memory is free once they end; any other type
  (runtime services, ACPI, reserved, memory-mapped I/O, persistent) stops
  the start with "the firmware keeps memory at ... that Dukovo's kernel
  needs", and the boot manager falls back. The stub also refuses a kernel
  whose ELF file is not ELF64 for x86-64, with a segment below 1 MiB or
  above 4 GiB, overlapping segments, `filesz` above `memsz`, an entry
  outside the first segment or more than 16 segments.
- **The images are reproducible.** The stub and the boot manager link with
  `/Brepro`, so the COFF header's time stamp is a hash of the image, and
  `ob` maps the checkout's, the crates' and Rust's paths to names that
  are the same on every machine, so two builds of one commit are the same
  bytes (ADR 0535). When `ob` adds the sections it writes the image's
  COFF time stamp as zero.
  `ob` checks each built program: `NX_COMPAT` and `DYNAMIC_BASE` set and
  no section both writable and executable.
- **The start request is a promise.** The boot manager gives the stub the
  words before and after the image's flags, paths for files that are not
  beside the image (Rescue's archive), and the microcode in the child's
  load options, UTF-16LE, one `key=value` line each, the first
  `dukovo-start=1`. A stub started with no options, by the firmware's own
  menu or a shell, starts with the image's flags alone and writes why it
  failed to the console. Keys it does not know are ignored, so a newer
  boot manager starts an older image and the other way round.

## Consequences

- A slot's start is a small image, a kernel and an archive, each checked
  by hash as read. A file damaged on the FAT stops its start as "damaged",
  the could-not-start screen names it, and the start falls back (ADR
  0960), where GRUB would have started a corrupt kernel or stopped.
- `ob` signs one small file in step 1b, and step 2 measures the same
  hashes: a comment in the stub marks where the measurements go.
- A kernel that would overlap memory the firmware keeps fails with a
  message that names the range. If a lab machine shows another type at
  16 MiB the kernel's base moves above it; the format does not fix it.
- The kernel keeps only the first 128 memory regions of tag 6 and drops
  the rest without a message (`MAX_REGIONS`); merging them in the stub
  keeps what GRUB's map held, and the limit is a row of
  `docs/deferred.md`.
- The stub handles firmware that pages with five levels (CR4.LA57) in its
  trampoline, which no machine has tested.
- Every file is named by hash in a PE the firmware can check, but until
  step 1b the images are unsigned: with Secure Boot on the firmware
  refuses them and the boot manager says so.

## Alternatives considered

- **Put the kernel and archive in the image.** Each slot's image would be
  13 MiB, the install stick and Rescue would each carry their own copy of
  the kernel, and step 1b would sign and step 2 would measure the same
  bytes twice.
- **Make the kernel a PE.** The kernel's 32-bit entry, boot information
  parser and linker script are the work of ten phases; the stub gives it
  the state Multiboot2 promises and leaves them alone.
- **Use the firmware's file system to load the kernel with `LoadImage`.**
  The kernel is not a UEFI program and would need a second entry, and
  `LoadImage` would map it where the firmware chooses, not at 16 MiB.
