<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1181. The kernel's clock stands still while the machine sleeps

- Status: Accepted
- Date: 2026-12-22

## Context

A sleeping machine must not be woken by its own bookkeeping. The kernel
has threads that look at something every second or every minute, and so
has nearly every program; if their timers go on, the CPUs of a machine
that sleeps to idle (ADR 1180) are woken all night. And a program that
gave a server thirty seconds to answer should not find in the morning
that it waited for eight hours.

Linux answers both with one rule: CLOCK_MONOTONIC does not count the
time a machine is suspended, and CLOCK_BOOTTIME does. Programs are
written for that.

The clock is the CPUs' time-stamp counter, which nothing stops, and is
read without a lock on every CPU and in every program, through the
page the kernel shares with them (vdso(7)).

## Decision

- **CLOCK_MONOTONIC stands still,** with every timer and timeout on it.
  CLOCK_BOOTTIME and the time of day go on, and timers on those that came
  due meanwhile end when the machine wakes. The page of the clocks holds
  how long the machine has slept, which reading CLOCK_BOOTTIME adds.
- **Every futex wait that has an end returns as the machine wakes,** as
  if its word had been woken. A C library makes a wait for a time of day
  one for the time left until then, which stood still; it looks at its
  clock again after any wake-up, and so finds that the time has come.
- **The clock stands only while every CPU rests.** The CPUs agree on it
  in rounds, with one atomic word (`kernel/hal/src/standstill.rs`). The
  thread that puts the machine to sleep asks for a round. Each CPU joins
  from its idle loop if nothing is due on it within 50 milliseconds,
  and the last one to join makes the clock stand. The first interrupt on
  any CPU starts it again before the interrupt's handler runs, so that no
  code ever sees it standing. The time that passed is taken off by moving
  the counter's zero.
- **A round that does not come together is given up,** and nothing was
  late for it, as a CPU with something due soon did not join. After
  twenty of those in a row, what is due soon no longer keeps a CPU out:
  a thread that looks at its device every few milliseconds would
  otherwise keep the clock running all night.
- **The protocol is model checked:** `Standstill.tla` holds that the
  clock stands only while every CPU rests, that a CPU has its timer set
  again before anything runs on it, and that an interrupt ends every
  round. Tests on the host drive the same code with threads.

## Alternatives

- **Letting the clock run** and setting every timer aside while the
  machine sleeps. The timers of all programs then end at once at the
  wake, each reading that hours went by, and every timeout in progress
  fails.
- **Stopping the other CPUs** with an interrupt that holds them in the
  kernel. They would rest no deeper than that wait allows, and the
  chipset rests only when all CPUs do.
- **One long sleep that takes interrupts with the clock standing.** A
  driver's handler that measures time or waits for its device would see
  a clock that does not move, and could wait forever.

## Consequences

- An interrupt that is no reason to wake starts the clock for as long as
  it is handled, which is a millisecond or so of time for the programs'
  timers, though none of them runs.
- How well a machine sleeps is one number: the time its clock stood out
  of the time it slept. power(8) shows it.
- The idle loop pays one branch on the way out of a rest, and only when
  the CPU did rest.
