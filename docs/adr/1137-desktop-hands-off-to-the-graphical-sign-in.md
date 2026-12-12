<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1137. `desktop` hands off to the graphical sign-in

- Status: Accepted
- Date: 2026-12-12

Amends [0713](0713-the-desktop-is-started-by-the-person-at-a-console-and-stands-in-that-console.md) and [0850](0850-the-desktop-starts-at-sign-in-for-a-person-who-set-it-so.md).

## Context

ADR 0713 has `desktop` stand in the console where the person typed it, and
ADR 0850 has it start at a console sign-in for a person who set it so.
Where sessiond runs (ADR 1120), the desktop is a session that sessiond
opens with authd, locks and switches. A second desktop standing in a text
console beside it would not be locked or counted, and would take the
screens from the loan that sessiond has.

## Decision

- **`desktop` at a text console where sessiond runs sends `show` and
  exits.** The request goes to sessiond's socket and is allowed from a
  program in a console login session. sessiond asks consoled to show the
  graphical console, where the person signs in or unlocks their session.
- **`desktop --here COMMAND` keeps the behavior of ADR 0713.** It starts
  the desktop in the console, for development and for machines without
  sessiond.
- **`desktop --signed-in` of ADR 0850 starts nothing where sessiond
  runs,** as the person's graphical session starts their `at_sign_in`
  command.
- **Where sessiond does not run, nothing changes.** The Server edition,
  and a Desktop install with sessiond turned off, keep ADRs 0713 and 0850
  as they are.

sessiond checks only that the asker is in a console login session, not
that its console is the one in front. That is in
[deferred.md](../deferred.md).

## Consequences

- A person at a text console gets the same sign-in as one at the
  graphical console, with their password and their lock.
- A program in an SSH session cannot show the graphical console, since
  its login session is not a console's.

## Alternatives considered

- **Keeping `desktop` as it was.** Two kinds of desktop would stand
  on the machine, one of them outside the lock.
- **Refusing `desktop` where sessiond runs.** A person would have to
  know to press Ctrl+Alt+F7, and a script that ran `desktop` would fail.
