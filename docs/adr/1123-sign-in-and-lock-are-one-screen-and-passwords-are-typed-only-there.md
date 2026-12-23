<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1123. Sign-in and lock are one screen, and passwords are typed only there

- Status: Accepted
- Date: 2026-12-12

## Context

A person who types a password into a program's window trusts that the
program is the system's. On a text console, consoled answers that with
the secure key (ADR 0708): what shows after Ctrl+Alt+Delete is consoled's,
never a program's. The graphical session needs the same. The window server
of a session runs as the person, so a program of the person could draw a
lock screen of its own and keep what is typed into it.

## Decision

- **One program draws the sign-in and the lock screens.** sessiond (ADR
  1120) draws the sign-in screen, the lock screen and the secure screen.
  They are one screen with different panels, in the same corners, and
  switching between them keeps the look. The sign-in screen takes the
  machine's look; a lock screen takes the person's, which their window
  server sends on the link.
- **A password is typed only on those screens.** The window server of a
  session never reads one: when the session is locked it is not in
  front, and the secure screen is passed to sessiond by the kernel (ADR
  1122), not asked for by a program.
- **The password is held in a buffer that is wiped.** The screen keeps it
  in memory it overwrites when the field is cleared, the screen is left
  or the answer comes back. It goes to authd and nowhere else. The screen
  reader and braille say *password, N characters*, never a character, and
  no log line holds one. A host test checks that the field's accessible
  text holds no character of the secret.
- **`secure-key = "required"` covers these screens.** The setting of
  prompt.toml(5) (ADR 0846) now holds for the sign-in and lock screens:
  they take no character of a password until Ctrl+Alt+Delete was pressed
  while they showed, and say so.
- **A late answer opens nothing.** sessiond counts the locks, switches and
  ends of each session, and acts on authd's answer to an unlock only if
  the count is the one it had when it asked.

The prompts for a password that other programs ask for on the person's
behalf (the keyring, confirming the person) come with the next step. The
prompt for an administrator's rights that an app asks for names the app,
and the AI client that may be behind the ask, as actionsd knows it.

## Consequences

- A person has one place to look for when they type a password, and the
  key that no program can keep from the system shows it.
- sessiond holds the person's password for the time it takes authd to
  answer, in a program that runs as the account `session`, apart from the
  person's programs.
- A program that draws a screen like the lock screen gets no password,
  since the window server it runs under is not the one that has the keys
  while sessiond's screen is in front.

## Alternatives considered

- **A lock screen drawn by the window server.** A fault in it, or a
  program of the person that reaches it, would unlock the desktop or read
  the password.
- **A separate program for each screen.** The sign-in and the lock
  screens share the tiles, the panel and the look, and a second program
  would draw the same words twice.
