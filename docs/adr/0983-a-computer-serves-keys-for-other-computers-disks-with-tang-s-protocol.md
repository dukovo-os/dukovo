<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0983. A computer serves keys for other computers' disks with Tang's protocol

- Status: Accepted
- Date: 2027-01-01

## Context

A computer with an encrypted disk asks for a passphrase at each start
(ADR 0978). A server in a cupboard has nobody in front of it, and the TPM
opens a disk wherever the computer is carried. A disk that opens only on its
own network, while a second computer answers, covers both. Linux does this
with Tang (the server) and Clevis (the client), whose protocol and token are
published.

## Decision

- **Tang's protocol and Clevis's token, as published** (Tang's README,
  RFC 7515 to 7518 and 7638), in the crate `key-server`. A disk bound here
  opens with Clevis, and a disk bound by Clevis opens here. GPL sources are
  never read; Tang and Clevis are run only as peers in tests.
- **Off until turned on**, and the passphrase and recovery key always work
  too.
- **One service, `key-server`**, with its own port (7500) and its own folder
  of keys, no daemon that runs where it is not enabled. The keys are in
  Tang's own form, so a Tang server's folder moves over by a copy.
- **Plain HTTP.** What a client asks is blinded, so neither the server nor
  anyone on the wire learns the key or which client asked.
- **Bounded**: 32 connections at once, four from one address, 10 seconds
  each, a log line at most once a second for an address.
- **The keys are not sealed by the TPM** (ADR 0985): the server's own disk is
  the place to encrypt them.
- Not offered: a key server together with the TPM, or several servers of
  which some must answer; these have rows in `docs/deferred.md`.

## Consequences

- A stolen computer or disk stays locked away from its network. Somebody who
  takes it and also reaches the server opens it.
- A server that is off or gone costs its clients a typed passphrase, no data.
- Keys are rotated without anyone visiting a client, and old keys answer
  until they are forgotten.
