<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0985. The TPM can seal the secrets that lie on an unencrypted disk

- Status: Accepted
- Date: 2027-01-01

## Context

The secrets of services (ADR 0217) and the keys of backups (ADR 0463) are
root's files. On a disk that is not encrypted, whoever takes the disk
reads them. Encrypting them with a key that lies on the same disk would
protect nothing.

## Decision

- Either the whole disk is encrypted, or the TPM holds the key, or the
  secrets stay root's plain files. Nothing is turned on by itself.
- `tpm secrets on` makes a key, has the TPM seal it under its storage key
  without registers, and encrypts each file where it is with
  ChaCha20-Poly1305, bound to its path. Updates and Secure Boot changes
  therefore lose nothing.
- The one-shot service `secrets` opens them into memory before the
  services that read them; Spark hands services the copies in memory. A
  secret that is sealed and not opened keeps its service from starting.
- Not offered on an encrypted system disk, which covers them already.
- The key server's keys are not sealed: encrypting that computer's disk
  guards them. The owner's Secure Boot key keeps its passphrase (ADR 0967).

## Consequences

- A disk that was taken out holds no secret that was set while they are
  sealed. Plain copies from before stay in the disk's snapshots and free
  space, which nothing here can wipe on an SSD; `on` says so, and to change
  the secrets that matter most. Somebody who starts another
  system on the same computer can have the TPM open them; only an
  encrypted disk keeps that out.
- A cleared or changed TPM, or a moved disk, loses them. They are set
  again, and backup recovery keys still open the backups.
- A backup of `/system` holds sealed files, which open only on the same
  computer.
