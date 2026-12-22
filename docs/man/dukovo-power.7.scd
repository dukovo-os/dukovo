dukovo-power(7) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

dukovo-power - how a program hears that the machine sleeps, and what powers it

# DESCRIPTION

A program in a window can do better when it knows a little of the
machine's power: a mail program checks less often on the battery, a
player pauses before the machine sleeps, a chat says that its person is
away. The Wayland protocol *dukovo_power_v1* of the window server,
*windowd*(1), says these (ADR 1183). Every program may bind it.

A program built with the UI kit has nothing to do: the kit binds it and
hands on what it says. This page is for whoever writes a toolkit.

# THE PROTOCOL

The protocol's file is _dukovo-power-v1.xml_ of the window protocols.
The program binds the global *dukovo_power_v1*, version 1, which has one
request, *destroy*, and three events:

*state*(source, use)
	Where the power comes from, *mains* or *battery*, and how much of it
	the machine is to use, *normal* or *saving*. It is sent at once when
	the program binds the global, and when either changes. While the
	use is *saving* a program leaves out what the person does not miss:
	work that can wait, and motion that only decorates. A value the
	program does not know is *normal*.

*sleep*
	The machine is about to sleep. The program has half a second or a
	little more, and nothing waits for it: what it is in the middle of
	goes on after the sleep.

*wake*(seconds)
	The machine woke after so many seconds. A sleep that was called off
	has 0.

In a desktop that *desktop*(1) starts, which has no *sessiond*(8), the
global is there too: the source is *mains*, the use *normal*, and no
sleep is told.

# CLOCKS

*CLOCK_MONOTONIC* stands still while the machine sleeps, with every timer
and timeout on it, and *CLOCK_BOOTTIME* and the time of day go on
(ADR 1181). A program that shows a clock or a date reads it again at
*wake*. One that has no window compares the two clocks: they differ by
as long as the machine has slept since it started.

# SEE ALSO

*windowd*(1), *sessiond*(8), *power*(8), *dukovo-look*(7), *radix-vdso*(7)
