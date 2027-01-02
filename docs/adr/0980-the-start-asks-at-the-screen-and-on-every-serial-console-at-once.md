<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0980. The start asks at the screen and on every serial console at once

- Status: Accepted
- Date: 2027-01-01

## Context

When the TPM gives no key, somebody has to type one before the system is
there: no console service, no sign-in, no fonts of the root. They may be at
the screen, or at a serial line or a server's management controller. The
start cannot know where.

## Decision

- **Every place is asked at once**: the screen, and each serial console that
  the command line or the firmware names, by the rules of serial-console(8).
  The first right answer counts, and the other places say where it came
  from.
- **The screen is the sign-in's own prompt**, the crate `session-screens`
  drawn straight on the display, with the layout, text size, contrast and
  speech that the system last had. These are in the volume's header, where
  the system keeps them up to date. They are no secret, and a wrong value
  there only makes the screen look different.
- **The serial question is plain text** with no cursor movement but
  backspace. What is typed shows as stars.
- **Speech uses the boot menu's recordings** (ADR 0971), as no synthesizer
  is there. How much is typed is never said.
- **Wrong answers wait** 2, 4, 8 and then 30 seconds from the third on. The
  key derivation is what makes guessing slow; the wait keeps a stuck key
  from being tried without end.
- **Waiting is no failure.** A start that waits for a person gives its try
  back in the slot state, so that neither an update nor the way to Rescue
  counts it.
- **The power key turns the computer off.** `unlock-root` ends with a status
  of its own, and Spark, which alone may, turns it off.
- With a screen and no keyboard, the screen asks for one and waits.

## Consequences

- The sign-in's look and its tests cover this screen too. Its code and one
  font are in the startup archive.
- A person's own keyboard layout is on the disk that is still locked: the
  screen uses `us` then, and says so by the layout's name.
- There is no pointer on this screen, and it is shown in full on the first
  display alone.
