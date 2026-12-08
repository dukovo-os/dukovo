<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0889. Sticky keys and slow keys are the consoles', by one library, and a held modifier is down for the programs

- Status: Accepted
- Date: 2026-11-30

## Context

A person who types with one hand or one finger cannot hold Ctrl and
press C, and a person whose hand shakes brushes keys on the way to
the one they mean. The consoles have had sticky keys and slow keys
for both since ADR 0325, set in `accessibility.toml(5)` and chosen as
early as the installer's first screen.

The desktop reads the keyboards itself. It gives the programs an XKB
keymap and tells them which keys are down, and it has chords of its
own: Alt+Tab, Super with an arrow, Ctrl+Alt+F2. A person who needs
sticky keys needs them for all of those, and by the same rules as at
the console they came from.

## Decision

- **One library has the rules.** `aids` holds what consoled had:
  when a modifier pressed alone holds for the next key, when it holds
  until pressed again, that Shift five times turns sticky keys on or
  off, and when a key held with slow keys counts. consoled and
  windowd both use it, with the same tests. It reads no keyboard and
  tells no program anything.
- **In the desktop Super is a sticky modifier too,** beside Shift,
  Ctrl and Alt: the window manager's keys are Super with another
  key. A console has no use of Super, and there it stays a key like
  any.
- **A modifier that sticky keys hold is held down for the programs.**
  windowd keeps its release back until the next key has gone down, or,
  for a locked modifier, until it is pressed alone again. The
  programs' keyboard and windowd's own chords read one state, in
  which Ctrl is down when C goes down. Nothing that reads keys has to
  know of sticky keys, and a program cannot tell them from a hand
  that holds two keys.
- **Slow keys come before everything that reads a key:** the screen
  reader's key, windowd's chords, mouse keys and the programs. A key
  goes down for all of them when it has been held for the delay, and
  a key let go before is none.
- **The settings are `keyboard.sticky_keys`, `keyboard.slow_keys` and
  `keyboard.slow_keys_delay_ms` in `windowd.json(5)`,** named as the
  consoles' file names them. What neither of the desktop's files says
  is as the consoles' file has it, so a choice made at install holds
  in the desktop with no second step. The desktop never writes the
  consoles' file: Shift five times in the desktop writes
  `keyboard.sticky_keys` into the person's own.
- **What they do is told.** That sticky keys went on or off is a
  notification of the desktop's own, which a screen reader reads as
  any. What a modifier does is said in the consoles' words: "control",
  "control locked", "control off".
- **Super pressed three times is Super alone.** It holds, locks and
  lets go with no key between, which is what shows the list of
  windows.

## Alternatives

- **Latches in the XKB state,** as the X servers' AccessX has them.
  The programs would see a latched modifier in the modifier mask but
  not as a key that is down, and windowd's chords, which go by the
  keys that are down for the secure key and for mouse keys, would
  need a second reading. Holding the key down is one mechanism for
  every reader.
- **A second implementation in windowd.** Two sets of rules drift; a
  person who learned at the console that Ctrl twice locks it would
  find out in the desktop whether the copy was faithful.
- **The consoles' file alone.** A person could not have sticky keys
  in their own desktop without an administrator, since the consoles'
  file is the system's.
- **The screen reader's key sticky as well.** It is held with one
  hand as it is, pressed twice is itself, and a third state of it is
  one more thing to keep in mind; it stays as at the consoles.

## Consequences

- With sticky keys on, the list of windows by Super alone takes three
  presses. Alt, then Tab, switches to the window used before in two.
- A program that draws which modifiers are down shows a held
  modifier as down, which is what it is.
- In the desktop the key that is held down is what the layout makes
  of it: Right Alt held is AltGr where the layout has it, though it
  is said as "alt". At the consoles Right Alt alone holds as Alt in
  every layout: a row in `docs/deferred.md`.
