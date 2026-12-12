<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1124. Idle is measured by the kernel's last input

- Status: Accepted
- Date: 2026-12-12

## Context

A screen locks when no one has used it for a while. The program that is
locked cannot be the one to say that no one has: a window server that
hangs, or one that a program of the person keeps busy, would keep an
unlocked desktop on the screen. Only the holder in front reads keys (ADR
0707), and sessiond is not in front while a desktop is in use.

## Decision

- **The kernel keeps the time.** `INPUT_LAST` (ADR 1122) answers the time
  of the last key, button, motion or touch that any device reported,
  whoever read it. Switches, such as a lid, do not count.
- **sessiond reads it and sets one timer.** From that time it works out
  the next step, sets a timer and, when it fires, reads the time again.
  Nothing polls.
- **The steps.** Lock after the person's `session.lock_after`
  (windowd.json(5), 300 seconds as built, 0 never), never later than the
  machine's `lock-after-most` (session.toml(5)). Screens off after
  `screen-off` (600 seconds) with a session in front and after
  `sign-in-screen-off` (60 seconds) at the sign-in screen. The key or click
  that wakes the screens is used up and reaches no program.
- **An inhibit holds idle but not the machine's limit.** A window server
  that asks for the screen to stay on sends `inhibit`. No step runs while
  one is held, except the lock that `lock-after-most` sets.
- **At a text console the clock runs from when console 7 left the
  front.** Only input while console 7 is in front renews it, so working at
  a text console never keeps a desktop unlocked.

Dimming before the screens turn off, the lid, the battery and the
brightness keys belong to step L2b.

## Consequences

- The lock does not depend on the program it locks.
- A person who sets a longer time than `lock-after-most` gets the
  machine's.
- With no session and the screens off, sessiond waits on its sockets and
  nothing else.

## Alternatives considered

- **The window server counts the keys it reads and tells sessiond.** A
  window server that ends or hangs would never say it was idle.
- **sessiond reads the keys.** It would have to be in front, and the
  desktop would not be.
