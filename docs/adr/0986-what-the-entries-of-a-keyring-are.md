<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0986. What the entries of a keyring are

- Status: Accepted
- Date: 2027-01-01

## Context

A keyring (ADR 0393) held names and secrets alone. Passwords of sites,
SSH keys, one-time codes and Wi-Fi passwords need to say what they are,
so that a program, a person and later an app can find them, and an SSH
agent (ADR 0987) can offer the keys.

## Decision

- An entry has a kind (secret, password, passkey, ssh-key, openpgp-key,
  wifi, certificate, note, one-time-code), details that may be listed,
  the dates it was made and changed, and for a password its last 10
  secrets (`accounts::item`).
- What is said of the entries is kept beside them, in one more sealed
  entry that is never listed, so that the release before, which an update
  can go back to, still reads every secret. The file's format stays 1.
- authd answers `keyring-items` (no secrets), `keyring-item` and
  `keyring-item-set`; the older requests work on as they did.
- keyring(1) has `add`, `list --kind` and `--json`, `show`, `history`,
  `code` (RFC 6238) and `ssh`, and with a service and a user the `get`,
  `set` and `del` of Python's `keyring` command, which pip and twine
  call. A secret is written only when asked for.
- Wi-Fi passwords that connect the computer stay with netd(8), which is
  root's and serves everyone; a person's entry of that kind is a copy.

## Consequences

Programs that know no kinds keep working, and change a secret without
losing its details. A later kind that an older keyring(1) does not know
is listed as a plain secret.
