battery(1) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

battery - how full the batteries are, what they are doing and how long they last

# SYNOPSIS

*battery* [*--json*]

# DESCRIPTION

*battery* takes the machine's batteries together and says it in one line:

```
$ battery
72% on battery, about 3 h 10 min left
```

It reads _/kernel/class/power_supply_ (*radix-sysfs*(5)). A supply is a
battery when its _type_ is *Battery* and its _present_ is not 0.
Batteries are added up: the percent is the sum of their _energy_now_ over
the sum of their _energy_full_, rounded to the nearest whole percent
and at most 100, and with a battery that does not say its energy, the
mean of their _capacity_. The time is the energy to go over the power
the batteries draw or take now (_power_now_), so it follows the load
from one second to the next; the desktop's battery level and the
sign-in screen average the power over two minutes instead. A battery
that counts in amperes has no time.

The line is one of these:

*72% on battery, about 3 h 10 min left*
	A battery gives charge and none takes it. The time is until it is
	empty. Without one (no power drawn, or no energy in the files) it
	is *72% on battery*.

*72% charging, about 1 h 05 min until full*
	A battery takes charge. The time is until it is full, or left out
	as above.

*100%, full*
	Every battery says it is full.

*80%, plugged in, not charging*
	Nothing charges or runs down, as when a charger holds a battery
	back to spare it. With no adapter online, it is *80%, not
	charging*.

A time reads *about 2 h*, *about 3 h 10 min*, *about 25 minutes*,
*about 1 minute* or *less than a minute*. A machine with no battery
prints *No battery.*

*--json*
	Prints one line of JSON instead:

```
{"format":1,"percent":72,"state":"discharging","on_mains":false,"seconds_left":11400,"seconds_to_full":null}
```

	_format_ is the version of the document, 1. _percent_ is how full
	the batteries are, 0 to 100. _state_ is *charging*, *discharging*,
	*full* or *not-charging*: *charging* if any battery charges, else
	*discharging* if any runs down, else *full* if all are, else
	*not-charging*. _on_mains_ is whether an adapter powers the
	machine: any AC adapter or USB-C supply is online, or, with none
	shown, the state is not *discharging*. _seconds_left_ is the time
	until empty and is set only while discharging, _seconds_to_full_
	the time until full and is set only while charging; each is *null*
	when the files do not give it. On a machine with no battery all
	but _format_ are *null*.

# EXIT STATUS

0, with or without a battery. 1 for a mistake in the command line.

# FILES

_/kernel/class/power_supply_
	The batteries and adapters, a folder for each (*radix-sysfs*(5)).

_/kernel/supply_changes_
	How many times a supply has changed; it moves when an adapter goes
	online or offline, a battery's status or whole percent changes, or
	a battery comes or goes, and *poll*(2) says it readable then.

# SEE ALSO

*hardware*(8), *brightness*(1), *radix-sysfs*(5)
