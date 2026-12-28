<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1363. A start is good only when a person can sign in

- Status: Accepted
- Date: 2026-12-28

## Context

An update proves itself when its essential services run (ADR 0453).
*authd* is one of them, and it runs just as well when it cannot start a
session: it finds that out when someone signs in. An update that nobody
could sign in to would prove itself, become the default, and give up the
version before as the way back.

## Decision

- **authd tries a session at each start.** It starts what it starts for a
  person at a console, `login` with a shell's command, down to the login
  session the kernel gives it, for `nobody` and with `true` as the
  command, and writes to `/system/live/authd/sign-in-check` whether it
  worked, or which step failed. One that fails is tried again, at least
  twice and for a minute, as what it needs may be late, and a shell has two
  minutes, as a slow machine reads all its files from the disk. Then authd
  gives up and says so.
- **It asks no more than a sign-in does.** Where a person's session would
  run in authd's own domain, because authd holds none for people, so does
  this one.
- **It opens nothing.** `nobody` has no password, home or files. No
  password is asked or read, the session has no terminal, no record of a
  sign-in is written, and it ends with its one command. authd starts it by
  itself: no request, not even root's, does.
- **The health check asks for the answer** after the essential services
  have run long enough. An update being tried fails when authd says that a
  session cannot be started, or says nothing within *deadline*, or when the
  health check's own service file keeps it from seeing the answer
  (BOOT-109). It then goes back as any failed update does, is held
  (UPD-105), and the sign-in screens say why. Any other start says so and
  goes on.
- **No more is asked than that.** A machine without a screen, a slow one,
  and one whose graphical sign-in does not come up passes: a console and
  SSH are ways in. One that runs no authd has nothing to check.

## Consequences

- An update whose sign-in is broken costs a machine two restarts, not its
  administrator's access.
- Each start runs one short process more.
- What a person's own shell or settings do wrong is not found: the check
  has no person's files.
