<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0977. encrypt and unlock

- Status: Accepted
- Date: 2027-01-01

## Context

Linux has one program for encrypted volumes, cryptsetup, whose commands
and options speak of the format and of device-mapper. Dukovo has
unlock(8) for BitLocker (ADR 0240), and needs a way to make volumes and
to manage their passphrases (ADR 0975).

## Decision

- **unlock(8) opens every encrypted volume**, BitLocker or LUKS, by what
  the device holds, and `unlock --lock` takes the unlocked device away.
  authd(8), and so Atlas, unlock both the same way.
- **encrypt(8) makes and keeps volumes**: `format`, `status`,
  `passphrase add|change|remove` and `header save|restore`. It is a
  command of its own, named for what a person wants done.
- What loses data (`format`, `header restore`) shows what the device
  holds, wants its name typed unless `--yes`, and refuses a device in
  use.
- Passphrases are asked with the echo off. Scripts and tests give them in
  a file that root alone reads, as `secureboot` takes its own, never as
  an argument.
- cryptsetup's command line is not copied, and no `cryptsetup` command is
  provided.

## Consequences

- Scripts written for cryptsetup do not run unchanged.
- A person needs two words, encrypt and unlock, for both kinds of lock.
