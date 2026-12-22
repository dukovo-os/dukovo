power(8) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

power - put the machine to sleep, keep it awake, and say how it last slept

# SYNOPSIS

*power* [*status*] [*--json*]

*power sleep* [*--for* _TIME_]

*power awake* [*--why* _WHY_] _COMMAND_ [_ARGUMENT_...]

# DESCRIPTION

A machine that sleeps stops every program where it is and rests its
devices, and goes on from there when it wakes (ADR 1180). Nothing is
closed and nothing is lost, as long as it has power. It wakes when its
power button, a key or a mouse button is pressed, when its lid is
opened, when its battery is almost empty and the machine is to shut
down then (*session.toml*(5)), when it has to turn off because it is
too hot or its UPS or its host says so, and at the time *--for* gives.
Nothing wakes it over the network.

*power* asks *spark*(8), at _/system/live/spark/power_ (ADR 1182). On a
machine with a graphical sign-in, *sessiond*(8) puts it to sleep too:
when the lid closes and when nobody uses it (*session.toml*(5)).

# COMMANDS

*power*, *power status*
	Says who keeps the machine from going to sleep by itself, with the
	process and its user, and how it last slept: for how long, until
	when, and what woke it. For a sleep of a minute or more it says for
	how much of it the processors rested. Well under 100 percent means
	that a device kept interrupting them, which
	_/kernel/interrupts_ shows. Anyone may ask.

*power sleep* [*--for* _TIME_]
	Root only. Puts the machine to sleep and returns once it is awake,
	saying what woke it. The session at the screen locks first, if its
	person has it lock when the lid closes. What keeps the machine
	awake does not keep it from this. _TIME_ is a number of seconds, or
	numbers with units: *90s*, *15m*, *8h*, *1h30m*, *2d*.

*power awake* [*--why* _WHY_] _COMMAND_ [_ARGUMENT_...]
	Runs _COMMAND_ and keeps the machine from going to sleep by itself
	until it ends. A sleep that a person asks for comes all the same,
	as does the one for a closed lid. _WHY_ is what *power status*
	shows, and the command's own line if it is left out. Anyone may;
	each user may have four of these at once.

# OPTIONS

*--json*
	With *status*: prints Spark's answer, one JSON object. _awake_ is a
	list, the oldest first, of who keeps the machine awake: _who_ and
	_why_ in their own words, and _pid_ and _user_, which Spark knows.
	_sleeps_ is how often the machine has slept since it started.
	_last_ is its last sleep, or *null*: _woke_at_ in seconds since
	1970, _seconds_ and _at_rest_, how long it slept and for how much
	of that its clock stood still, and _woken_by_: *timer*,
	*power-button*, *lid*, *key*, *battery* or *system*.

# EXIT STATUS

0 when it was done. 1 when the machine did not sleep or Spark could not
be asked, 2 for a mistake in the command line, and 4 when only root may.
*power awake* ends with the status of _COMMAND_.

# EXAMPLES

Sleep until morning, or until somebody comes:

```
$ elevate power sleep --for 8h
Woken by the lid after 7 h 12 min.
```

Copy the photos without the laptop falling asleep:

```
$ power awake --why "copying the photos" rsync -a ~/photos nas:photos/
```

# FILES

_/system/live/spark/power_
	Spark's power socket (*spark*(8), *POWER SOCKET*).

# SEE ALSO

*session*(1), *battery*(1), *shutdown*(8), *hardware*(8), *spark*(8), *sessiond*(8), *session.toml*(5)
