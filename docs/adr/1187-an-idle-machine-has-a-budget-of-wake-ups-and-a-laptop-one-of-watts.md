<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1187. An idle machine has a budget of wake-ups, and a laptop one of watts

- Status: Accepted
- Date: 2026-12-22

## Context

What an idle machine draws gets worse one small change at a time: a
service that looks at a file every second, a driver whose timer is not
stopped. None of them is noticed by itself, and after a year the battery
lasts an hour less. The boot test `services-at-rest` holds each service
to a number of waits, and saw nothing of the kernel's own threads or the
devices' interrupts.

## Decision

- **`services-at-rest` holds the whole machine to a budget** as well. It
  sums how often every processor woke from its idle states in the half
  minute, whatever woke it, and fails above a number set from what a run
  has with room for a slow host. It runs on the pull requests that touch a
  service, the scheduler or a driver that works by a timer.
- **The battery gate** compares a laptop with itself on other systems, as
  the speed gate does for the kernel. `lab/battery` has one script for
  Dukovo and Linux and one for Windows, which count the energy a battery
  gives while the laptop shows a still desktop and while it sleeps, and
  one that puts the results side by side. Dukovo may draw no more than the
  current Ubuntu LTS on the same laptop.
- **Two lab tests write down what a build draws,** `laptop/drain-idle`
  and `laptop/drain-asleep`, with the gate's script on a laptop that runs
  on its battery. They
  hold it to no number, as that is each laptop's own; the results of
  two builds are compared.

## Alternatives

- **Watts in CI.** A virtual machine has none, and the host that runs it
  shares its power with others. Wake-ups are what a virtual machine
  counts as well as a real one, and what costs an idle laptop the most.
- **A budget for each interrupt.** It names the culprit at once, and has
  to be kept for each device of each machine. `power usage` and
  `/kernel/interrupts` name it when the budget is exceeded.

## Consequences

- A change that has an idle machine wake more must say why, and raise the
  budget in the same pull request.
- The gate's runs with web pages and with a video wait for a browser and
  a media player (docs/deferred.md).
