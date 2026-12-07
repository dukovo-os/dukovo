<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0969. The boot manager refuses revoked startup images by SBAT

- Status: Accepted
- Date: 2026-12-04

## Context

A startup image is a stub, a small signed PE program, with sections that
name the kernel and the modules by hash (ADR 0961). The firmware checks
its signature against `db` and its hash against `dbx` and starts it, and
the stub is part of what Secure Boot trusts: it hands the kernel the
boot information, including the tag that says whether Secure Boot is on
(ADR 0968). A flaw in the stub is therefore a flaw in the chain, and
every release that ships the stub carries it. A signed image that is
known to be flawed must not start again, on a machine that already has
it in a slot.

The firmware's `dbx` revokes by hash or by certificate. A hash names one
file, so revoking every image of every release that carries a flawed stub
needs an entry for each, and a certificate revokes every file its key
signed, which is the whole of Dukovo's boot programs. Linux distributions
meet the same problem with shim, and answer it with SBAT: a section in
each program that gives the generation of each of its components, and a
level that a loader keeps and compares the generations with (shim's
`SBAT.md`). Dukovo's startup images already have the section (ADR 0961),
and the boot manager is the program that starts them.

## Decision

- **A startup image's `.sbat` holds the generation of its stub.** It is
  text, two lines of six comma-separated fields in shim's format: the
  header `sbat,1,SBAT Version,sbat,1,https://github.com/rhboot/shim/blob/main/SBAT.md`
  and the stub's own entry, `dukovo-stub,GENERATION,Dukovo,dukovo-stub,VERSION,https://dukovo.org`.
  `ob` writes it, with the generation in `STUB_SBAT_GENERATION`
  (`tools/xtask/src/boot.rs`), which is 1. A release raises it when a
  flaw in the stub must not be started again. `startup_image::sbat::parse`
  reads the section, refusing a missing header, a line of another length
  and a generation that is not a whole number, and takes the lowest
  generation of the lines that name `dukovo-stub`.
- **The boot manager refuses an image below the machine's level.** Before
  it starts a startup image (a slot's, Rescue's or a test image's) it
  reads the file's `.sbat`. If the stub's generation is below the level,
  the start does not happen, and the could-not-start screen says
  "revoked: this version's startup image has a known flaw", after which
  the fall-back of ADR 0960 follows: the other slot, then the menu with
  Rescue chosen. The memory test and the Windows Boot Manager are not
  startup images and carry no generation, so the check does not read
  them.
- **The level is the higher of two numbers.** One is the boot manager's
  own constant, `MIN_STUB_GENERATION`, which the build takes from the same
  `STUB_SBAT_GENERATION` that wrote the images, so that a manager and the
  images of one release agree. The other is the firmware variable
  `SbatLevel` under Dukovo's vendor GUID (ADR 0960): 4 bytes, little
  endian, non-volatile, with access from boot services only. Before it
  starts anything the boot manager writes its own constant to the variable
  when that is higher, so that an older boot manager started later, say
  from a slot that was kept, still refuses what the newer one refused.
  Only boot services reach the variable, so no program that runs on the
  system can lower it, and the platform capability does not write it
  (ADR 0968). The firmware's own menu can still clear it, as it can any
  variable.
- **An image without a readable `.sbat` is refused under Secure Boot.**
  With Secure Boot on, an image with no `.sbat`, one that cannot be read
  or one with no `dukovo-stub` line has no generation to compare, so
  nothing vouches for its age, and the boot manager refuses it with
  "refused: this startup image's .sbat section cannot be read, which
  Secure Boot needs". With Secure Boot off it is started, as images made
  before the section carried a generation are. A boot manager that cannot
  read `SecureBoot` takes it as on.
- **A variable that cannot be read or written does not stop a start.** The
  boot manager notes it among the start's problems and takes its own
  constant as the level.

## Consequences

- A flaw in the stub is revoked by a release: it raises
  `STUB_SBAT_GENERATION`, and every machine that starts its boot manager
  refuses the older images, with no `dbx` update and no write by a person.
- The previous slot's startup image is as old as the release in it. A
  release that raises the generation also makes the previous slot, and
  Rescue's startup image from before it, start no more, so the release
  notes of such a release say so.
- The firmware does not read SBAT, only a shim would, so the boot manager
  itself cannot be revoked this way. A boot manager that must go is
  revoked through `dbx` (ADR 0967); `docs/deferred.md` has the row.
- A startup image that is revoked is still signed, so it still starts when
  the firmware is asked to start it directly, such as from its own menu.
  Only the boot manager's own starts refuse it.
- `startup_image::sbat` and the boot manager's check are host tests in the
  boot workspace, with a fuzz seed for the parser. The boot test
  `secure-boot-revoked-stub` starts an image whose generation is 0 under a
  boot manager whose minimum is 1 and sees the refusal and the other slot.

## Alternatives considered

- **Revoke every flawed image through `dbx`.** It needs a signed write on
  every machine and an entry for each image, and a machine that has not
  applied the update starts the image.
- **Keep the level in a file on the EFI system partition.** Any program
  that can write the partition could lower it, which is the attack the
  level is for.
- **Revoke the signing key.** It stops every boot program the key signed
  and needs a new key on both YubiKeys (ADR 0965), for one flaw in one
  program.
