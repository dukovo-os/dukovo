<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# The battery gate

How long a laptop lasts on Dukovo against Linux and Windows, on the same
laptop with the same battery (ADR 1187). As the speed gate does for the
kernel, it keeps Dukovo from falling behind without anyone noticing: a
laptop that runs Dukovo must draw no more than it does on the current
Ubuntu LTS. It is held to what it draws on Windows 11 as well from the
release that brings the GPU drivers and the deeper sleep that needs them
(the [roadmap](../../docs/roadmap.md)'s Phases 29 and 33).

| Run | What the laptop does | For |
| --- | --- | --- |
| `idle` | Shows the desktop at half brightness, nobody touching it | 60 minutes |
| `asleep` | Sleeps with its lid open, and wakes by its clock | 480 minutes |

Two more runs belong to the gate and wait for what they use: web pages,
for a browser on Dukovo, and a video, for its media player. The list of
[deferred work](../../docs/deferred.md) has them.

## One system's runs

1. Install the system as it comes, bring it up to date, and leave its
   settings and its power profile as they are, but for these:
   - The screen stays on while the laptop runs on its battery. On Dukovo,
     *sleep-on-battery*, *screen-off-on-battery* and *sign-in-screen-off*
     are 0, which is never, in `/system/settings/session.toml`; on Ubuntu, Settings has *Screen
     Blank* and *Automatic Suspend* under Power, and *Dim Screen* and
     *Automatic Screen Brightness* are off; on Windows, the script keeps
     the screen on by itself.
   - On Windows, *Allow wake timers* is on for the battery, in the
     advanced settings of the power plan, or the laptop sleeps until
     somebody opens it, and the run is as long as that.
2. Join the same wireless network, or none, on every system. Unplug every
   USB device.
3. Charge the laptop, restart it, sign in, and set the screen to half its
   brightness, measured with a light meter if there is one: 50% is not
   the same light on every system. Wait ten minutes, for what a start
   leaves to be done.
4. Unplug it, and start the run from a terminal as an administrator once
   the battery is at 95% or less:

   ```
   elevate ./measure.sh idle 60                                        Dukovo
   sudo ./measure.sh idle 60                                           Linux
   powershell -ExecutionPolicy Bypass -File measure.ps1 idle 60        Windows
   ```

   Then do the same for `asleep 480`, over a night.

A run is refused, or given up on the way, when the laptop is plugged in,
when the screen's brightness changes, and when the battery is nearly full
or nearly empty. It counts by the energy left in the battery before and
after. Run each at least three times, on different days, and compare the
one in the middle of them. Each result is a file that names the run, the
system, and when it started.

## The comparison

Bring together the one result of each run on each system, and give them to
`compare.sh`:

```
$ ./compare.sh idle-Dukovo-1.3.0-20270112-1904.txt idle-Ubuntu-26.04.1-LTS-20270114-1911.txt
```

It prints what each run drew and how long a full battery lasts at that,
and ends with status 1 if Dukovo drew more than Linux in one of them.
Results of two laptops, or two of one run on Dukovo, are refused.

While the laptop runs Dukovo, `power usage` says which programs use the
power ([power(8)](../../docs/man/power.8.scd)). The lab tests
`laptop/drain-idle` and `laptop/drain-asleep` write down what one build
draws, to be held against the build before it.
