<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0982. A plain root is encrypted in place while it is used

- Status: Accepted
- Date: 2027-01-01

## Context

Most computers that want encryption have a system on them already. Asking
for a new install keeps people from it. Rewriting every sector of a disk in
use means that the power can go at any moment, and each of those moments
must leave a disk that starts and has lost nothing.

LUKS2 also needs room for its header, 16 MiB at the front, where the
filesystem begins.

## Decision

`encrypt system` makes the room, writes the header and ends. The next start
opens the volume, and a service encrypts the disk while the system runs.

- **The Btrfs shrinks by 32 MiB** on each disk, by the kernel, while it is
  mounted. At the end it lies 16 MiB further back than before.
- **The header goes to the front at once**, in the gaps the Btrfs leaves
  there. Its superblock stays until the first step at the next start, so
  that `encrypt system --cancel` can take all of it back until then.
- **The first 16 MiB go to the end of the partition**, encrypted, and the
  rest is moved back from the end to the front, a range at a time. A range
  is written encrypted to where nothing is yet, and only then does the
  record of how far it is move on.
- **The record** has two copies, written in turn, with an HMAC by a key
  derived from the volume's. Nobody without the key can have the system
  believe that a finished disk is plain.
- **The kernel moves the ranges**, as it alone can hold back writes to a
  range that is on its way. A program asks for each, rests while the disk is
  busy, and says how far it is.
- **The header has a requirement of ours** until the end, so that
  cryptsetup refuses the volume instead of misreading it.
- Free space is encrypted as well, since it holds deleted files. The swap
  area is written over, and is off until the restart.

`encrypt system` seals nothing to the TPM and takes no PIN: what it kept for
that would lie on the plain disk. The first start from the encrypted disk
asks for the passphrase, and the TPM is set up once that start is seen
through.

## Consequences

- A power cut at any moment leaves a disk that starts. The tests cut a model
  disk at every write, and the boot test `encrypt-in-place` resets the
  machine twice in the middle.
- An SSD may keep old plain blocks in chips it has set aside. Encrypting at
  the install leaves nothing plain behind, and the handbook says so.
- A disk takes as long as reading and writing all of it, and longer while it
  is in use.
- Both slots must be able to start from an encrypted disk. `encrypt system`
  says so if going on gives up the previous version.
