<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Laptops

A laptop's touchpad, lid, brightness keys and battery work on the
desktop and on the sign-in screens, and the laptop sleeps when you close
it. The full references are windowd(1), sessiond(8), brightness(1),
battery(1), power(8), tune(8) and ADRs 1132, 1134, 1135, 1136 and 1180 to
1187.

## The touchpad

The touchpad taps, scrolls with two fingers, takes the gestures of
other laptops, and leaves a palm or a resting hand alone. Its key turns
it off and on again. How it feels is set in `~/.config/windowd.json`:
see [the desktop's touchpad section](desktop.md#the-touchpad).

## The lid

Closing the lid locks your desktop and puts the laptop to sleep. Open it,
and the lock screen asks for your password. With another monitor
plugged in, the laptop stays awake and the desktop stays open.

To keep the desktop unlocked when the lid closes, set `lock_on_lid` to
`false` in the `session` part of `~/.config/windowd.json`
(windowd.json(5)). It says the same for every other sleep.

## Sleep

A laptop that sleeps stops every program where it is and turns off its
screen, its sound and what else it can. Nothing is closed, and all goes on
where it was when it wakes. Wake it with a key, a click, the power button
or the lid. Moving the pointer does not wake it.

It sleeps

- when you close the lid;
- after 15 minutes left alone on battery, unless a video plays;
- when you press the sleep key;
- when you choose Sleep under the power button of the lock, sign-in and
  secure screens;
- when you run `elevate power sleep`, or `elevate power sleep --for 1h`
  to have it wake by itself.

Plugged in, it does not sleep for being left alone, because someone may be
using it over the network: a computer that sleeps answers nobody, and
nothing wakes it over the network.

An administrator changes this on the web console's **Hardware** page, under
**Sleep**, or with `session settings`, which takes the time in seconds:

```
$ elevate session settings --sleep-on-battery 1800
$ elevate session settings --lid-close lock
$ elevate session settings --power-button sleep
```

To keep the computer awake while something long runs, run it under
`power awake`. Closing the lid still puts it to sleep.

```
$ power awake --why "copying the photos" cp -r /volumes/CAMERA Pictures
```

`power` in another terminal says so:

```
$ power
cp keeps the machine awake: copying the photos (process 211, alice)
It last slept for 7 h 12 min, until Mon Dec 21 07:40, and was woken by the lid.
Its processors rested for 98% of that sleep.
```

A sleeping laptop still uses a little of its battery. When the battery
runs low it wakes and does what it does awake.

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
notification that stays says to plug in now. At 3% the laptop says that
it shuts down in 60 seconds, and does so unless you plug it in. From a
terminal:

```
$ battery
72% on battery, about 3 h 10 min left
```

On battery the screens turn off after five minutes left alone instead of
ten; `screen-off-on-battery` in `/system/settings/session.toml` sets it
(session.toml(5)).

`session settings --battery-critical` sets the charge at which the laptop
shuts down, and `--battery-critical-does sleep` has it sleep instead. What
you have open is then lost once the battery is empty.

## Saving power

Unplugged, the laptop saves power by itself: the CPUs take it slower when
the work allows, and the links to its drives and the devices nobody uses
rest. Nothing has to be chosen. From 20% down it saves more, and runs
slower for it, until you plug it in.

Three profiles suit a laptop, and `elevate tune set` or the web console's
**Hardware** page, under **Power use**, chooses one: `balanced`, the one
you have, `power-saver`, which always saves the most, and `performance`,
which is as quick on the battery as it is plugged in.
[Performance profiles](performance.md) says more.

## What uses the battery

`power usage` counts for ten seconds, and lists the programs that use the
most power first:

```
$ power usage
The machine drew 6.2 W from its battery: it lasts about 5 h 40 min at that.
Its processors rested 97% of the time, and woke 142 times a second.

  WAKES/S    CPU%  SHARE%  PROGRAM
      4.0     5.0    70.6  photos (2)
     60.0     1.5    29.4  windowd
```

A program can use a lot of power and hardly compute: each time it wakes a
processor to look at something, that leaves its rest. So the list has how
often each did that beside its time on the processors, and its share of
what the programs used together. The share is an estimate. With `elevate`
it also says what the processors drew, and each program's part of that in
watts. The web console has the same list under **Power use**.

Leave the laptop alone while it counts, or it counts what you do. `power
usage --for 5m` counts for longer.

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
  `Lid Switch`; without it the firmware names no lid. `session settings`
  says what closing the lid is to do. Check `lock_on_lid` in
  `~/.config/windowd.json` if the laptop sleeps but the desktop does not
  lock.
- **It does not go to sleep by itself.** `power` lists what keeps it
  awake. A window that plays a video keeps it awake too.
- **It wakes at once, or not at all.** `dmesg | grep Power:` says what woke
  it. If the firmware is at fault, the boot setting `sleep.firmware=off`
  sleeps without telling it (dukovo-boot(7)).
- **The battery is much lower after a night asleep.** `power` says for how
  much of the sleep the processors rested. Well under 100 percent means
  that a device kept interrupting them; `/kernel/interrupts` counts each
  one's.
- **The battery empties faster than it did.** `power usage` says which
  programs keep the processors awake. If the machine draws a lot and no
  program shows, a device does it: `/kernel/interrupts` counts each one's
  interrupts.
- **A disk or a card misbehaves on the battery only.** Something may not
  come back from its rest. `elevate tune set performance` keeps
  everything awake; if that helps, please report it with the output of
  `hardware devices`.
- **No battery shows.** `hardware power` lists what the firmware says of
  the batteries and the charger; `battery` reads the same files.
