<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0981. The recovery key is 48 digits, shown once and typed back

- Status: Accepted
- Date: 2027-01-01

## Context

A person forgets the passphrase of a disk that the TPM has opened for two
years, or the computer's board is replaced. Without a second way in, the
files are gone. That way has to survive being written on paper, be typed in
any keyboard layout, and be no weaker than the disk's own key needs.

## Decision

- The key is **eight groups of six digits**, each group a multiple of 11, as
  BitLocker's recovery keys are. It carries 128 random bits. Digits are where
  they are in nearly every layout, and a mistyped group is named: "Group 3 of
  the recovery key is not right."
- The secret of its keyslot is the **text with its hyphens**, so that
  cryptsetup on another system opens the disk with what is on the paper.
- It is **shown once**, by the installer, by `encrypt` and in the web
  console, with a QR code to take a picture of, and the person types its
  last six digits back before going on. It is kept nowhere.
- **One at a time**: `encrypt recovery-key` makes a new one and ends the
  old one.
- **An install that nobody watches makes none**, as there is nobody to show
  it to. Its log says so, and how to make one.
- Dukovo sends it nowhere, and offers to keep it nowhere.

## Consequences

- Whoever has the paper and the disk reads the disk. The installer, the
  handbook and the web console say to keep it away from the computer.
- A person who loses both the passphrase and the key, with a TPM that gives
  nothing, has lost the disk. Nobody can help, and the handbook says it
  plainly.
- A fleet that wants to keep its computers' keys centrally needs something
  of its own later; `encrypt recovery-key --json` prints one for a program.
