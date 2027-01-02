<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1182. Every sleep goes through Spark's power socket

- Status: Accepted
- Date: 2026-12-22

## Context

Several programs want the machine to sleep: the graphical sign-in when
the lid closes, a person at a terminal, the web console. Others have to
do something first, such as lock the screen, or want it to stay awake
while they work. Spark alone holds the capability that puts the machine
to sleep, as it does the one that powers it off (ADR 0099), and it is
the one program that runs on while the others are stopped.

On Linux systems these are the login manager's inhibitor locks, which
delay or block a sleep, reached over a message bus.

## Decision

- **Spark has a socket for it,** `/system/live/spark/power`, whose words
  are lines of text (`spark-api`, spark(8)). It is apart from Spark's
  control socket, which is for administrators and takes one request at a
  time: anyone may connect here, and connections stay open.
- **`sleep`** is root's and the graphical sign-in's. Spark tells every
  watcher, waits until each says it is ready, for five seconds at the
  most, puts the machine to sleep, and answers once it is awake with why
  it woke and after how long. It may say when to wake.
- **`watch`** hears of every sleep before and after it. As it gets ready it
  may name the charge of the battery that wakes the machine, since it is
  the one that does something then, whoever asked. With `button` it
  gets the presses of the power button too, and it hears that the machine
  is about to shut down (ADR 1129). A press that the watcher
  does not take in three seconds powers the machine off, so that the
  button works when the program that watches hangs.
- **`awake`** is anyone's. It keeps the machine from a sleep that nobody
  asked for, which is the sign-in's `sleep idle`, and never from one that
  a person did. It holds until the connection closes, so a program that
  ends or crashes lets go of it.
- **`status`** says who keeps the machine awake, in the name and words
  they gave with the process and user Spark knows, and how the last
  sleep went.
- **power(8) is the command:** `power sleep`, `power awake COMMAND` and
  `power status`, and `systemctl suspend` names the first.

## Alternatives

- **Letting a program block a sleep** that a person asks for. The person
  closes the lid and puts the laptop in a bag; a machine that stays on
  there for a download is hot and empty an hour later.
- **The sign-in as the owner.** A server has none running, and the
  machine sleeps there too.
- **A file to write to,** as Linux's `/sys/power/state`. It has no way to
  tell others first, or to say who keeps the machine awake.

## Consequences

- Any user may keep the machine from sleeping by itself. A user has four
  connections, all users but root sixteen, and `power status` names each.
- A program that must see every sleep connects once and answers in time.
  Ordinary windows do not: they hear of it from the window server
  (ADR 1183).
