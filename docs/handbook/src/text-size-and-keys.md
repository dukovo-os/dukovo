<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Text size and keys

The consoles can show bigger text, and take keys from those who cannot
hold two keys at once or press one briefly. Each change is said by
[the screen reader](screen-reader.md) when it runs. The full references
are the *TEXT SIZE AND KEYS* section of consoled(8), accessibility.toml(5)
and ADR 0325. [The desktop](desktop.md) does the same with the same
keys, and more: see [In the desktop](#in-the-desktop) below.

## Bigger text

Press Ctrl+Alt+Plus for bigger text and Ctrl+Alt+Minus for smaller; on a
US keyboard, Ctrl+Alt+= is Ctrl+Alt+Plus, and the keypad's + and - work
on any. There are three sizes: normal, larger and largest. Each console
gets as many columns and rows as then fit, and the programs on it are
told, as when a terminal window is resized. The size is kept for the
next start.

## Sticky keys

Press Shift five times to turn sticky keys on, and five times again to
turn them off; the bottom line says which. With sticky keys on, press
Shift, Ctrl or Alt and let go, and it holds for the next key: Shift, then
A, types a capital A. Press it twice and it holds until you press it a
third time. Ctrl, then Alt, then Delete is Ctrl+Alt+Delete.

## Slow keys

With slow keys, a key counts only once it has been held for a moment,
0.3 seconds unless you choose another, so that a key brushed on the way
to another types nothing. Turn them on in
`/system/settings/console/accessibility.toml`, as root:

```
slow-keys = true
slow-keys-delay = 300
```

and then `service consoled reload`.

## In the desktop

The same keys work in [the desktop](desktop.md), and what you chose at
the consoles holds there until you choose otherwise.

**Bigger.** Ctrl+Alt+Plus and Ctrl+Alt+Minus make everything on the
screen the pointer is on larger or smaller, the programs' windows too,
a quarter at a time up to three times the size. The desktop keeps the
size for that monitor. To have only the desktop's own things larger,
its title bars, menus, lists and notifications with their words, set
`look.size` to `larger` or `largest` in `~/.config/windowd.json`:

```
{
  "look": { "size": "larger" }
}
```

For a part of the screen shown much larger for a while, there is the
magnifier, and for colors that are easier to tell apart, the color
filters: see [Colors and the magnifier](desktop.md#colors-and-the-magnifier).

**Sticky keys.** Shift five times turns them on and off, and a
notification says which. Super is sticky too: Super, then the left
arrow, snaps a window to the left. With sticky keys on, press Super
three times for the list of windows.

**Slow keys.** They are on in the desktop when they are on at the
consoles. To have them in the desktop alone, or with another delay:

```
{
  "keyboard": { "slow_keys": true, "slow_keys_delay_ms": 500 }
}
```

**Mouse keys.** Alt+Left Shift+Num Lock turns the number pad into a
mouse, and back. The keys around the 5 move the pointer the way they
lie from it: a tap by one point, a held key farther and faster, and
with Shift slowly, for fine work. 5 clicks, Plus clicks twice, 0
presses and holds for a drag, and Period lets go. Slash, Star and Minus
choose the left, the middle or the right button. While mouse keys are
on, type numbers on the row above the letters.

desktop(1) and windowd.json(5) are the full references.
