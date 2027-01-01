<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0975. Encrypted volumes are LUKS2, with our own code

- Status: Accepted
- Date: 2027-01-01

## Context

Phase 21 encrypts disks. The drives people carry between machines are
encrypted by Linux with LUKS, and a drive Dukovo encrypts should open on
Linux. Linux's code for it is cryptsetup, which is GPL, and its kernel
target is device-mapper, which Dukovo does not have. The on-disk formats
are published: LUKS2 1.1.3 and LUKS1 1.2.3.

## Decision

- Dukovo's encrypted volumes are **LUKS2**, as cryptsetup makes them:
  AES-XTS-plain64 with a 512-bit key, sectors of 4096 bytes where the
  device's size allows, a 16 MiB header, Argon2id for passphrases.
- The header is read and written by a crate of our own,
  `userspace/programs/luks`, written from the published formats with
  RustCrypto's primitives. None of cryptsetup's code is used; the tests
  compare with it as a program.
- The **kernel knows nothing of LUKS**. It takes the place of the
  encrypted sectors and their key (`OPEN_ENCRYPTED`, radix-block(2)),
  and a passphrase never reaches it.
- LUKS1 volumes are opened and their passphrases changed; none is made.
- What is not read is refused by name: other ciphers, integrity
  protection, volumes in the middle of cryptsetup's re-encryption, and
  any requirement a header lists.
- A header comes with a disk anybody may have written. Every length,
  offset and count is checked before use, and a key derivation's memory
  and work are bounded.
- The metadata's JSON is changed in place, so what another system put
  there, such as its tokens, stays. A change is written to one copy of
  the header, flushed, and then to the other.

## Consequences

- A disk encrypted on either system opens on both.
- The format's features that Dukovo leaves out (Serpent and Twofish,
  integrity, re-encryption, detached headers) need cryptsetup.
- The crate's host tests need cryptsetup installed, and fail on CI
  without it.
