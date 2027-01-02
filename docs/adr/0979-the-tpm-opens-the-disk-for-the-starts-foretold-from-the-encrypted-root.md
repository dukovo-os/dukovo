<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0979. The TPM opens the disk for the starts foretold from the encrypted root

- Status: Accepted
- Date: 2027-01-01

## Context

A TPM can keep a secret and give it out only while its registers hold the
values they held when it was sealed, which the start measures (ADR 0973).
Every update changes those values, and a system that asked for the
passphrase after each update would have people turn the TPM off, or write
the passphrase beside the computer.

The values also decide what an attacker gains. Somebody who has the
computer for an hour can write to its EFI system partition. If the system
then sealed its secret to whatever lies there, the changed boot manager
would be given the key at the next start.

## Decision

- **The policy is always PCRs 4, 7 and 11**: the programs the firmware
  started, the Secure Boot settings, and Dukovo's startup image with the odd
  words of the request. PCR 4 is in it because an older signed image
  measures nothing into PCR 11, where code run under it could write the
  value it wants.
- **Each slot has a secret of its own** with a LUKS2 keyslot of its own, so
  an update adds the new slot's before it takes the old one's away.
- **The values are foretold**, by replaying the firmware's log of this start
  with the hashes of what will change put in. Nothing is foretold from a log
  that does not lead to what the TPM holds. No list of what each firmware
  does is kept.
- **What starts is read from the slots on the encrypted root**, and the boot
  manager of this start is accepted beside them. The EFI system partition is
  never asked what will start.
- **The machine's own key**, 32 random bytes with a keyslot, lies in
  `/system/state/encryption`, for root alone, so that an update can seal
  without asking anybody. It is made once the disk is encrypted and never
  written to a plain one.
- **One service, `encryption`, seals.** Updates, their health check and
  `secureboot` ask it to follow. A failure to seal never fails an update: it
  is said, and the next start asks for the passphrase.
- **A PIN is optional.** The TPM checks it and counts wrong ones.
- The secret can be had only until Spark mounts the first disk.

The installer seals for the first start, unless it has just turned Secure
Boot on: the firmware then measures signatures no log has shown yet, so the
first start asks, and seals once it is seen through.

## Consequences

- Updates start without asking. An edited command line, a changed startup
  file, changed Secure Boot settings or another computer asks, and the
  question says which of them it was.
- The password reset of *Startup trouble* (ADR 0253) asks for the disk's
  passphrase or recovery key first, as its word is odd.
- Root on the running system can read the machine's key, as it could read
  the volume's key from memory. This is no protection from root.
- Somebody with probes on a discrete TPM's wires may read the secret as it
  passes, unless a PIN is set.
- Two boot managers that are both accepted double the secrets for a short
  time. LUKS2 has room for 32 keyslots.
