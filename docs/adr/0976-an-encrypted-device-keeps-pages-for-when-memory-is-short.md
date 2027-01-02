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
- **A large write goes out as it is encrypted,** when a program makes it
  straight from its memory: 128 KiB at a time, and while the disk writes
  one part the next is encrypted. At most four are on their way, and the
  next takes the pages of one that the disk is done with, so a mebibyte
  needs half of one. The disk's driver keeps count of them: only it knows
  when the disk is done with a page, also when it fails or sends one again
  (`BlockDevice::write_filled`).
- **Reads are decrypted in place.**
- **Discards pass only if the volume says so,** as they show which sectors
  are free to whoever holds the disk.
- **Locked means gone.** What still has the device open gets errors, and
  the key is wiped with the last reference.

## Consequences

- An encrypted swap area works when memory is at its end, slowly.
- An open volume that can be written to holds 64 KiB for good.
- What swapping and programs read straight into their own pages is
  decrypted there, as Linux's dm-crypt does it. So the program may find it
  encrypted until its read is done, and after one that failed. If it changes
  that memory meanwhile, or reads into it twice at once, what it finds there
  is anything: what it put there is decrypted as if the disk had held it. To
  get at old data so, it would need the disk's old blocks, which only
  somebody who has read the bare disk has.
- What they write straight from their own pages is encrypted into the
  kernel's, in one pass that reads each byte once. So a program that changes
  its memory meanwhile changes only what is written.

## Alternatives considered

- **Reading through the kernel's pages too,** so that no page of a program
  ever holds what is encrypted. Reading and writing a mebibyte so was 13 to
  15 percent slower than on Linux, as each was copied once more.
- **Encrypting a write whole before the disk gets any of it.** The disk
  waited for that, and a mebibyte took up to 30 percent longer than on
  Linux, which encrypts a write's parts on several processors.
- **Encrypting in place and decrypting again after the write.** The page
  would read as noise meanwhile to a program that has it mapped.
- **Waiting for memory, and ending a program when there is none.** The
  write that would have freed the memory is the one that waits.
