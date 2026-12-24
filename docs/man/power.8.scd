power(8) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

power - put the machine to sleep, keep it awake, and say what uses its power

# SYNOPSIS

*power* [*status*] [*--json*]

*power sleep* [*--once*] [*--for* _TIME_]

*power awake* [*--why* _WHY_] _COMMAND_ [_ARGUMENT_...]

*power usage* [*--for* _TIME_] [*--all*] [*--json*]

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

*power sleep* [*--once*] [*--for* _TIME_]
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

*power usage* [*--for* _TIME_] [*--all*] [*--json*]
	Counts for ten seconds, or for _TIME_, and says what the machine
	drew from its battery, how much of the time its processors rested
	and how often one of them woke, and which programs used the most
	(ADR 1186). Anyone may ask; root also sees what the processors drew
	where they count it (*radix-sysfs*(5)). See *WHAT USES THE POWER*.

# WHAT USES THE POWER

*power usage* lists programs, the one that costs the most power first, by
name and with the number of its processes if there are several:

*WAKES/S*
	How often it waited for something and was woken, in a second. Each
	wake-up can end a processor's rest. A program that nobody uses
	should be near 0.

*CPU%*
	Its time on the processors, in percent of one of them.

*SHARE%*
	Its share of what the programs cost together: its time on the
	processors and its wake-ups, each counted as a tenth of a
	millisecond of that time. Nothing measures what one program draws,
	so this is an estimate.

*WATTS*
	That share of what the processors drew, for root.

What the machine drew is the battery's word for it at the start and the end
of the count. From five minutes on it is counted by the energy that left the
battery, which is exact. A machine that is plugged in draws nothing from its
battery, so only the processors' part is known. The kernel's own threads are
not programs and are not listed: a device that keeps interrupting shows in
_/kernel/interrupts_.

# OPTIONS

*--all*
	With *usage*: lists every program that did anything, and not only
	the first 15.

*--for* _TIME_
	How long to sleep or to count. See each command.

*--once*
	With *sleep*: leaves a machine awake that woke in the last ten
	seconds, says so and ends with 0. For a program that may ask twice
	for one sleep, as a browser does when it loses its connection to the
	machine.

*--json*
	With *usage*: prints one JSON object. _seconds_ is how long it
	counted, _on_battery_ whether the machine runs on its battery,
	_battery_watts_ what it drew, and _battery_seconds_ how long
	the battery lasts at that. _processor_watts_, _rested_percent_ and
	_wakes_per_second_ are the processors'. _programs_ lists every
	program: _name_, _processes_, _wakes_per_second_, _cpu_percent_,
	_share_percent_ and _watts_. What is not known is *null*.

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

Find out what empties the battery, over five minutes:

```
$ elevate power usage --for 5m
```

Copy the photos without the laptop falling asleep:

```
$ power awake --why "copying the photos" rsync -a ~/photos nas:photos/
```

# FILES

_/system/live/spark/power_
	Spark's power socket (*spark*(8), *POWER SOCKET*).

# SEE ALSO

*session*(1), *battery*(1), *tune*(8), *shutdown*(8), *hardware*(8), *spark*(8), *sessiond*(8), *session.toml*(5)
