<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0973. What the start measures, and into which register

- Status: Accepted
- Date: 2027-01-01

## Context

The startup image names its kernel and modules by SHA-256 (ADR 0961), and
under Secure Boot the firmware checks the image (ADR 0966). Neither keeps
a secret: a key that opens an encrypted disk at the start must be given out
only when the computer starts what it started when the key was sealed.
A TPM does that with its platform configuration registers, which can only
be extended, so what goes into them has to be chosen with care. A value
that changes at every start opens nothing by itself, and a part of the
start that is left out can be changed by anyone with the disk.

Firmware measures itself into PCRs 0 to 7 and the programs it starts into
PCR 4. What the stub reads after that is the stub's to measure.

## Decision

The stub measures, after it has read and checked everything and before it
ends the boot services (dukovo-start(5) gives the exact bytes):

| PCR | What |
| --- | --- |
| 9 | each file loaded beside the image: kernel, modules, microcode |
| 8 | the kernel's whole command line |
| 11 | the image's `.about`, `.flags`, `.modules` and `.sbat`, then the request's odd words |

PCR 11 can be computed from the image and the words alone, so the system
that installs an update can seal to the new slot before it starts. It
holds no file's hash but through `.modules`, which names them all.

The *odd words* are what the start request asks for that is not ordinary.
Ordinary words are those the boot manager writes for any start of an
installed system, such as the slot, the root and `quiet`, each once. Any
other word is measured: `startup-trouble`, whose menu resets a password
(ADR 0253), every flag from the EFI system partition or the menu's editor,
a word given a second time, which might undo the first, and a request to
leave out the image's own flags, which the register holds all the same. The
list is in `boot/measured`, with a test that runs every builder of a
request through it, so that a new word cannot be added without the choice.

As the system starts, Spark extends `dukovo:root-open` into PCR 11 before it
mounts any disk, so that nothing a disk holds can ask for what was sealed to
the stub's value, whichever disk it is.

The rules are in one crate, `measured`, used by the stub and by `tpm`. It
reads the TCG event log, which the stub copies for the kernel and appends
the events of leaving the boot services to.

A computer with no TPM measures nothing. A measurement that fails is said
on the console and the start goes on.

## Consequences

- A change to what is measured, or to the ordinary words, breaks what is
  sealed and is a change of a promised format.
- A new word in a request is odd until it is listed, which fails closed:
  the person is asked for a passphrase.
- PCR 12, which holds the menu's choice in other designs, is not used: PCR
  8 holds the words the choice became.
- Microcode is measured into PCR 9 and not into PCR 11, so its update does
  not break what is sealed to PCR 11.

## Alternatives considered

- **Measure the whole request into PCR 11.** Every slot change, fallback
  and console setting would need the disk's passphrase.
- **Seal to PCR 8 and PCR 9.** Both change with every update, and to
  predict them needs the files and the command line of a start that has
  not happened.
- **Sign a policy for each release.** It adds a signature to the release
  ceremony, and an older release would keep opening the disk.
