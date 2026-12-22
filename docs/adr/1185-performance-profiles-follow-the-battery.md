<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1185. Performance profiles follow the battery

- Status: Accepted
- Date: 2026-12-22

## Context

`tune` gives the kernel a profile, a few settings chosen together for one
kind of machine (ADR 0476), and it stays until an administrator chooses
another. A laptop is two machines: plugged in it should be quick, and on
its battery it should last. Other systems ask the person to pick a mode,
or run a daemon with rules of its own beside the profiles.

## Decision

- **A profile has a part for the battery.** The settings of its table
  `[on-battery]` take the place of the others while the machine runs on
  its battery. `balanced`, the default, still sets nothing while plugged
  in; on the battery the CPUs lean to saving power and the links, drives
  and unused USB devices rest (ADR 1184). So a laptop saves power as it
  comes, and nobody has to choose anything.
- **A low battery has `power-saver` in use,** whatever is chosen, from 20
  percent down until it is plugged in or two percent above that. `elevate
  tune set --saver-below` says another charge, or 0 for never. The choice
  itself stays as it was.
- **`performance` is a profile of its own,** for full speed on the
  battery too. With `balanced` and `power-saver` it makes the three that
  the web console and the desktop offer by name.
- **The service *tune-battery* follows the battery.** It waits for the
  kernel's count of changes to the power supplies, so it costs nothing in
  between, and gives the kernel the profile again when that comes to
  something else. It ends at once on a machine without a battery. The
  service *tune* still gives the profile once at each boot and when one is
  chosen, and ends, so that whoever started it knows that it is done; a
  lock lets one of them at a time set the kernel's settings.
- **What is in use is a file,** `/system/live/tune/state/now.toml`: the
  profile chosen, the one in use, whether the machine runs on its battery
  and whether it saves power. `sessiond` watches it, and the window
  servers tell the programs of their sessions through `dukovo_power_v1`
  (ADR 1183), so that an app can put off what can wait.

## Alternatives

- **One service that stays,** in place of two. `service tune restart`
  would return before the profile is set, and `tune set` could not say
  what the machine cannot have.
- **Switching the profile itself on the battery.** An administrator's
  choice for a purpose, such as `vm-host`, would be lost whenever the
  machine is unplugged. A part of each profile keeps the choice and says
  in one file what it does on the battery and why.
- **Setting it for each person.** The settings are the whole machine's,
  and people share it.

## Consequences

- `tune recommend` no longer names `power-saver` for a machine that runs
  on its battery, as `balanced` follows it.
- A profile of an administrator's own with no `[on-battery]` does the same
  on the battery as before.
- The boot test `tune-battery` plugs a virtual laptop in and out and
  empties its battery.
