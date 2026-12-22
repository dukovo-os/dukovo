<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1183. The graphical sign-in decides when a laptop sleeps, and tells its windows

- Status: Accepted
- Date: 2026-12-22

## Context

What closing the lid does depends on what is on the screens: whether
another monitor shows, whose session is in front, and whether a film
plays. sessiond knows those, and already locks sessions, turns the
screens off and warns of a low battery (ADRs 1123, 1124 and 1136).
Programs in a session want to know that the machine is about to sleep,
or that it runs on its battery, and there is no Wayland protocol for
either.

## Decision

- **sessiond asks for the sleeps** of a machine with a screen: when the
  lid closes and no other screen shows, after a time without input, from
  the sleep key, from Sleep in the power menu, and from the power button
  if it is set so. A program that keeps the screen on keeps the machine
  awake too; a closed lid ends that.
- **It gets the screens ready for every sleep,** whoever asked. The
  session in front locks if its person has it lock when the lid closes,
  the programs are told and have half a second, and the screens turn
  off. After a wake they turn on if a person woke the machine. If they
  did not, as when a timer did, they stay off, and the machine sleeps
  again once it was idle for long enough, or after a minute if its lid is
  closed.
- **It calls off a sleep that comes too late:** one the lid asked for when
  the lid opens before the machine sleeps, and one for idle when the
  person comes back.
- **An almost empty battery ends in a clean shutdown,** at 3 percent,
  one minute after the person at the screen is told, unless they plug the
  machine in. It can be set to sleep instead, which keeps what is open for
  as long as the rest lasts, and loses it then.
- **The machine sets it, not each person:** the keys are in
  `/system/settings/session.toml` (session.toml(5)), as the lid and the
  battery are the machine's, whoever sits at it. `session settings`
  changes them, sessiond takes a change over at once, and the web
  console's Hardware page has them. Built in, a laptop sleeps when its
  lid closes and after 15 minutes on the battery, and a machine that is
  plugged in never sleeps by itself, as others may be using it over the
  network.
- **Programs hear of it through `dukovo_power_v1`,** a protocol of the
  window server's own: whether the machine runs on its battery, whether
  it saves power, that it is about to sleep, and that it woke after so
  many seconds. Nothing is asked of a program, and nothing waits for one.
- **A lock comes before the sleep, never after.** The machine sleeps once
  the lock screen is what the screens would show.

## Alternatives

- **The window server as the one that asks.** Each session has its own,
  and the lid is closed on the sign-in screen too, where no session is.
- **The desktop portal's interfaces.** They need a message bus, which this
  system has none of.
- **Each person's own setting for the lid.** Two people signed in at once
  would each have the machine do something else, and one of them is not
  looking at it.
- **Sleeping instead of the shutdown** at 3 percent, as built in. What is
  left lasts for hours at most, and then everything open is lost without
  a word.

## Consequences

- A machine without a graphical sign-in sleeps only when it is asked to:
  its lid, its battery and its power button do what they did before.
- windowd.json(5)'s `lock_on_lid` now says whether the session locks when
  the machine sleeps, for any reason, as well as when the lid closes.
- Nothing wakes a machine over the network. The web console says so
  before it puts one to sleep, and offers a time after which it wakes by
  itself.
