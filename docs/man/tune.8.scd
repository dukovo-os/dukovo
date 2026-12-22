tune(8) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

tune - performance profiles: the kernel's few settings for speed, power
and waiting, chosen together

# SYNOPSIS

*tune* [*--json*]

*tune list*

*tune show* _name_

*elevate tune set* [_name_] [*--saver-below* _percent_]

*tune recommend*

# DESCRIPTION

The kernel has a few settings that trade one good thing for another, such
as how long a thread runs before another gets its turn, or how far ahead a
disk is read (*radix-kernel-settings*(2), ADR 0476). A _profile_ is a
choice of values for the settings that suit one kind of machine, with the
reason for each. *tune* shows the profiles and the one in use, and
*elevate tune set* chooses one.

A profile sets only the settings it lists. Every other setting is put back
to the value the kernel started with, so a profile changes nothing it does
not name, and changing from one profile to another leaves nothing of the
first. The default profile, *balanced*, lists none for a machine that is
plugged in: it runs as it starts. A machine nobody chose a profile for runs
it.

The choice is kept in _/system/settings/tune.toml_ and given to the kernel
by the *tune* service (*service*(8)). It and *tune-battery* (*ON THE
BATTERY*) are the only services that may set the kernel's settings
(*admin.tune* in *service.toml*(5)). It runs at each
boot, because the kernel keeps nothing when the machine stops, and again
whenever a profile is chosen. A setting this machine cannot have, such as
an energy preference on CPUs whose speed the firmware keeps, is said in one
line and the rest of the profile is set.

# ON THE BATTERY

A profile may list settings that take the place of its others while the
machine runs on its battery (ADR 1185). The service *tune-battery*
(*service*(8)) waits for the charger to be plugged in or pulled, and for the
battery's charge to change, and gives the kernel the profile again when
that comes to something else. It costs nothing while it waits, and ends at
once on a machine without a battery.

While the battery is low the machine uses *power-saver*, whatever profile
is chosen: from 20 percent down, or the charge that *--saver-below* gave,
until it is plugged in or 2 percent above that. The choice stays as it was.

_/system/live/tune/state/now.toml_ says what is in use. *sessiond*(8)
reads it, and tells the programs on the screen while *power-saver* is in use
that they are to use less power (*dukovo-power*(7)).

# IN A VIRTUAL MACHINE

On a virtual machine, the first start after an install leaves one notice
for the sign-in screens, that *elevate tune set vm-guest* suits the
machine. It is given once; choosing any profile, *balanced* among them,
ends it.

# COMMANDS

With no command, *tune* shows the profile in use and each setting's value.
Everyone may run it and the commands that only read.

*tune*
	The profile chosen, and whether an administrator chose it or it is
	the default, with what it is for; on the battery, whether its
	settings for that are in use, or *power-saver* for a low battery;
	then each of the kernel's settings and its value. A *\** before a
	setting marks one the profile set. A setting the profile asks for that is not in effect,
	because this machine cannot have it, says so.

*list*
	Each profile with what it is for, the one in use marked *(in use)*.
	While a low battery has *power-saver* in use, the one that was
	chosen is marked *(chosen)*.

*show* _name_
	What the profile _name_ is for, each setting it sets with its value
	and the reason it gives that value, and that every other setting is
	at its start value.

*set* [_name_] [*--saver-below* _percent_]
	Chooses the profile _name_ and has the *tune* service give it to the
	kernel; the command returns when that has been done. Choosing a
	profile needs an administrator: run it with *elevate*(8). It says
	*the profile is* _name_, and then a line for each setting the
	machine could not have. A name that no profile has is refused and
	the choice stays. A profile whose value the kernel refuses, or that
	names a setting this kernel lacks, ends the service with a failure,
	and *set* fails with it. *--saver-below* says at which charge a low
	battery has *power-saver* in use, 0 to 100 percent, 0 for never;
	without _name_ the profile stays.

*recommend*
	The profile that fits this machine and why: *vm-guest* in a virtual
	machine, otherwise *balanced*; and the command that chooses it, or that it is the one in
	use.

*apply*
	What the *tune* service runs, and not a command for people: it gives
	the kernel the settings of the profile in use through the capability
	the service holds, and prints what it set.

*follow*
	What the *tune-battery* service runs, and not a command for people:
	as *apply*, again whenever the battery changes what the profile
	comes to.

# OPTIONS

*--json*
	With no command: prints one JSON object, for the web console and
	scripts. _chosen_ and _in_use_ are profiles' names;
	_by_administrator_ says whether somebody chose it. _on_battery_,
	_low_ and _saving_ say whether the machine runs on its battery,
	whether that is low, and whether *power-saver* is in use.
	_saver_below_ is the charge at which it is low, 0 for never, and
	_battery_ whether there is one. _recommended_ is the profile that
	fits the machine, and _profiles_ a list of each there is, its _name_
	and _description_.

# PROFILES

Each profile is a file in _/system/resources/tune_, a description, the
settings it sets in the table *[settings]*, and those it sets on the
battery in *[on-battery]*, each with a comment above it that *tune show*
gives as the reason. The profiles Dukovo has:

*balanced*
	The default. Sets nothing while the machine is plugged in. On its
	battery the CPUs lean to saving power, and PCI Express links, SATA
	links, NVMe drives and the USB devices that nothing uses rest.

*benchmark*
	Steady timings: the CPUs are held at their base frequency, for
	timings that are compared with another system's (ADR 0557). Turbo
	is off, each CPU is held at its highest level, and the energy
	preference is *performance*.

*throughput*
	Most work done a second, for servers and builds: the CPUs lean to
	speed, the slice is 6000 microseconds, and reads go 1024 KiB ahead.

*low-latency*
	Quick answers, for a machine people work at: the CPUs lean to speed,
	no PCI Express link rests, and the slice is 1000 microseconds, so a
	waiting thread gets its turn sooner.

*performance*
	Full speed, on the battery too: the CPUs lean to speed and no PCI
	Express link rests.

*power-saver*
	Less power, for a laptop whose battery must last: the CPUs lean to
	saving power, links, drives and unused USB devices rest, and the
	slice is 4000 microseconds. On the battery the CPUs do not run above
	their base frequency.

*vm-host*
	A machine that runs virtual machines: the CPUs lean to speed, the
	slice is 6000 microseconds and the read-ahead is 512 KiB, which
	serves many guests reading at once.

*vm-guest*
	A virtual machine, whose host sets the CPUs' speed: the slice is
	4000 microseconds and the read-ahead 512 KiB. It leaves the energy
	preference alone, as a virtual CPU has none to set.

# THE SETTINGS

*cpu.energy_preference*
	How the CPUs trade speed against power: *firmware* (the start
	value), *performance*, *balance_performance*, *balance_power* or
	*power*. Only CPUs with a hardware power control take any but
	*firmware*; QEMU's usually have none.

*cpu.boost*
	Whether the CPUs may run above their base frequency: *on* (the
	start value) or *off*. Only CPUs with a hardware power control take
	*off*; QEMU's usually have none.

*cpu.speed*
	Whether each CPU picks its speed within its range, *chosen* (the
	start value), or is held at the top of it, *highest*, which is the
	base frequency while *cpu.boost* is *off*. Only CPUs with a
	hardware power control take *highest*.

*sched.slice_us*
	The base slice of the fair scheduling class, 500 to 20000
	microseconds, 3000 at start.

*pci.link_power*
	Whether a PCI Express link with nothing to carry rests (ADR 1184):
	*firmware* (the start value) leaves each as the firmware set it,
	*performance* keeps all awake, and *save* lets each rest in its L1
	state whose two ends have it. A machine whose firmware keeps its
	links to itself takes only *firmware*.

*sata.link_power*
	Whether the link to a SATA disk rests while it carries nothing:
	*performance* (the start value) or *save*. Disks known not to bear
	it are left alone.

*nvme.idle_power*
	Whether an NVMe drive goes to its resting states while it is idle:
	*save*, or *performance* (the start value), which leaves the drive
	as its maker set it. With *save* the first read after a pause waits
	up to a tenth of a second. Drives known not to bear it are left
	alone.

*usb.unused*
	Whether a USB device that no driver runs, such as a fingerprint
	reader, is suspended: *on* (the start value) or *suspended*. A device
	that charges from its port is left alone.

*disk.read_ahead_kib*
	How far ahead the page cache reads a file read in order, 0 to 1024
	KiB in steps of 4, 128 at start.

*net.congestion*
	The congestion control of new TCP sockets: *cubic* (the start
	value) or *reno*. No profile sets it.

The kernel's lines are in _/kernel/settings_, a file each, readable by
everyone (*radix-sysfs*(5)).

# FILES

_/system/resources/tune/_name_.toml_
	The profiles.

_/system/settings/tune.toml_
	The profile an administrator chose, as *profile = "name"*, and
	*saver-below = percent*. Without them, the default applies, and 20.

_/system/settings/spark/services/tune.toml_, _tune-battery.toml_
	The services that give the kernel the profile, copies of those in
	_/system/resources/default-settings/spark/services_.

_/system/live/tune/state/now.toml_
	What the kernel was last given: _chosen_, _in\_use_, _on\_battery_,
	_low_ and _saving_, as with *--json*.

_/kernel/settings/_
	The kernel's settings and their values.

_/system/state/tune/vm-notice_
	Marks that the notice about virtual machines was given.

# EXIT STATUS

0 when it did what was asked; 1 for a mistake in the command line, a name
that is no profile, a refusal because it was not run as an administrator,
a profile the kernel did not take whole, and an error reading or writing a
file. A setting this machine cannot have is not a failure.

# EXAMPLES

The profile in use and the settings:

```
tune
```

What a profile does, and the one that fits this machine:

```
tune list
tune show throughput
tune recommend
```

Have a laptop save power from 30 percent down:

```
elevate tune set --saver-below 30
```

Choose the profile for a virtual machine, then go back to the default:

```
elevate tune set vm-guest
elevate tune set balanced
```

# SEE ALSO

*radix-kernel-settings*(2), *radix-sysfs*(5), *service.toml*(5),
*service*(8), *elevate*(8), *spark*(8), *power*(8), *dukovo-power*(7), *lscpu*(1)
