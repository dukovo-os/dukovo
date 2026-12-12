<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1125. Fast user switching keeps sessions running, locked, behind

- Status: Accepted
- Date: 2026-12-12

## Context

More than one person may use a machine in turn. Ending a session to let
another person in loses the first person's work, and leaving it unlocked
shows it to the second.

## Decision

- **Switching locks.** Switch user (on the lock screen, on the secure
  screen, or `session switch`) locks the session in front and shows the
  tiles. The session keeps running, locked and behind, with its programs
  as they were.
- **A person has one screen session, and at most 8 are open.** Choosing
  the tile of a person who has one asks for their password and unlocks it.
  Choosing one who has none signs them in. The ninth is refused (SES-101).
- **The front is lent to one window server at a time.** sessiond lends it
  to the session that was opened or unlocked and takes it back, 500 ms
  after it asked, to lock (ADR 1122).
- **`session list` and `session end N`** are root's. `end` is as the end
  of an account is: the session ends forced.
- **Text consoles** from a session (Ctrl+Alt+F1 to F6) leave the session
  as it was, and its lock clock goes on (ADR 1124).

Muting the sound of the sessions behind, which was planned, is not done.
The kernel's audio has one player for each output and programs write the
OSS files directly, so audiod has no streams to mute. It is in
[deferred.md](../deferred.md).

## Consequences

- A person's downloads and music go on while another person uses the
  screens. Their sound keeps playing until it ends.
- Eight sessions' memory is in use at once. The memory manager's rules
  (ADR 0029) apply to them as to any programs.

## Alternatives considered

- **One session at a time.** The next person would end the first's work.
- **Leaving the first session unlocked behind.** A person could return to
  it with a key, with no password.
