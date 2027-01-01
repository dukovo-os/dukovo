<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0976. An encrypted device is a part of a disk and a key, and keeps pages for when memory is short

- Status: Accepted
- Date: 2027-01-01

## Context

An encrypted volume must read and write as any disk does: filesystems
mount from it, and the kernel swaps to it. Linux stacks it with
device-mapper, whose tables programs load through an interface of its own.
Dukovo has one kind of stacked device already, a BitLocker volume unlocked
([0240](0240-bitlocker-volumes-unlock-with-a-password-or-recovery-key.md)).

A write has to be encrypted somewhere else than where it lies, for the
page belongs to a program or the page cache. That takes memory, and the
writes that matter most are those that make memory free: pages written
back and swapped out.

## Decision

- **`radix-crypt`** (`kernel/fs/crypt`, no `unsafe`) is the encrypted
  device: a range of another device, an AES-XTS key, the number of its
  first sector for the cipher and the bytes encrypted as one. The request
  `OPEN_ENCRYPTED` of radix-block(2) makes one, named after its device with
  `-unlocked`, and `LOCK` takes it away again, a BitLocker volume too.
- **No tables, no stacking by programs.** What formats there are, and how a
  passphrase opens them, is for programs
  ([0975](0975-encrypted-volumes-are-luks2-with-our-own-code.md)). The
  kernel never sees a passphrase or a header.
- **Writes never wait for memory.** A write's pages come only from frames
  that are free right then: nothing is given back, swapped out or ended for
  them. With none free it goes through sixteen pages the device keeps, one
  writer at a time.
- **Reads are decrypted in place.**
- **Discards pass only if the volume says so,** as they show which sectors
  are free to whoever holds the disk.
- **Locked means gone.** What still has the device open gets errors, and
  the key is wiped with the last reference.

## Consequences

- An encrypted swap area works when memory is at its end, slowly.
- An open volume holds 64 KiB for good.
- What swapping and programs read and write straight from and to their own
  pages goes through the kernel's pages on an encrypted volume, and is
  copied once more there: no page of a program ever holds what is
  encrypted.

## Alternatives considered

- **Encrypting in place and decrypting again after the write.** The page
  would read as noise meanwhile to a program that has it mapped.
- **Waiting for memory, and ending a program when there is none.** The
  write that would have freed the memory is the one that waits.
