<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0893. Mouse keys: the number pad moves the pointer

- Status: Accepted
- Date: 2026-11-30

## Context

A person who cannot hold or steer a mouse still meets programs that
want a pointer: a canvas, a slider with no key, a page that reveals
its menu when the pointer is over it. The window manager itself is
worked wholly from the keyboard (ADR 0721), but it cannot promise
that of every program.

A keyboard's number pad has eight keys around a ninth, which is the
shape of the eight directions and a button.

## Decision

- **`keyboard.mouse_keys` in `windowd.json(5)` gives the number pad
  to the pointer,** and Alt+Left Shift+Num Lock turns it on and off,
  with a notification, which a screen reader reads, and the choice
  kept in the person's file. The chord's Num Lock is no key of a
  program's and leaves the lock as it was. While mouse keys are on,
  the pad's keys reach no program, whatever Num Lock says.
- **The keys:** 1 to 4 and 6 to 9 move the pointer their way. 5
  presses and lets go of the chosen button, Plus does so twice, 0
  presses and holds it for a drag, and Period lets it go. Slash, Star
  and Minus choose the left, the middle and the right button. A
  screen reader is told the button chosen, "held" and "let go".
- **A tap moves one point. A held key moves on by itself,** after the
  keyboard's delay before a repeat: from 20 points a second up to
  `keyboard.mouse_keys_speed` over `keyboard.mouse_keys_ramp_ms`.
  Shift keeps it at 20. Two keys held together move along both and no
  faster than one, and keys that pull against each other move nothing.
- **The motion is the window server's own, a step every 8
  milliseconds,** which is as often as a mouse says where it went, and
  only while a direction is held. It does not ride on the keyboard's
  repeat, which would move in jumps of its own rate, and a desktop on
  which no direction key is held is woken by nothing for it.
- **It goes where a mouse's motion goes,** after the pointer's speed
  curve: screen edges, a program's constraint on the pointer, a drag
  to a zone, the hot spots and the magnifier's following treat it as
  a mouse's. A program sees a pointer and is told nothing of where it
  came from.
- **With Ctrl, Alt or Super held, a key of the pad is a key like
  any.** The chords that take the pad's Plus and Minus, for the
  magnifier and the scale, work as without mouse keys.
- **Sticky and slow keys apply to the pad's keys as to any.**

## Alternatives

- **The arrow keys with a modifier.** No pad is needed, but there are
  four directions where eight are wanted, and every chord taken from
  programs is one they lose. A keyboard without a pad is a row in
  `docs/deferred.md`.
- **Motion at the rate of the keyboard's repeat.** It is simple and
  coarse: 25 steps a second are seen as steps.
- **Motion at each frame the screen shows.** A still screen shows no
  frame, so a clock is needed for the first step in any case, and one
  clock is simpler than two.
- **A grid that halves the screen with each key.** It reaches a place
  in few keys and suits a person who sees the screen whole; it is a
  different tool and can follow.

## Consequences

- A person with mouse keys on types numbers on the row above the
  letters. `desktop(1)` says so.
- A held button stays held across moves until it is let go; turning
  mouse keys off, and the desktop going to the back, let it go.
- The consoles have no pointer and no mouse keys.
