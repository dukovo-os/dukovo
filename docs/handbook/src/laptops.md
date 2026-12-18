<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Laptops

A laptop's touchpad, lid, brightness keys and battery work on the
desktop and on the sign-in screens. The full references are windowd(1),
sessiond(8), brightness(1), battery(1) and ADRs 1132, 1134, 1135 and
1136.

## The touchpad

The touchpad taps, scrolls with two fingers, takes the gestures of
other laptops, and leaves a palm or a resting hand alone. Its key turns
it off and on again. How it feels is set in `~/.config/windowd.json`:
see [the desktop's touchpad section](desktop.md#the-touchpad).

## The lid

Closing the lid locks your desktop and turns the screens off. Opening
it, or pressing a key or clicking while it is closed, as on a laptop
plugged into a monitor and a keyboard, turns them on again, and the
lock screen asks for your password. To keep the desktop unlocked when
the lid closes, set `lock_on_lid` to `false` in the `session` part of
`~/.config/windowd.json` (windowd.json(5)); the screens still turn off.

The laptop does not sleep when the lid closes yet.

## Brightness

The brightness keys make the screen brighter and dimmer in 16 even
steps, and a small box near the bottom of the screen shows the level
for a moment. They work at the sign-in and lock screens too. The level
is kept when the computer restarts. From a terminal:

```
$ brightness
60%
$ brightness 30
30%
```

A few seconds before the screens turn off for being left alone, the
screen dims, and any key or move of the mouse brings it back.

The brightness never goes all the way to black, so that the screen
stays readable. On a laptop with no backlight Dukovo can set,
`brightness` says so. If the level moves but the screen does not change,
`hardware check screens` finds out why (HW-185).

## The battery

The charge shows at the bottom right of the sign-in and lock screens,
and on the first line of the list of windows (Alt+Tab), with the time
left. Plugging the charger in or pulling it shows the charge in the
small box. At 10% a notification says the battery is low, and at 5% a
notification that stays says to plug in now. From a terminal:

```
$ battery
72% on battery, about 3 h 10 min left
```

On battery the screens turn off after five minutes left alone instead of
ten; `screen-off-on-battery` in `/system/settings/session.toml` sets it
(session.toml(5)).

What the laptop does at a critical battery, sleep and hibernation come
with power management in a later release.

## Troubleshooting

- **The brightness keys do nothing.** `brightness` says *this machine has
  no backlight Dukovo can set* when the kernel found none:
  `ls /kernel/class/backlight` is empty, and the `Backlight:` line of
  `dmesg` says why. The boot setting `backlight=video` or
  `backlight=native` tries the other kind. sessiond writes which
  backlight it took in the log (`sessiond: the brightness is ...`).
- **The level moves but the screen does not change.** Run `elevate
  hardware check screens`: it dims the panel and asks whether you saw it
  (HW-185).
- **Closing the lid does nothing.** `hardware inputs` should list a
  `Lid Switch`; without it the firmware names no lid. Check
  `lock_on_lid` in `~/.config/windowd.json` if the screens turn off but
  the desktop does not lock.
- **No battery shows.** `hardware power` lists what the firmware says of
  the batteries and the charger; `battery` reads the same files.
