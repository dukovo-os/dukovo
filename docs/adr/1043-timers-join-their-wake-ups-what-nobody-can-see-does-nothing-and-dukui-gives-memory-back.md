<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1043. Timers join their wake-ups, what nobody can see does nothing, and DukUI gives memory back

- Status: Accepted; built in part: timers, streams, frames, power, sleep and `trim` (Phase 23a, 5b); a notice of memory pressure, and a report of how hot the machine runs, wait for the system to give one
- Date: 2026-12-22

## Context

A laptop's battery goes to programs that wake up. One app that polls each
second keeps the processor from its deep sleep, ten of them with timers of
their own wake it ten times, and an animation in a window behind another
draws frames for nobody. Asking each app's author to think of it does not
work: what costs nothing must be what an app gets without asking.

## Decision

- **A subscription is part of the state.** `subscriptions()` returns the
  timers, streams and files the state asks for now, as `view()` returns
  what it shows, and DukUI starts and stops them as the answer changes. A
  timer that was forgotten cannot run on.
- **`every` fires on whole intervals of the person's clock**, so all the
  apps with a timer each minute wake the machine once, and a clock shows
  the new minute as it begins. It fires once at the start, once after a
  sleep or a change of the clock, and never catches up.
- **A timer may be late**, by a hundredth of its wait and a second at most
  unless `.tolerance(..)` says more. On battery, or while the machine
  saves power, DukUI takes the roundest moment within the tolerance, which
  every other app takes too.
- **What nobody can see does nothing.** The timers of a component whose
  window is hidden wait, and fire once as it shows; `.in_background()` is
  for the few that may not. A stream with `.reconnect(..)` lets its
  connection go meanwhile. A window behind others draws no frame.
- **An animation that runs by itself shows at most 60 frames a second on
  battery, and 30 while the machine saves power or runs hot.** Scrolling
  and what follows the person's hand keep the display's rate.
- **`Background` tasks give way.** On battery they run one at a time.
  Below a fifth of the charge, and while the machine saves power, those
  not started are held for 15 minutes at most. What the person made is
  never held: a task with `.latest`, as saving is, and a stored model's
  file are written whatever the power.
- **`system::power()` is a system value.** A view, a subscription or a
  command reads the source, the charge, the saving and the heat, and
  hears of a change as `SystemEvent::Power`. The window server says the
  first and the third (`dukovo-power-v1`), and the kernel's files of the
  power supplies the charge.
- **The charge comes in steps of 5 percent, each up to two minutes late
  at random.** Two apps that both saw the charge fall at one instant would
  know that they run on one machine.
- **DukUI gives memory back.** `trim(level)` runs on every model and
  component, after DukUI's own caches of pictures, glyphs and shaped text
  went. Its level says why: `Hidden` once nobody has seen a window of the
  app for 30 seconds, `Low` and `Critical` when the system asks.
- **A window at rest has two buffers.** One shows and the next frame goes
  into the other. A window that begins or moves quickly takes a third while
  the window server has both, and frees it 5 seconds after the last frame
  that needed it. That is a third of its buffers, 8 MiB at 1080p.

## Consequences

- An app that shows a clock, polls a server and animates a spinner costs
  nothing while its window is minimized, with no code for it.
- An app that must do something at an instant while nobody looks says so
  in its source, where a review sees it.
- `Low` and `Critical` run only in tests until the system tells programs
  that memory is short, and `thermal()` is always `Nominal`.
  docs/deferred.md names both.

## Alternatives

- **Timers a command starts and stops.** Each one is a pair of calls, and
  the forgotten second one is the bug this is to prevent.
- **The kernel's timer slack alone.** It knows no app's intent: a clock's
  minute and a poll that may wait five look the same to it.
- **Leaving hidden windows to the window server.** It can stop asking for
  frames, and does, but the app's timers would go on.
