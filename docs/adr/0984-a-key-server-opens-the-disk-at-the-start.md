<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0984. A key server on the wired network opens the disk at the start

- Status: Accepted
- Date: 2027-01-01

## Context

A server whose disk is encrypted waits for a person after every power cut.
The TPM (ADR 0979) opens it without one, also for whoever carried the whole
computer away. A disk that only opens at home needs a second computer that
is at home too.

## Decision

- **Tang's protocol and Clevis's token, as published**, so that a disk bound
  here opens on Linux and one bound there opens here, and a Tang server
  serves as well as `key-server`(8) does.
- **Off until somebody adds a server.** The passphrase and the recovery key
  always work too.
- **One secret for all disks of the system**, 32 random bytes kept as text,
  as Clevis keeps what it reads in a shell's variable. Each disk has its own
  keyslot and the same binding, so that one answer opens a mirror.
- **The secret is had back once before it is written**, and the person
  compares the server's thumbprint first.
- **Wired IPv4 only at the start.** netd is on the locked disk, so the
  header says which card, which address and which DNS servers to use. What
  the start could not do is refused when the server is added: Wi-Fi,
  tunnels, VLANs, bonds with LACP, names that only mDNS or the hosts file
  know, and the computer itself.
- **Rotation needs nobody.** The service `encryption` asks once a day; newer
  keys signed with a trusted one are bound to, the new keyslot before the old
  one goes. For this the service, which holds the disk's header and the whole
  tree, may use the network too. A service between it and the network would
  hand it the same bytes, which count only when a trusted key signed them.

## Not offered

A key server together with the TPM, and several servers of which a number
must answer (Clevis's `sss`). See `deferred.md`.

## Consequences

Whoever has both the disk and the server's keys opens it, so the server's
own disk should be encrypted. The network's addresses are in the header in
plain, as the keyboard's layout already is.
