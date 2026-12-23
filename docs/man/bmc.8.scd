bmc(8) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

bmc - show a server's baseboard management controller: its sensors, its
event log, its inventory and its network settings, its clock and watchdog,
the power the machine draws, and change what it can: blink its identify
light, set what the next start boots from, restart it, cap the power,
change its address and manage its accounts

# SYNOPSIS

*bmc* [*--json*]

*bmc sensors* [*--json*]

*bmc events* [*--clear* [*--keep* _file_]] [*--json*]

*bmc fru* [*--json*]

*bmc identify* [_seconds_ | *on* | *off*] [*--json*]

*bmc status* [*--json*]

*bmc boot* [*--json*]

*bmc boot next* *none* | *network* | *disk* | *setup* | *cd* [*--json*]

*bmc clock* [*--json*]

*bmc clock set* [*--json*]

*bmc watchdog* [*--json*]

*bmc reset* [*--json*]

*bmc power* [*--json*]

*bmc power cap* _watts_ | *off* [*--json*]

*bmc asset-tag* [_text_ | *--none*] [*--json*]

*bmc lan* [*--json*]

*bmc lan set address* _address_*/*_prefix_ [*gateway* _gateway_] [*--check*] [*--json*]

*bmc lan set dhcp* [*--check*] [*--json*]

*bmc users* [*--json*]

*bmc users add* _name_ *--may* *administer* | *operate* | *look* [*--json*]

*bmc users password* _name_ [*--json*]

*bmc users on* | *off* _name_ [*--json*]

*bmc users may* _name_ *administer* | *operate* | *look* [*--json*]

# DESCRIPTION

A server has a baseboard management controller (BMC): a small computer on
the board that watches the fans, the power supplies, the temperatures and
the voltages whether the system runs or not, keeps a log of what it saw,
and answers on a network port of its own. bmc talks to it from the
machine it is in, through the kernel's IPMI interface, _/devices/ipmi0_,
with the commands of the IPMI 2.0 specification. A machine with no BMC, or
one the kernel does not reach, has no such file, and bmc says so:
_this machine has no BMC that Dukovo reaches_.

The interface is for an administrator: its file belongs to root. Run bmc
with *elevate*(8); a person who is not one is told so, in one line.

*bmc* says what the BMC is: its maker, its firmware, the version of IPMI
it speaks, the functions it offers, the machine's GUID, the address of
its network port, its clock against this machine's, and its watchdog timer.
A BMC that lacks the clock or the watchdog says so.

*bmc sensors* lists every sensor in the BMC's sensor data repository with
what it reads now: a temperature, a fan's speed, a voltage, a current or
a power in the unit of the sensor, converted as the sensor's record says,
and its state: *ok*, or the worst threshold it has crossed. A sensor that
has states, not a number, such as a power supply's, shows the states it is
in. A sensor that the BMC cannot read, or whose scanning is turned off, is
shown as *unavailable* or *scanning disabled*; one that belongs to another
controller on the board, which this program cannot ask, is shown as *not
reachable*.

*bmc events* lists the BMC's system event log, the oldest first: when each
event was logged, which sensor it came from, and what happened, as in
_upper critical going high, asserted_, with the reading and the threshold
for a threshold event. A BMC whose clock was not set logs the seconds
since it started, shown as _start +00:01:40_. The log is not changed. With
*--clear*, bmc shows the log and then erases it, with the reservation the
specification asks for, and waits for the erase to end. With *--keep*
_file_ as well, bmc first writes the log to _file_ as the one line of JSON
that *bmc events --json* prints, for its owner alone (mode 0600), and does
not erase the log when it cannot write it. When the BMC logs an entry while
the log is read, bmc reads it again before erasing it. A file that is there
is replaced, and a folder that is not is made.

*bmc fru* shows the BMC's inventory of the board: the chassis, the board
with the date it was made, and the product, each with its part number,
serial number and the other fields it has.

*bmc identify* turns on the light or beeper that finds the machine in a
rack, for _seconds_ (1 to 3600, 15 without one), until it is turned off
with *on*, or off with *off*. The BMC counts an interval of up to 255
seconds. For a longer one bmc turns the light on until it is turned off and
writes the time it is due to _/system/live/metrics/identify-until_, and
*metricsd*(8) sends the BMC the seconds that are left, 255 at most, at each
of its steps, and turns the light off when the time comes. If metricsd stops,
the light goes off by itself within 255 seconds of its last step; with
steps longer than that (*metricsd run --step*) it goes off between them.
Any other *identify* takes the due time away.

*bmc status* says what the chassis reports: whether the power is on, the
state of the identify light, whether it sees a drive or a cooling fault, and
what caused the last change of the power state (AC lost, a power fault, an
overload, an interlock, or a command). A BMC that does not say whether it
reports the identify state shows it as not told.

*bmc boot* shows what the next start boots from, as the BMC has it: the
firmware's own order, the network, the first disk, the firmware's setup or
the CD or DVD drive, whether the request holds for the next start only,
and whether the firmware is asked to boot in EFI mode.

*bmc boot next* sets what the next start, and only that one, boots from.
The BMC keeps the request until the system starts again, not for the
60 seconds it would otherwise, so that a shutdown that takes longer does
not lose it. *none* takes the request back. Restart the machine afterwards
(*reboot*(8)). The EFI mode is left as the BMC has it.

*bmc clock* shows the BMC's clock, the one that stamps its event log,
against this machine's, and by how much the BMC's is behind. *bmc clock set*
sets the BMC's clock from this machine's. A BMC whose clock was not set counts
the time since it started, which *bmc clock* shows as _start +00:01:40_.

*bmc watchdog* shows the BMC's watchdog timer: who set it (the BIOS, the
operating system), whether it runs, what it does at zero (a hard reset, a
power off, a power cycle, or nothing), the count it starts from and what is
left of it, and which timer expired last.

*bmc reset* restarts the BMC (a cold reset). The machine goes on running;
the BMC answers nothing for a minute or so, its fans may run loud while it
starts, and a session over its network port ends. bmc waits up to 60 seconds
for it to answer again, says so, and says after how many seconds it did.

*bmc power* shows what the machine draws, from the BMC's DCMI power
management: now, the lowest, the highest and the average over the BMC's
period, and the cap, if one is set. *bmc power cap* sets a cap of _watts_
(1 to 65535) and turns it on; the BMC's action when the machine stays over it
is kept if the BMC has a limit, and is otherwise only an entry in the event
log, never a power off. *bmc power cap off* turns the cap off. A BMC without
DCMI power management says so.

*bmc asset-tag* shows the BMC's asset tag, the text that tells a machine in a
rack from another (DCMI). With _text_ it sets it, 1 to 63 printable ASCII
characters; *--none* clears it.

*bmc lan* shows the settings of the BMC's network port: how it gets its
address, the address, netmask, default gateway, MAC address and VLAN. The
port is the first channel of the BMC whose medium is 802.3 LAN.

*bmc lan set address* gives the port a static address with its prefix
length, and the default gateway if one is given; without one the BMC is left
with none (0.0.0.0). *bmc lan set dhcp* has it ask a DHCP server. Both change the BMC's own network, so that a BMC
reached over it can be lost: run them from the machine itself. The change
is made between the "set in progress" and "set complete" writes the
specification asks for, and is refused, in a line, while another change is
in progress. An address that answers a ping before the change and is not the
BMC's own is refused: another machine has it. When the BMC refuses a value
or does not answer part way, or bmc is stopped by a signal (Ctrl-C) before
it is done, bmc puts the old settings back and says so; if that fails too, it
says what the BMC has now. Afterwards bmc shows the settings as the BMC now
has them.

With *--check*, bmc then pings the new address from this machine for up to
120 seconds, saying what it does as it goes, and keeps the change when the
address answers. When it does not, bmc puts the old settings back, says so,
and exits with status 1. With DHCP bmc asks the BMC for the address it has
as it gets one. The check needs the management network to be reachable from
this machine, which many sites do not allow; without *--check* the change is
kept as it is made.

*bmc users* lists the accounts that may sign in to the BMC over its network
port: each one's number, name, what it may do there (*administer*,
*operate*, *look*, or *none*) and whether it is turned on. A BMC made by
Dell, Supermicro or Lenovo comes with an account of its maker's, with a
password printed in the maker's manuals (root, ADMIN and USERID). bmc tests
whether that account still has that password, once, with the
specification's test of a password, which changes nothing, and says so in a
line under the list, with the command that changes it. A BMC that counts
failed tests toward locking an account counts this one test.

*bmc users add* makes an account in the first free number, with what it may
do, and turns it on. It asks for the password twice on a terminal, and
otherwise reads it as one line of its input; it is never an argument. A
name is 1 to 16 characters, letters, digits and the signs of a US keyboard
but a space; a password is 1 to 20 of the same and the space. A name the BMC
has already, or a BMC with no free number, is refused, and an account whose
password or rights the BMC refuses is taken away again. *bmc users password*
gives an account a new password, read the same way. *bmc users on* and
*off* turn an account on and off, and *bmc users may* changes what it may
do. Each then lists the accounts as *bmc users* does.

# OPTIONS

*--json*
	Print the answer as JSON instead of text. See *JSON*.

*--clear*
	With *events*, erase the log after showing it.

*--keep* _file_
	With *events --clear*, write the log to _file_ first.

*--check*
	With *lan set*, ping the new address and keep it only if it answers.

*--none*
	With *asset-tag*, clear the tag.

*--may* *administer* | *operate* | *look*
	With *users add*, what the new account may do over the network:
	change anything, run the machine (power, sensors, the event log)
	without changing the BMC's settings, or only look.

# JSON

Each command prints one line of JSON (ADR 0541): an object whose first
member is *"format": 1*. A member the BMC does not give is _null_. Times
are RFC 3339 in UTC.

*bmc --json* has _manufacturer_id_ (the IANA enterprise number),
_manufacturer_ (its name, or _enterprise N_), _product_id_, _device_id_,
_firmware_ (as _3.20_), _ipmi_version_, _functions_ (a list of words),
_guid_, _lan_, which is the object of *bmc lan --json* or _null_, _clock_,
which is the object of *bmc clock --json* or _null_ for a BMC without one,
and _watchdog_, the object of *bmc watchdog --json* or _null_.

*bmc sensors --json* has _sensors_, a list of objects with _number_, _name_,
_type_ (the sensor type, as _temperature_ or _power supply_), _entity_ and
_entity_instance_, _unit_ (as _°C_, _RPM_, _V_, _W_), _status_, _value_,
_raw_, _state_, _asserted_ and _thresholds_. _status_ is *ok*,
*unavailable*, *scanning_disabled* or *not_reachable*. _value_ is the
reading converted to _unit_ and _raw_ the byte the BMC gave; _state_ is for
a sensor with a number, *ok* or the worst threshold crossed, as *upper
critical*, and _asserted_ is for a sensor with states, the list of those
it is in. _thresholds_ has _lower_non_recoverable_, _lower_critical_,
_lower_non_critical_, _upper_non_critical_, _upper_critical_ and
_upper_non_recoverable_, each a value in _unit_ or _null_.

*bmc events --json* has _events_, a list of objects with _id_,
_record_type_ (2 for a system event; the others are the maker's own),
_time_, _since_start_ (seconds, for a BMC whose clock was not set),
_sensor_type_, _sensor_number_, _sensor_ (its name in the repository),
_direction_ (*asserted* or *deasserted*), _event_ (the words), _severity_
(*info*, *warning*, *critical* or *non-recoverable*), _said_ (what happened
in a sentence, as _A power supply failed (PS2 Status)._, or _null_ for an
event the specification gives no words for), and for a threshold
event _reading_ and _threshold_ with _reading_raw_ and _threshold_raw_; and
_cleared_, true when *--clear* erased the log. The file *--keep* writes has
the same line, with _cleared_ false, since it is written first.

*bmc fru --json* has _chassis_, _board_ and _product_, each an object of
the fields of the area or _null_ for an area the FRU does not have, and
_notes_, a list of areas that were not shown because their checksum is
wrong. _board_ has _manufactured_ as a time, or _null_ when the board's
date is not given.

*bmc identify --json* has _mode_ (*seconds*, *on* or *off*), _seconds_ and
_until_, the time metricsd turns the light off, for a blink of more than
255 seconds, and _null_ otherwise.

*bmc status --json* has _power_on_, _identify_ (*off*, *timed*, *on*, or
_null_ when the BMC does not tell), _drive_fault_, _cooling_fault_ and
_last_power_event_, a list of words, empty when the BMC tells none.

*bmc boot --json*, and *bmc boot next* after the change, has _next_ (*none*,
*network*, *disk*, *setup*, *cd* or *other N* for another device of the
specification), _efi_ and _persistent_.

*bmc clock --json* has _bmc_ (a time, or _null_ for a clock that was not
set), _since_start_ (seconds, for that clock), _machine_ and
_behind_seconds_, how far the BMC's clock is behind this machine's, negative
when it is ahead, _null_ for a clock that was not set.

*bmc watchdog --json* has _use_ (*BIOS FRB2*, *BIOS POST*, *OS load*, *OS*,
*OEM* or *other N*), _running_, _action_ (*none*, *hard reset*, *power off*,
*power cycle* or *other N*), _timeout_ and _remaining_ in seconds, and
_last_expiry_, the timers that expired last in words (as _the OS's
watchdog_), or _null_.

*bmc reset --json* has _answered_after_seconds_, or _null_ when the BMC did
not answer again within 60 seconds.

*bmc power --json*, and *bmc power cap* after the change, has _dcmi_, which
is false for a BMC without DCMI power management, when _reading_ and _cap_
are _null_. _reading_ has _watts_, _minimum_, _maximum_, _average_,
_period_seconds_ (what the minimum, maximum and average are over) and
_active_ (whether the BMC measures the power). _cap_ has _watts_ (_null_
when no limit is set), _active_ (true when one is), _correction_ms_ (how
long the machine may stay over it), and _action_ (*none*, *power off*, *log*
or *oem 0xNN*).

*bmc asset-tag --json* has _asset_tag_, _null_ when none is set.

*bmc lan --json* has _channel_, _source_ (*static*, *dhcp*, *bios*,
*unspecified* or *other N*), _address_, _mask_, _prefix_ (the netmask's
length, _null_ if its ones are not all at the start), _gateway_, _mac_ and
_vlan_ (the VLAN's number, or _null_ when the BMC's traffic is not tagged).
*bmc lan set --json* has the same, and _checked_ (true when the new address
answered, false when it did not, _null_ without *--check*) and _kept_ (false
when the old settings were put back). While *--check* waits, its progress
lines go to standard error when the answer is JSON.

*bmc users --json*, and each *bmc users* change after it is made, has
_channel_ (the network channel's number) and _users_, a list of objects with
_id_, _name_, _privilege_ (*administer*, *operate*, *look*, *none* or *other
N*), _enabled_ (_null_ for a BMC that does not tell, as one of IPMI 1.5) and
_factory_password_ (true when the maker's account still has the maker's
password, false when it does not, _null_ for every other account and when
the BMC does not say).

# EXIT STATUS

0 when the command did what it was asked. 1 for a mistake in the command
line, a machine with no BMC that Dukovo reaches, a person who may not open
the interface, a BMC that refuses a command or does not answer, or a
BMC that has no sensors repository, event log, FRU or LAN channel to
ask; and for a command that ran without coming to what was asked, a BMC that
did not answer again after *reset* and a new address that did not answer
under *--check*, whose answer is printed all the same. A refusal says the BMC's completion code with its words, as
_invalid data field in request (0xCC)_.

# FILES

_/devices/ipmi0_
	The kernel's IPMI interface, with Linux's ioctls, which bmc and
	*ipmitool* use. It belongs to root and is read and written by one
	program at a time as far as a request and its answer go.

_/system/live/metrics/identify-until_
	When metricsd turns the identify light off, as RFC 3339 in UTC, for a
	blink of more than 255 seconds.

# EXAMPLES

What the BMC is, and the sensors:

```
$ elevate bmc
Maker      Dell (674)
Product    0x0100
Firmware   3.20
IPMI       2.0
GUID       00112233-4455-6677-8899-aabbccddeeff
Functions  sensor device, SDR repository, SEL, FRU inventory
LAN        10.1.2.3/24 (static), MAC 00:11:22:33:44:55
$ elevate bmc sensors
NAME         TYPE          READING   STATE
Inlet Temp   temperature   22 °C     ok
Fan 1        fan           5280 RPM  ok
PS 1 Status  power supply  -         presence detected
```

The event log, saved and then erased:

```
elevate bmc events --json > events.json
elevate bmc events --clear
```

Save the event log and erase it, keeping the copy:

```
elevate bmc events --clear --keep /system/state/hardware/bmc-events-cleared.json
```

Blink the light for a technician, for five minutes, then turn it off:

```
elevate bmc identify 300
elevate bmc identify off
```

Boot the next start from the network once, then take the request back:

```
elevate bmc boot next network
elevate bmc boot
elevate bmc boot next none
```

Set the BMC's clock from this machine, and restart the BMC:

```
$ elevate bmc clock set
BMC           2026-12-01 10:00:00
This machine  2026-12-01 10:00:00
Difference    none
$ elevate bmc reset
The BMC is resetting. Waiting up to 60 seconds for it to answer again.
The BMC answered again after 31 seconds.
```

What the machine draws, and a cap of 400 watts:

```
$ elevate bmc power
Power now  312 W
Lowest     288 W
Highest    388 W
Average    319 W over 86400 seconds
Cap        none
$ elevate bmc power cap 400
$ elevate bmc power cap off
```

The asset tag:

```
elevate bmc asset-tag "Rack B4, U12"
elevate bmc asset-tag --none
```

Give the BMC an address, and have it checked from this machine, which puts the
old address back when the new one does not answer:

```
elevate bmc lan set address 10.0.5.20/24 gateway 10.0.5.1 --check
elevate bmc lan set dhcp
```

The accounts, and a new password for the maker's:

```
elevate bmc users
elevate bmc users password root
elevate bmc users add ops --may operate
```

# SEE ALSO

*elevate*(8), *hardware*(8), *metricsd*(8), *reboot*(8), *watchdog*(8), *sensors*(1),
*systools*(1)
