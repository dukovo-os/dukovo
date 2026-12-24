hardware(8) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

hardware - check the memory, the disks, the processors, the sensors, the
battery, the network cards, the hardware errors and the RAID controllers
for faults, say what the machine is and has, and share its list of parts

# SYNOPSIS

*hardware check* [_area_...] [*--full*] [*--disk* _disk_] [*--time* _seconds_] [*--yes*] [*--progress*] [*--json*]

*hardware last* [*--json*]

*hardware history* [*--json*]

*hardware show* [*--json*]

*hardware processors* [*--json*]

*hardware memory* [*--json*]

*hardware sensors* [*--json*]

*hardware devices* [*--json*]

*hardware errors* [*--json*] [*--since* _seconds_]

*hardware power* [*--json*]

*hardware screens* [*--json*]

*hardware inputs* [*--json*]

*hardware inputs --hid* _name_

*hardware inputs --record* _name_ _seconds_

*hardware server* [*--json*]

*hardware server set rack* _text_ | *--none*

*hardware server set rate* _number_ _currency_ | *--none*

*hardware firmware* [*--json*]

*hardware share* [*--leave-out* _n_[,_n_...]] [*--problems* _n_[,_n_...]] [*--save* _file_]

*hardware share list* [*--json*]

*hardware share text* _id_

*hardware share delete* _id_

*hardware share draft --json*

*hardware share change* _draft_ *--sha256* _hash_ [*--leave-out* _n_[,_n_...]] [*--problems* _n_[,_n_...]] *--json*

*hardware share send* _draft_ *--sha256* _hash_ *--json*

*hardware memtest* *--next-start*

*hardware memtest* *--cancel*

*hardware memtest* *--status* [*--json*]

# DESCRIPTION

*hardware check* looks for hardware that is failing, while the system
runs, and says for each thing it looked at whether it passed, gave a
warning, failed, or could not be looked at. It needs an administrator:
run it with *elevate*(8), which a person who is not one is told, in one
line, with status 3.

A quick check takes about three minutes, most of it a disk's own
self-test. *--full* takes hours: a disk's long self-test, a read of every
disk from end to end, ten minutes of load and most of the free memory
tested. It says how long it will take and asks before it starts, unless
*--yes* is given. Nothing is written to any disk, and the system stays
usable, slower while the memory is tested and the processors are loaded.

Each check prints a line when it ends: the area, the check, how it ended
and a detail. A warning or a failure has a second line with its ID, which
has a page of its own in the support center, and one sentence on what to
do:

```
$ elevate hardware check
Checking the hardware: a quick check, about 3 minutes. Ctrl-C stops it.
sensors  hardware monitors      skipped  the kernel shows no temperature or fan on this machine
battery  battery                skipped  this machine has no battery or UPS
disks    sda health             passed   Samsung SSD 860: PASSED, 31 °C, 1,204 hours on
memory   memory test            passed   1.0G tested by 4 CPUs; Test the memory in the start menu tests all of it
memory   memory errors          passed   none counted since the start
disks    sda self-test          passed   the short self-test ended without an error, at hour 1204
disks    sda read scan          FAILED   unreadable sectors: 40000-40001; 1.0G read
         HW-113: Back up what is on the disk now, and replace it.
cpu      load                   passed   4 CPUs ran 148,203 rounds in 60 seconds, and every answer agreed
cpu      temperature            passed   hottest is Package id 0 at 71.0 °C (high limit 100.0 °C)
cpu      machine checks         passed   none in the kernel's log since the start
network  enp1s0                 passed   link up at 1000 Mb/s, full duplex; no receive errors during the check
errors   hardware errors        passed   none heard of since the start
9 passed, 0 warnings, 1 FAILED, 2 skipped
```

A check that was skipped did not run, and says why; it is not a fault.
Disks and the processors' load run side by side, so the lines come in the
order the checks end, and the saved result has them by area.

*hardware last* shows the result of the last check that ended, with when
it ended and which release ran it, as the check showed it. With no result
saved it says so on standard error and ends with status 3; with *--json*
it also prints *null* on standard output, so that a program reads "none"
as JSON.

*hardware history* lists the checks that were kept, the oldest first and
at most the newest 200: when each ended, whether it was a quick or a full
check, how many checks ended each way, and the IDs of what it found. With
*--json* it prints them as a list of the objects described under
*HISTORY*, which is the empty list when none was kept. It needs no
rights.

*hardware show* says what the machine is: its maker, model and the kind
of case, its processor with the sockets, cores and threads the kernel
counts (a machine of two or more sockets says "2 × " before the model) and
the clock it is rated at, the memory the kernel counts, and the firmware's
vendor, version and date. It needs no rights, and no serial number or ID
of the machine is read, so that what it prints can be shown or put in a
report as it is. What only SMBIOS's tables say of the memory, whether it
corrects errors, how many slots the board has and each module in them, is
told when the program holds the platform capability that reads those tables
whole (*hwinfo*(8)), as a command run with *elevate*(8) does; for anyone
else those three are _null_. On a server whose BMC the program may
ask (it is root's: run the command with *elevate*(8)), the document has a
_bmc_ member that names it, and the text a line for it; on any other
machine the member is left out. See *WHAT THE MACHINE IS*.

*hardware processors* says each processor: see *PROCESSORS*. It needs no
rights. *hardware memory* says each memory slot, its module and errors,
and how the memory could be better spread: see *MEMORY MAP*. It needs an
administrator.

*hardware sensors* says what the machine's temperatures and fans read:
each sensor of the hardware monitors, as *sensors*(1) reads it, each
thermal zone of the firmware, and each disk, as *diskhealth*(8) last saw
it. Each has the name of the series that *metricsd*(8) keeps its history
under, so that *metrics show* gives the points. A disk is never asked, so
that it is not woken: a disk that sleeps says since when, and is shown as
asleep. On a machine with no sensor and no zone the lists are empty, and
the text says so. It needs no rights. On a server whose BMC the program may
ask, which only root may (run it with *elevate*(8)), the BMC's sensors are a
group of their own, by kind: temperatures, fans, voltages, currents and
power, each with its reading, unit and status. On a machine with no BMC, and
for anyone the BMC's interface is closed to, nothing changes: there is no
such group. See *SENSORS*.

*hardware devices* lists every PCI function and USB device the kernel
found, as the Hardware page shows them: what it is called, its vendor and
device numbers, what it is to the system (a network card's name, a
disk's), the driver that took it where the system can tell, how it is
doing, and where it is. Bridges, hubs and the functions of the chipset
that take no driver, which work and need nothing, are marked hidden. No serial number is read. It needs no rights. See
*DEVICES*.

*hardware errors* lists the hardware errors the kernel has heard of
since the start: those the processors' machine-check banks reported and
those the firmware did (ACPI's error sources and the record of errors
before this start). It reads the kernel's record in _/kernel/ras_ and
needs no rights. Each line has the time, the source, how bad it was, the
kind of part, the part and what it was, and under them come the memory
devices that have errors and how many. *--since* _seconds_ lists only
the errors of the last that many seconds. On a kernel that keeps no
record the list is empty, which is no error. See *HARDWARE ERRORS*.

*hardware power* lists the batteries, AC adapters, USB-C supplies and
UPSes the kernel shows, the UPSes first: for each, whether the mains is
there, what its battery is doing, its charge, how long the charge lasts,
and for a UPS the load and the charge and run time at which the machine
shuts down cleanly. A UPS that says its battery should be replaced is
said so. It needs no rights. See *POWER*.

*hardware screens* lists every graphics card the system draws through and
every screen of it, as the Hardware page shows them: the monitor that is
plugged into each, by its name, maker and size, the mode it shows, the
modes it offers, and what its colors can do. Its first line says which
program has the screens. It reads the kernel's own account and asks no
driver and no service, so it works with no console and no desktop
running. No serial number of a monitor is read. It needs no rights. See
*SCREENS*.

*hardware inputs* lists every input device the kernel reads, as the
Hardware page shows them: the keyboards, mice, tablets, touch devices,
touchpads and switches, each with what it is, how and where it is connected, how
often it is read, and the keys, buttons, wheels and lights it has. It
reads the kernel's own account and opens no device, so it reads no key,
and works with no console and no desktop running. No serial number of a
device is read. It needs no rights. See *INPUT DEVICES*.

*hardware inputs --hid* _name_ prints the report descriptor of one HID
device, the bytes it gave to say what its reports hold, which a report of
a keyboard or a touchpad that the system reads wrongly needs. _name_ is
an input device's number or its name as *hardware inputs* lists it, or
the HID device's own ID, _0018:04F3:30C4.0001_. It needs no rights. See
*INPUT DEVICES*.

*hardware inputs --record* _name_ _seconds_ writes the events of one input
device for that many seconds to a file, which is how a touchpad's
fingers are kept to be read back later. It needs an administrator. See
*INPUT DEVICES*.

*hardware server* says what the console's Server page draws of a server:
the machine and how long it has been up, the BMC and what it last said,
the power supplies and whether they are redundant, the power now, the air
and the fans, the voltages, the BMC's event log, the disks in their bays,
the slots with the card in each, the onboard network cards and every
network port with its link. It runs as the person, and reads only what
anyone may: the BMC's snapshot, which *metricsd*(8) writes, the firmware's
tables and the kernel's files. A part the machine does not have is left
out: a virtual machine says its machine, and its BMC if it has one. *hardware
server set* changes the rack location and the electricity rate that
*server.toml*(5) holds, as root. See *SERVER*.

*hardware firmware* lists the firmware the machine runs, a line for each
part: the BIOS, the BMC, each RAID controller, the disks, and the
processors' microcode. It needs no rights. See *FIRMWARE*.

*hardware share* lists the machine's parts and whether each one works,
and sends the list to the Dukovo developers, only after you have read all
of it and said so. It needs an administrator. See *SHARING A HARDWARE
PROFILE*.

*hardware memtest* asks the kernel to test the free memory at the next
start only, before it starts the first program. *--next-start* asks, and
says about how long the test takes and how to restart; *--cancel* takes
the ask back; *--status* says whether a test is asked, and what the last
tests found. The first two need an administrator: run them with
*elevate*(8). The test takes about 4 minutes for each 16 GiB of free
memory, and stops after an hour. It tests what *hardware check memory*
cannot, all the memory that is free, and takes each part that reads back
wrong out of use until the next restart. It is asked for once: the next
start after it is the usual one. See *THE MEMORY TEST AT THE START*.

# AREAS

With no _area_, every one is checked but the screens, which need a
person to look at them. Name one or more to check only those: *memory*,
*disks*, *cpu*, *sensors*, *battery*, *network*, *errors*, *raid*,
*screens*, *bmc*, *power*, *population*.

*memory*
	The memory controller's counts of the errors it found since the
	start (the files _ce_count_ and _ue_count_ of the first memory
	controller in _/kernel/devices/system/edac_, *radix-sysfs*(5)), and
	a test of part of the free memory. The test takes anonymous memory,
	a quarter of what is available and at most 1 GiB in a quick check,
	three quarters in a full one, and has one thread for each CPU test
	a slice of it. It writes three kinds of pattern, each written and
	then read back twice, so that a word that changes between two reads
	is found as well: each word's own address, moving inversions of
	0x55 and 0xAA bytes, and random values from a seed. The first word
	that reads back wrong fails the check, with what it read. A running
	system cannot test the memory it uses itself, nor the memory of
	other programs, so the line says that *Test the memory* in the start
	menu tests all of it. When a memory device has errors, the line
	names it, as _DIMM_A1 3 corrected_.

*disks*
	Each whole disk that is not a drive for media that comes and goes,
	such as a CD drive, or the disk *--disk* names. Its health, as
	*diskhealth*(8) judges it, including its early warning; its own
	self-test, the short one, or the extended one in a full check, which
	*radix-block*(2) starts and which the check waits for, asking the
	disk how far it is every 5 seconds and giving up after three times
	what the disk says it takes and five minutes; and a read scan.
	The scan reads the disk through its device in pieces of 4 MiB: 256
	pieces spread evenly over the disk in a quick check, all of it in a
	full one. A piece that cannot be read is read again in halves, down
	to the sectors that cannot be, and the check names the first 10
	ranges of sectors, as _40000-40001_. A read that takes over 2
	seconds, or that failed and worked when tried again, is a warning.
	The disks are checked side by side, and each disk's checks one after
	the other. A disk whose self-test is already running is left alone.

*cpu*
	One thread for each CPU, kept on it, repeats the same work for
	*--time* seconds: a chain of SHA-256 hashes and a product of two
	floating-point matrices, folded into one number. The work gives the
	same number on every CPU, so a CPU that computes wrongly under load
	gives another, and every answer must be the first one given. While
	they run, the temperatures of the processors' hardware monitors
	(*coretemp*, *k10temp*, *zenpower* and *cpu_thermal*) are read every
	2 seconds, and the highest of each is judged by the monitor's own
	limits: a failure at the critical limit, a warning within 5 °C of
	the high limit. The kernel's log is read before and after for the
	corrected machine-check errors it holds.

*sensors*
	Each hardware monitor in _/kernel/class/hwmon_, read at rest, before
	the load of the check begins, as *sensors*(1) reads it. A
	temperature at its critical limit is a failure, and over its high
	limit a warning, when the monitor gives those limits. A fan that
	stopped or turns under its minimum, or has its alarm or fault set,
	fails. A fan that reads 0 RPM and gives no minimum is not judged,
	since the motherboard's headers with no fan on them read so.

*battery*
	How much each battery holds when full, against what it held new
	(_energy_full_ against _energy_full_design_, or the charge pair, in
	_/kernel/class/power_supply_). Under 80% is a warning. A UPS whose
	battery should be replaced, as it says itself, is a warning too. A
	machine with no battery and no UPS skips the check.

*network*
	Each network card that has a wire, as *nic*(8) reads it: whether it
	has a link, at what speed and duplex, and the receive errors it
	counted while the check ran, the counts at its start against the
	counts at its end. Half duplex is a warning, and so are receive
	errors that rose. A card with no link is skipped: *netcheck*(8) looks
	at what is above it.

*errors*
	The kernel's record of hardware errors (_/kernel/ras_), which
	*hardware errors* shows. The check fails (*HW-161*) when this start
	has an error that was not corrected, which is recoverable or fatal,
	or when the firmware recorded any error from before this start (the
	_bert_ source). It warns (*HW-162*) when one memory device had 24 or
	more corrected errors in the last 24 hours. They are the most that
	the history *metricsd*(8) keeps, the record's lines and, less than a
	day after the start, the counts since it know of: the record drops
	its oldest lines after 256, and without the history a device may
	then have had more than the check says. Otherwise the check
	passes, and says how many corrected errors were heard of. The area
	also fails (*HW-163*), with a line of its own, for each PCIe device
	that the kernel stopped after a fatal error (_failed_ in
	*hardware devices*): its driver cannot use it until the machine
	restarts.

*raid*
	Each RAID controller in _/kernel/raid_ (*storage*(8)), from what the
	driver last heard of it, so that this area takes no time. A line for
	the controller, which fails when it reports a fault; a line for each
	volume, which passes when it is optimal, is a warning when it is
	partly degraded, and fails when it is degraded or offline, with the
	rebuild that runs on it, if one does; a line for each disk that has
	failed or that the controller or the disk itself expects to fail, and
	one for the disks that are fine; and a line for the battery, which
	fails when it has failed or is gone and is a warning when it is worn
	or its last test of its capacity failed. A controller with no battery
	skips that line, and a machine with no controller skips the area. The
	*disks* area checks the health of the disks behind a controller as
	well, named as *raid0:bay4* (*diskhealth*(8)), and runs their
	self-tests through the controller; a disk behind a controller has no
	read scan of its own.

*screens*
	Each screen, as a person sees it: checked only when it is named.
	The check starts *screen-check*(8) in the desktop, which fills each
	screen in turn with plain pictures (red, green, blue, white, black,
	a gray ramp, a grid and color bars) and asks whether every one was
	whole and even. A screen that was passes. Each thing that was wrong
	is a finding of its own: dots that stay dark or lit, uneven color
	or brightness, and a picture cut off at an edge are warnings, and
	lines or bands a failure. A screen that was skipped at the question,
	or not come to because *Esc* ended the check, is skipped. Named with
	other areas, the screens are checked first, while the person who
	started the check is there. The check is run in a desktop's
	terminal (*desktop*(1)); anywhere else it is skipped, and says to
	start a desktop. With the screen reader on, each picture is said by
	its name.

	On a laptop whose kernel shows a backlight in
	_/kernel/class/backlight_, one step more follows the pictures: the
	check sets the backlight to about half its level through
	_/devices/backlight/_*name* (*BACKLIGHT_SET*), waits until
	_actual_brightness_ says it (3 seconds at most), keeps the panel
	dim for 2 seconds, puts the first level back, and asks at the
	terminal whether the panel got darker and then brighter again. A
	no is a failure (HW-185): the backlight did not change the panel.
	The step is skipped, with its reason, when the check does not run
	at a terminal a person types at, when the backlight is at level 0,
	or when the device file cannot be opened, as it cannot by anyone
	but root: run the check with *elevate*. A machine with no
	backlight has no such step.

*bmc*
	On a server with a BMC, what *metricsd*(8) last read of it: that it
	answers (HW-201), that its event log has room (HW-202) and, run as
	root, that no account keeps the factory password (HW-203).

*power*
	On a server with a BMC, each power supply (HW-211) and whether the
	supplies cover each other (HW-212).

*population*
	On a machine with two processors or a checked board, how the memory
	is spread (see *MEMORY MAP*). HW-191 is a warning; HW-192 and HW-193
	are said on a line that passed.

A check with no area named leaves out the battery where there is none,
and the *bmc*, *power* and *population* lines where they do not apply.

# OPTIONS

*--full*
	Check thoroughly, which takes hours; see *DESCRIPTION*.

*--disk* _disk_
	Check only this disk, named as _sda_ or _/devices/sda_, any whole
	disk the kernel has. Only for the *disks* area.

*--time* _seconds_
	How long the processors run: 60 seconds, or 600 in a full check.

*-y*, *--yes*
	Start a full check without asking.

*--progress*
	Print a line as each check ends that says how far the run is:
	_step N of M: area check result_, as _step 4 of 11: disks sda
	self-test passed_, without the area for a check that is named after
	it. _M_ is the number of checks the run counts on, which a run that
	gives more says as the number it is at. The lines come on standard
	output, with the lines of the checks; with *--json* they come on
	standard error, which leaves standard output to the JSON.

*--json*
	With *check*, print the result when the check ends, as the JSON
	that is saved, instead of a line for each check as it ends. See
	*RESULT*. With *last*, *history*, *show*, *server* and *firmware*,
	print JSON instead of text. See *HISTORY*, *WHAT THE MACHINE IS*,
	*SERVER* and *FIRMWARE*.

*--hid* _name_
	With *inputs*, print the report descriptor of the HID device
	_name_ stands for, instead of the list. Not with *--json*. See
	*INPUT DEVICES*.

*--record* _name_ _seconds_
	With *inputs*, write the events of the input device _name_ stands
	for, a number or a name as the list has it, for _seconds_ seconds,
	from 1 to 3600, to a file, instead of the list. Not with *--json*
	or *--hid*. See *INPUT DEVICES*.

*--none*
	With *server set*, take the rack location, or the rate and its
	currency, away.

*--leave-out* _n_[,_n_...]
	With *share* and *share change*, the parts that are not in the
	profile, by their numbers in the list.

*--problems* _n_[,_n_...]
	With *share* and *share change*, the devices that are marked as
	having problems, by their numbers in the list.

*--save* _file_
	With *share*, write the exact text of the profile to _file_ and
	send nothing. The file is new, readable by you alone; one that is
	there is not replaced.

*--sha256* _hash_
	With *share change* and *share send*, the SHA-256 of the draft's
	text, so that only the text that was read is changed or sent.

# RESULT

When a check ends, its result is kept in _/system/state/hardware/last.json_,
which *hardware last* and the web console read. It is replaced whole, by a
new file renamed over the old, so that a reader finds the last result or
the one before, never half of one. A check that Ctrl-C stopped keeps no
result, so the file still has the last whole one.

```
{
  "time": 1794000000,
  "version": "0.16.0",
  "full": false,
  "status": 1,
  "checks": [
    {
      "area": "disks",
      "check": "sda read scan",
      "result": "failed",
      "detail": "unreadable sectors: 40000-40001; 1.0G read",
      "id": "HW-113",
      "advice": "Back up what is on the disk now, and replace it."
    }
  ]
}
```

_time_ is when the check ended, in seconds since 1970, _version_ is the
release that ran it and _status_ the exit status. A check has an _area_
and a _check_ name, a _result_ of *passed*, *warning*, *failed* or
*skipped*, a _detail_, and for a warning or a failure its _id_ and
_advice_.

Each finished check also writes one line to the log, at the level of its
status (error for 1, warning for 2, information otherwise), with how many
checks ended each way and the IDs it found:

```
hardware: quick check ended with status 1: 8 passed, 0 warnings, 1 FAILED, 2 skipped (HW-113)
```

*log -s hardware* shows them (*log*(1)).

# HISTORY

When a check ends and its result is kept, a line is added to
_/system/state/hardware/history_, which *hardware history* and the web
console read. The file holds the newest 200 lines, and is replaced whole,
as the result is. A line is a JSON object, and *hardware history --json*
prints them as a list:

```
{"at_ms":1794000000000,"full":false,"status":2,"passed":8,"warnings":1,"failed":0,"skipped":2,"ids":["HW-115"]}
```

_at_ms_ is when the check ended, in milliseconds since 1970, _full_
whether it was a full check and _status_ its exit status. _passed_,
_warnings_, _failed_ and _skipped_ are how many checks ended each way,
and _ids_ the IDs of what it found, each once.

# WHAT THE MACHINE IS

*hardware show --json* prints one JSON document. A member the machine
does not say is _null_.

```
{
  "format": 1,
  "maker": "Example Computers",
  "model": "Tower 200",
  "chassis": "Mini Tower",
  "processor": {
    "model": "Intel Core i5-6500",
    "sockets": 1,
    "cores": 4,
    "threads": 4,
    "base_mhz": 3200,
    "max_mhz": 3600
  },
  "memory": {
    "bytes": 16623468544,
    "ecc": null,
    "slots": null,
    "modules": null
  },
  "firmware": {
    "vendor": "Example BIOS Ltd.",
    "version": "1.20",
    "date": "07/12/2023"
  },
  "screens": 1,
  "inputs": 2
}
```

On a server with a BMC that the program may ask, the document ends with
a _bmc_ member, which a machine with no BMC does not have:

```
"bmc": {"maker": "Dell", "firmware": "6.10", "ipmi_version": "2.0",
        "lan_address": "10.1.2.3"}
```

_maker_ is the BMC's maker (the number of the enterprise for one the program
has no name for), _firmware_ its firmware revision, _ipmi_version_ the IPMI
version it speaks, and _lan_address_ the address of its network port, or
_null_ when it has none set.

_format_ is the version of the document, 1. _screens_ is how many
screens have a monitor plugged in, or _null_ on a machine with no
graphics card; *hardware screens* says what each is. _inputs_ is how
many input devices the kernel reads, the keyboards and mice among them;
*hardware inputs* says what each is. _memory.bytes_ is
what the kernel counts. For a program that holds the platform capability, _ecc_ is
whether the memory corrects errors, _slots_ how many slots the board has,
empty ones too, and _modules_ the modules that are in them, each with its
_slot_ as the board names it, its size in _bytes_, its _kind_, the _speed_
it runs at in MT/s, and its _maker_ and _part_ number when the firmware
says them:

```
"modules": [
  {"slot": "DIMM A1", "bytes": 8589934592, "kind": "DDR4", "speed": 2133,
   "maker": "Example Memory", "part": "EM8G2133"}
]
```

# PROCESSORS

Processors are numbered from 1 in the order of the kernel's package ids,
as a server's case labels them. *hardware processors --json* prints
_format_ 1 and the list _processors_: for each its _processor_ number and
_package_ id, _model_, _cores_, _threads_, _base_mhz_, _max_mhz_, _mhz_
(the mean speed of its CPUs now), _microcode_, _nodes_, _memory_bytes_,
_celsius_ and _limit_celsius_, _rated_watts_, the _errors_ of the last 30
days (_since_, _days_, _corrected_, _uncorrected_; _null_ until
*metricsd*(8) has kept them) and _series_, the names of its history in
*metrics*(1): _use_, _power_ and _temperature_. A member the machine does
not say is _null_.

# MEMORY MAP

*hardware memory* reads the firmware's tables, so it needs *elevate*(8);
for anyone else it says _only an administrator may read what the memory is
made of_ and ends with status 1. With *--json* it prints _format_ 1, the
totals, the _groups_ of slots by processor, each slot with its _module_
and its _errors_ by day (_today_, _month_, _uncorrected_ and _days_, the
corrected errors of 30 days, the oldest first), _limit_, the corrected
errors in a day above which a module is worth replacing, and the
_advice_.

_layout_ is _board_ on a board whose slots were checked against the board
itself, today the Dell PowerEdge R740: each slot then says its processor,
channel and row. On any other machine it is _firmware_: the slots are
listed as the firmware names them, by processor where every name says one.

The advice, which *hardware check population* also gives: a processor with
no memory while another has some (HW-191), and on a checked board, empty
memory channels (HW-192) and processors or channels that hold different
amounts (HW-193).

# SENSORS

*hardware sensors --json* prints one line of JSON. Where a member is not
told it is _null_.

```
{"format":1,"sensors":[{"chip":"k10temp-pci-00c3","label":"Tctl","kind":"temp","series":"temp{k10temp-pci-00c3/Tctl}","value":48.5,"high":null,"crit":95.0,"min":null,"alarm":false,"fault":false}],"zones":[{"zone":"acpitz","series":"temp{zone/acpitz}","value":27.8}],"disks":[{"disk":"sda","model":"Samsung SSD 860","kind":"ssd","temperature_c":31,"checked_ms":1794000000000,"asleep_ms":null,"warning_c":65,"critical_c":70,"limits_from":"kind","series":"temp{disk/sda}"}]}
```

_format_ is the version of the document, 1. A member of _sensors_ is a
temperature or a fan (_kind_ *temp* or *fan*) of the chip _chip_, with its
_label_, its _value_ in degrees Celsius or revolutions a minute, the
limits the sensor gives (_high_ and _crit_ for a temperature, _min_ for a
fan), whether the monitor's _alarm_ is set and whether it says the sensor
is faulty. _series_ is the name *metricsd*(8) keeps a temperature's
history under, and _null_ for a fan. A member of _zones_ is a thermal zone
of the firmware, with its _value_ in degrees Celsius.

For a caller who may ask the BMC, the document has one more member, _bmc_,
which a machine with no BMC does not have. It holds five lists, _temperatures_,
_fans_, _voltages_, _currents_ and _power_, of the BMC's numeric sensors, each
with its _name_ as the BMC gives it, its _value_ (null when the BMC gives
none) in its _unit_ (always °C for a temperature), and its _status_: *ok*,
*warning*, *critical* or *non-recoverable* for the worst threshold the
sensor has crossed, *unavailable* when the BMC has no reading or scanning of
the sensor is off, and *not-reachable* for a sensor that another controller
owns, which only the BMC's own are read of. _series_ is the name
*metricsd*(8) keeps a temperature, a fan or a power sensor's history under,
*bmc.temp{name}*, *bmc.fan{name}* and *bmc.power{name}*, and _null_ for a
voltage and a current. Two sensors of one kind with one name are told apart
by their numbers, as *bmc.temp{Temp #4}*.

```
"bmc":{"temperatures":[{"name":"Inlet Temp","series":"bmc.temp{Inlet Temp}","value":22.0,"unit":"°C","status":"ok"}],"fans":[],"voltages":[],"currents":[],"power":[]}
```

The text has a line for each, named *bmc/*_name_, with its status in
parentheses when it is not *ok*.

A member of _disks_ is what the *diskhealth* service wrote of the disk
at its last look, _checked_ms_ milliseconds since 1970: its _kind_
(*hdd*, *ssd* or *nvme*), its _temperature_c_, and the temperatures at
which it is too hot, _warning_c_ and _critical_c_, with where they come
from, _limits_from_: *disk*, the disk's own, or *kind*, the usual for its
kind. A disk that sleeps has _asleep_ms_, the time since when, in
milliseconds since 1970, and what it said at its last look before it;
it is shown as asleep and not read. A disk that gives no temperature has
_null_ for it and for the limits.

The text has a line for each sensor, zone and disk, the name and what it
reads, its limits, and *ALARM* when the monitor's alarm is set:

```
k10temp-pci-00c3/Tctl  48.5 °C (critical 95.0 °C)
zone/acpitz            27.8 °C
sda                    31 °C  warning 65 °C, critical 70 °C (for a solid-state disk)
sdb                    asleep since 08:15, not read
```

# DEVICES

*hardware devices --json* prints one line of JSON, with the version of
the document, _format_ 1, and the list _devices_, the PCI functions first
and then the USB devices. Where the system does not say a member it is
_null_.

```
{"format":1,"devices":[{"group":"network","name":"Intel Corporation I211 Gigabit Network Connection","ids":"8086:1539","class":"Ethernet controller","system":["net0"],"driver":"radix-intel-net","driver_told":true,"state":"working","where":"PCI 0000:03:00.0","place":"Slot 3","node":0,"link":{"width":4,"generation":3,"most_width":4,"most_generation":3,"narrow":null},"firmware":null,"hidden":false}]}
```

*group*
	The part of the page: *network*, *storage*, *usb*, *display* or
	*other*.

*name*, *ids*, *class*
	What it is called, from the vendor's and the device's names (their
	numbers where the databases of *lspci*(8) and *lsusb*(8) do not know
	them), its vendor and device numbers, as _8086:1539_, which may be
	carried in a report and are never a serial number, and what kind of
	thing it is, as _Ethernet controller_, or _null_.

*system*
	What it is to the system: a network card's name, or the names of
	the disks of a storage controller. A disk is named on its controller
	only where the kernel's names leave no doubt.

*driver*, *driver_told*
	The driver that took it: for a PCI function the one its _driver_
	link names (*radix-sysfs*(5)), such as _radix-ahci_ or
	_radix-nvme_, and for a USB device the drivers of its interfaces.
	*simple-framebuffer* has a display whose screen shows as the firmware
	set it up. _driver_ is _null_ where none took it; *driver_told* is
	true.

*state*
	*working* when its driver took it, *no-link* for a network card whose
	link is down, *no-driver* when no driver took it, or none took one of
	the things a USB device is, as the camera of one with a microphone,
	*failed* when a driver knows it and could not set it up, *basic* for a
	display that shows only the screen the firmware set up, or _null_ for
	a function without a driver that needs none, as a bridge, an IOMMU or
	a chipset's counters.

*error*
	Why its driver could not set it up, as the kernel's log says it.
	Missing from every device but a *failed* one.

*where*
	Its address: _PCI 0000:03:00.0_ or _USB 1-3.2_.

*place*
	Where it sits, for a PCI function: the name of its slot, else the
	firmware's name for it (_Integrated NIC 1_), else _On the board_ on a
	machine that says where its slots are, else _null_.

*node*
	The NUMA node it is wired to, or _null_.

*link*
	Its PCIe link: *width* lanes and *generation* now, and *most_width*
	and *most_generation*, the most it can do. *narrow* says in words why
	it got less than it can, such as _The slot has 4 lanes; the card can
	use 8._, and is _null_ otherwise. A card slows its link while it has
	nothing to do, which is not told. _null_ for a bridge and a function
	with no PCIe link.

*firmware*
	The version of the firmware of an NVMe disk or a RAID controller,
	else _null_.

*hidden*
	True for bridges, hubs and the functions without a driver that need
	none, which work and need nothing, so that the page folds them away. The text does not list them, and says how many
	there are. A function that has counted PCIe errors or has failed is not
	hidden.

*pcie_errors*
	On a PCI function that has PCIe error counts or has failed, and
	missing from every other device: _{"owner":"kernel","corrected":2,
	"nonfatal":1,"fatal":0,"failed":false}_. _owner_ says who handles the
	function's PCIe errors, *kernel* or *firmware*, and is _null_ where
	the function has no error reporting. _corrected_, _nonfatal_ and
	_fatal_ are the errors counted since the start, by how bad they were:
	corrected ones the hardware put right itself, non-fatal ones it could
	not but went on after, and fatal ones that stopped the link. _failed_
	is true when the kernel stopped the device after a fatal error: its
	driver cannot use it until the machine restarts. The counts are the
	kernel's (*radix-sysfs*(5): _aer_dev_correctable_, _aer_dev_nonfatal_,
	_aer_dev_fatal_, _aer_owner_ and _error_state_).

The text lists the devices that are not hidden, under *Network*,
*Storage*, *USB*, *Display* and *Other*, a line for each: its name and
numbers, what it is to the system, its driver and state, and where it is.
A device with PCIe errors ends with _errors: 2 corrected, 1 non-fatal_
(only the kinds it had), and a failed one with *FAILED*.

# HARDWARE ERRORS

*hardware errors --json* prints one line of JSON. Where a member is not
told it is _null_. On a kernel that keeps no record, _errors_ is empty and
every count is 0.

```
{"format":1,"errors":[{"seq":2,"seconds":40.002,"source":"ghes3","severity":"corrected","kind":"memory","count":1,"dimm":4352,"part":"DIMM 0","what":"memory error: type single-bit ECC, address 0x12345000"}],"counts":{"corrected":1,"uncorrected":0,"by_severity":{"informational":0,"corrected":1,"recoverable":0,"fatal":0},"by_kind":{"memory":1,"pcie":0,"processor":0,"other":0},"recorded":1,"dropped":0,"dimms":[{"handle":4352,"locator":"DIMM_A1","bytes":17179869184,"corrected":1,"uncorrected":0}],"other_dimms":{"corrected":0,"uncorrected":0}},"skipped":0}
```

_format_ is the version of the document, 1. A member of _errors_ is a line
of the kernel's record, the last 256 and up to 32 serious ones from before
them, oldest first:

_seq_
	Its number, from 1 at each start.

_seconds_
	When it came, in seconds since the start.

_source_
	Where the report came from: *mce*, a processor's machine-check bank;
	*ghes*_n_, one of the firmware's error sources; *bert*, the firmware's
	record of an error before this start; or *aer*, a PCIe device's own
	report.

_severity_
	*informational*, *corrected*, *recoverable* (not corrected, and the
	machine went on) or *fatal*.

_kind_
	*memory*, *pcie*, *processor* or *other*.

_count_
	How many errors the line stands for.

_dimm_
	The memory device's handle in the firmware's tables, a number, or
	_null_.

_part_, _what_
	The part by the name the kernel knows it by, such as _DIMM 0_ or
	_0000:3b:00.0_, which is empty if it has none, and what it was.

_counts_ are the totals since the start, which outlive the lines that were
dropped: _corrected_ and _uncorrected_, the counts by _severity_ and by
_kind_, how many errors were _recorded_ and how many lines were _dropped_
to make room, and _dimms_, a member for each populated memory device with
its _handle_, its _locator_ (its place on the board) and size in _bytes_
where the tables say them, and its errors; _other_dimms_ counts the errors
of devices the tables do not list. _skipped_ is how many lines of the
record this program did not understand: it leaves them out, and reads the
rest.

The text is a table of the errors with the time, the source, the
severity, the kind, the part and what it was, then the memory devices
that have errors:

```
$ hardware errors
TIME    SOURCE  SEVERITY   KIND    PART    WHAT
40.002  ghes3   corrected  memory  DIMM 0  memory error: type single-bit ECC, address 0x12345000

Memory devices with errors since this boot:
  DIMM_A1 (16G): 1 corrected, 0 uncorrected
```

A machine with none says *No hardware errors since this boot.* The
errors that came before this start, from the firmware, have the source
*bert*, and their time is that of the start, not of the error.

# POWER

*hardware power --json* prints one line of JSON, with the version of
the document, _format_ 1, and the list _supplies_, the UPSes first, each
by name. Where a supply does not say a member it is _null_.

```
{"format":1,"supplies":[{"name":"ups0","kind":"ups","model":"CP1500PFCLCD","maker":"CPS","online":true,"status":"Charging","percent":87,"seconds_left":1500,"load":35,"low_percent":10,"low_seconds":120,"shuts_down":true,"replace":false}]}
```

*name*, *kind*
	The kernel's name for it in _/kernel/class/power_supply_, as _ups0_,
	_BAT0_ or _AC_, and what it is: *ups*, *battery*, *mains* (an AC
	adapter) or *usb* (a USB-C port's supply).

*model*, *maker*
	What it says it is.

*online*
	For a UPS or an adapter, whether the mains is there; for a USB-C
	port, whether a supply powers the machine through it.

*status*
	What its battery is doing: *Charging*, *Discharging*, *Full* or *Not
	charging*.

*percent*, *seconds_left*, *load*
	Its charge, how long the charge lasts at the load now in seconds,
	and what the load draws in percent of what the UPS gives.

*low_percent*, *low_seconds*, *shuts_down*
	The charge and run time at which a UPS's battery is low: the limits
	the UPS sets, else 10% and 120 seconds. On its battery and that low,
	or when the UPS says itself that its battery is low or that it will
	turn its outlets off, the machine shuts down cleanly, unless
	_shuts_down_ is _false_: the kernel was started with *ups=show*
	(*dukovo-boot*(7)).

*replace*
	Whether the UPS says its battery should be replaced (HW-142).

The text:

```
ups0: UPS, CP1500PFCLCD by CPS
  on the mains, charging, 87% charged, 25 min left, load 35%
  shuts the machine down cleanly on its battery at 10% or 2 min left
AC: AC adapter
  powering the machine
```

# SCREENS

*hardware screens --json* prints one line of JSON, with the version of
the document, _format_ 1, who has the screens, _front_, and the graphics
cards, _cards_, each with its _screens_ in the card's own order. What a
monitor does not say is _null_.

```
{"format":1,"front":{"holder":"program","process":41,"name":"consoled"},"cards":[{"name":"virtio0","kind":"virtio","model":"Virtio graphics card","hot_plug":true,"sets_modes":true,"shared_pages":false,"wakes":977,"screens":[{"number":1,"plugged":true,"failed":false,"monitor":"Example 24","maker":"EXM","product":4660,"width_mm":527,"height_mm":296,"depth":8,"hdr":false,"variable_refresh":false,"mode":{"width":1920,"height":1080,"refresh_mhz":60000,"preferred":true},"modes":[{"width":1920,"height":1080,"refresh_mhz":60000,"preferred":true},{"width":1280,"height":720,"refresh_mhz":60000,"preferred":false}]}]}]}
```

*front*
	Who has the screens. _holder_ is *log* while the kernel's log has
	them, *program* while a program does, and *last-picture* while the
	last picture of a program that ended stays (*consoled*(8)). For a
	program, _process_ is the number of the process that made the last
	change and _name_ its name; both are _null_ for one that has opened
	the screens and has not drawn yet, and _name_ is for a process that
	has ended since.

*name*, *kind*, *model*
	A card's name in the system, as _firmware0_ or _virtio0_, what kind
	it is, *firmware* for the framebuffer the firmware set up, *virtio*
	or *other*, and what it calls itself.

*hot_plug*, *sets_modes*, *shared_pages*
	Whether the card tells when a monitor is plugged in or pulled,
	whether it can change a screen's mode (the firmware's framebuffer
	stays in the mode the firmware set), and whether it shows a
	program's own pages without a copy.

*wakes*
	How many times the card's thread in the kernel has woken since the
	start. A screen that stands still adds none.

*number*, *plugged*, *failed*
	A screen's number on its card, from 1, whether a monitor is plugged
	into it, and whether the card did not confirm a change in time and
	stopped drawing on it.

*monitor*, *maker*, *product*, *width_mm*, *height_mm*
	What the monitor says of itself: its name, its maker's three
	letters, its model number, and the size of its picture in
	millimetres.

*depth*, *hdr*, *variable_refresh*
	The bits a color the monitor takes at most, and whether it says it
	shows high dynamic range and a refresh rate that follows the
	picture.

*mode*, *modes*
	The mode the screen shows, or _null_ when it shows nothing, and the
	modes it offers, the one it prefers first. A mode is its _width_ and
	_height_ in pixels, its refresh rate in frames in 1000 seconds
	(_refresh_mhz_), and whether the monitor prefers it.

The text says who has the screens, then each card with what it is, and
under it each screen: the monitor, the mode it shows, the modes it
offers, and its colors. A machine with no graphics card says so.

# INPUT DEVICES

*hardware inputs --json* prints one line of JSON, with the version of
the document, _format_ 1, and the input devices, _devices_, the one with
the lowest number first. What a device does not say is _null_.

```
{"format":1,"held":false,"readers":3,"devices":[{"number":0,"name":"PS/2 keyboard","kinds":["keyboard"],"bus":"ps2","ids":null,"where":"ps2","rate_hz":null,"readers":1,"keys":104,"buttons":0,"wheel":false,"sideways_wheel":false,"lights":["num-lock","caps-lock","scroll-lock"],"fingers":0,"clickpad":false,"pointing_stick":false,"size_mm":null},{"number":2,"name":"Example Optical Mouse","kinds":["pointer"],"bus":"usb","ids":"1234:abcd","where":"usb-1-2/0","rate_hz":125,"readers":0,"keys":0,"buttons":3,"wheel":true,"sideways_wheel":false,"lights":[],"fingers":0,"clickpad":false,"pointing_stick":false,"size_mm":null}]}
```

*held*
	Whether Ctrl+Alt+Delete has the consoles in front of a program that
	has the screens: until the consoles' menu is closed, no program but
	them reads a key (*consoled*(8)).

*readers*
	How many times an input file is open: every device's own file, and
	_/devices/kbd_ and _/devices/mouse_, which read all of them. A
	device's own _readers_ is how many times its own file is open, which
	*inputd*(8) opens for the program that has the screens.

*number*, *name*
	The N of the device's file, _/devices/input/N_, and what the device
	calls itself.

*kinds*
	What the device is, from the keys and axes it has: any of
	*keyboard*, which has the keys of the 26 letters; *keys*, which has
	keys without them, as a power button or a row of media keys;
	*pointer*, which moves both ways and has a left button; *tablet*,
	which says where it points; *touch*, which says where a finger is
	on a surface that is pointed at, as a touch screen; *touchpad*,
	which says where each finger is and moves a pointer; and *switch*,
	as a laptop's lid. A device that is none of them is *other* alone.
	*inputd*(8) calls each device the same.

*bus*, *ids*, *where*
	How the device is connected, *usb*, *ps2*, *i2c*, *host* for the
	machine's own, as the lid and the keys ACPI says, or, for a virtual
	machine's own, *virtual*; its maker's number and its own, four
	hexadecimal digits each, or _null_ for one that has none, as a PS/2
	keyboard or mouse; and where it is plugged in, as _usb-1-2/0_ for
	interface 0 of the device at port 2 of USB bus 1, or _ps2-aux_ for
	the mouse on the PS/2 controller's second port.

*rate_hz*
	How many times a second the device asks to be read, or _null_ for
	one that sends when it likes.

*keys*, *buttons*, *wheel*, *sideways_wheel*, *lights*
	How many keys and how many buttons the device has, whether it has a
	wheel and one that turns sideways, and its lights: any of
	*num-lock*, *caps-lock* and *scroll-lock*.

*fingers*, *clickpad*, *size_mm*
	For a touchpad, how many fingers it follows at once (as many as
	its slots, or as many as its highest finger-count key says, whichever
	is more: a pad that cannot place every finger it counts has two
	slots and counts three or more), whether its buttons are under its
	surface, and the width and height of its surface in whole
	millimeters, or _null_ where it does not say. A device that has no
	fingers has 0 and _false_.

*pointing_stick*
	Whether the device is a pointing stick, the TrackPoint between a
	laptop's keys, which is also a *pointer* in *kinds*. The text calls
	it a *pointing stick*.

The text says the same of each device under its name: what it is, how
it is connected, what it has, and its file. A touchpad is what it is
with its fingers, its buttons and its size: *touchpad, 5 fingers,
clickpad, 102 x 68 mm*; a TrackPoint is a *pointing stick*. A machine
with no input device says so.

*hardware inputs --hid* prints text only. A HID device is a keyboard, a
mouse, a touchpad or another device that describes its reports to the
system in a report descriptor, which the kernel keeps for as long as the
device is there, whether or not it reads anything from it. The text has
the device's ID, which is its bus, its maker's number, its model's number
and a number of the kernel's own, in hexadecimal; where it is plugged in,
as _i2c-1-002c_ for the device at address 2c of the second I2C bus, or as
_usb-1-2/0_ is for *where* above; and the descriptor's length with its
bytes, 16 to a line, each line starting with the offset of its first byte
in hexadecimal.

```
ID:     0018:04F3:30C4.0001
Place:  i2c-1-002c
Report descriptor, 32 bytes:
0000  05 0d 09 05 a1 01 85 01 09 22 a1 02 15 00 25 01
0010  09 42 95 01 75 01 81 02 95 07 81 03 c0 c0 05 0d
```

An input device that has no HID device, as a PS/2 keyboard or mouse or a
virtual machine's, and a name that no input device or HID device has,
are mistakes: the command says which and ends with status 3. The same
bytes are in _/kernel/bus/hid/devices_ (*radix-sysfs*(5)).

*hardware inputs --record* opens the device's own file, _/devices/input/N_
(*radix-input*(2)), for the time given, and keeps what it reads in
_/system/state/hardware/input-N-DATE-TIME.events_, with the date and time
the recording began in UTC; it prints the file's name when it ends. The
description it opens is tied to no holder of the screens, so it hears the
device whoever has them in front and takes nothing from them, except
while Ctrl+Alt+Delete has the consoles in front, when it hears nothing.
The file is its administrator's alone, as a keyboard's holds the keys
that were typed. Its lines that start with *#* say what the device is,
how it is connected and, for each axis it says its place along, the
axis's code, least, most, fuzz, flat, resolution in units a millimeter
and value when the recording began; for a touchpad, a *# slots* line
for each axis it keeps per finger gives the axis's code and its value in
each slot, slot 0 first, so that a finger down when the recording began
is where it was; the others are one event each, as four decimal numbers
separated by a space: the time the report came in nanoseconds since boot
(the clock of *radix-process*(2)'s *clock*), the kind of event (one of
radix-input(2)'s EV codes), its code and its value. A report ends with the
event of kind 0, code 0.

```
# input device 7: DELL0A3F:00 04F3:30C4 Touchpad
# is: touchpad, 5 fingers, clickpad, 102 x 68 mm
# connected: I2C, 04f3:30c4, at i2c-1-002c
# axis 53 min 0 max 3000 fuzz 0 flat 0 resolution 29 value 1500
# slots 53 1500 0 0 0 0
# events: time in nanoseconds since boot, kind, code, value
81230455102 3 47 0
81230455102 3 57 12
81230455102 3 53 1500
81230455102 0 0 0
```

The recording ends early, with a line on the standard error, if the
device goes away. A _name_ that is no input device, a time that is not 1
to 3600 seconds, and a caller who is not an administrator are mistakes:
the command ends with status 3.

# SERVER

*hardware server --json* prints one line of JSON, with the version of
the document, _format_ 1. A part the machine does not say is _null_, or a
list with nothing in it.

```
{"format":1,
 "bmc":{"maker":"Dell","firmware":"3.40","ipmi_version":"2.0","lan_address":"10.0.30.41","read":"2026-11-30T14:05:00Z"},
 "machine":{"maker":"Dell Inc.","model":"PowerEdge R740","up_seconds":1036800,"rack":"Rack B4, U12","rate":{"per_kwh":0.25,"currency":"EUR"}},
 "identify":"off",
 "bays":[{"bay":"Bay 4","slot":4,"state":"failed","volume":"data","level":"RAID 5","size":1200243695616,"media":"hdd","interface":"sas","model":"ST1200MM0099","rebuild":null}],
 "slots":[{"name":"Slot 2","usage":"in-use","width":"x8","device":"Mellanox ConnectX-4 Lx","address":"0000:3b:00.0","ports":["net4","net5"]}],
 "onboard":[{"name":"Integrated NIC 1","device":"Broadcom BCM5720","ports":["net0","net1","net2","net3"]}],
 "ports":[{"name":"net0","label":"Integrated NIC 1, port 1","link":true,"speed_mbps":1000,"most_mbps":null}],
 "supplies":[{"name":"PSU 1","series":"Pwr Consumption 1","state":"on","words":"Presence detected","watts_in":null,"watts_out":312.0,"volts_in":229.0}],
 "supplies_redundant":"not-redundant",
 "power":{"watts":312.0,"from":"dcmi","cap":{"watts":null,"active":false}},
 "cooling":{"inlet":23.0,"exhaust":38.0,"inlet_limit":42.0,"inlet_sensor":"Inlet Temp","exhaust_sensor":"Exhaust Temp",
            "fans":[{"name":"Fan 1","series":"Fan 1","rpm":5520.0,"state":"ok"}],"fans_redundant":"redundant"},
 "log":{"entries":348,"capacity":1024,"overflow":false},
 "events":[],
 "voltages":[{"name":"PS1 Voltage 1","volts":229.0,"state":"ok"}]}
```

*bmc*
	The BMC and when its snapshot was written, _read_, in RFC 3339; it
	is _null_ on a machine with no snapshot, which is a machine with no
	BMC that *metricsd*(8) reaches. A BMC that has stopped answering
	leaves the last snapshot, and so the time it was read.

*machine*
	_maker_ and _model_ as the firmware's tables say them
	(_/kernel/class/dmi/id_), _up_seconds_, and _rack_ and _rate_ from
	*server.toml*(5): the price of a kilowatt hour and its currency,
	each _null_ without them.

*identify*
	What the BMC's identify light is doing: *off*, *on* or *timed*;
	_null_ when the BMC does not say.

*bays*
	A bay for each disk behind a RAID controller that has a slot, from
	_/kernel/raid/\*/disks_ (*radix-sysfs*(5)), as *storage raid*
	(*storage*(8)) reads it: its _bay_ name, _slot_ number, the
	controller's _state_ (*online*, *failed*, *rebuilding*, *copyback*,
	*hot-spare*, *offline*, *jbod*, *unconfigured-good* or
	*unconfigured-bad*), the _volume_ it is in, by its name or as *volume
	N*, and the volume's _level_, its _size_ in bytes, _media_ (*hdd* or
	*ssd*), _interface_ (*sas*, *sata* or *nvme*), _model_, and how far
	a rebuild or a copy back is in _rebuild_, in percent. A machine with
	no controller has none.

*slots*
	A slot for each of the firmware's system slots, from
	_/kernel/firmware/slots_: its _name_ as the case says it, its
	_usage_ (*available*, *in-use*, *unavailable* or *unknown*), its
	_width_, the _device_ in it as *hardware devices* names it, the
	_address_ the firmware gives the slot, and the network _ports_ of
	the card in it. A card is in a slot when a function of it has the
	slot's PCI segment, bus and device. A card behind a PCIe switch of
	its own has other bus numbers and is not placed.

*onboard*
	The devices built onto the board that have network ports, or are
	network controllers: _name_ from the _label_ file of the PCI
	function the firmware names (_/kernel/bus/pci/devices_), without the
	port number the maker adds to it (*Integrated NIC 1 Port 1-1* is the
	card *Integrated NIC 1*), its _device_ and its _ports_. The
	functions of one device are one card, unless the firmware names
	each of them apart, as *Integrated NIC 1* and *Integrated NIC 2*:
	then each is an entry of its own.

*ports*
	Each network port that is in a slot or onboard, by name: its _label_,
	_Slot 2, port 1_ or _Integrated NIC 1, port 3_, numbered in the
	order of its card's functions, or the firmware's name alone where
	it names each port, _Integrated NIC 2_; whether it has a _link_, its
	_speed_mbps_, and _most_mbps_, the most its card does. No file the
	kernel shows says the most, so it is _null_.

*supplies*
	A power supply for each instance of the BMC's power supply sensors,
	named *PSU 1* in the order of the instances. _state_ is *on*,
	*failed* (the BMC says the supply failed), *no-power* (its input is
	lost), *warning* (a predictive failure, an input out of range, a
	configuration error) or *absent* (it says nothing of being there);
	_words_ is what the BMC says, and _watts_out_, _watts_in_ and
	_volts_in_ are the numeric sensors of the same supply. _series_ is
	the name of the history of the output sensor, *bmc.power{series}*
	(*metricsd*(8)).

*supplies_redundant*
	*redundant*, *not-redundant* or *degraded*, from the redundancy
	sensors of the power supplies and power units (IPMI's event/reading
	type 0x0B), the worst when there are more than one; _null_ when no
	sensor says.

*power*
	_watts_ is the BMC's DCMI reading, with _from_ *dcmi*; without DCMI
	a power sensor of the machine, or what the supplies deliver
	together, with _from_ *sensor*; the whole is _null_ when nothing
	says. _cap_ is the power cap, which is not set when _watts_ is
	_null_.

*cooling*
	_inlet_ and _exhaust_ are the first temperature sensors of the air
	inlet (IPMI's entity 0x37 and 0x40) or named *Inlet*, and of one
	named *Exhaust*, in degrees Celsius; _inlet_limit_ is the inlet
	sensor's upper non-critical limit, or its critical one; _inlet_sensor_
	and _exhaust_sensor_ are the names of their histories,
	*bmc.temp{sensor}*. _fans_ are the sensors that read in RPM, with
	_state_ *ok*, *warning*, *critical*, *absent* or *unknown*, and
	_fans_redundant_ is as _supplies_redundant_, from the redundancy
	sensors of the fans.

*log*, *events*
	How many entries the BMC's event log holds and how many it has room
	for, and whether it is full, and the newest events of the snapshot,
	oldest first, as *bmc events --json* has them (*bmc*(8)).

*voltages*
	The voltage sensors that read something, with _state_ as for a fan.

The text says the same in lines, a part after another, and leaves out a
part the machine does not have:

```
Machine: Dell Inc. PowerEdge R740
Up: 12 days
Rack: Rack B4, U12
Electricity: 0.25 EUR per kWh
BMC: Dell, firmware 3.40, IPMI 2.0, address 10.0.30.41, read 2026-11-30T14:05:00Z
Identify light: off
Power: 312 W, from the BMC's power reading; no cap
Power supplies: not redundant
  PSU 1: on, 312 W out, 229 V in
  PSU 2: no-power, 0 W out, 0 V in
Air: inlet 23 °C, exhaust 38 °C (the inlet alerts at 42 °C)
Bays
  Bay 4: failed, RAID 5 data, 1.2 TB HDD SAS ST1200MM0099
```

*hardware server set rack* _text_ writes the rack location: 1 to 64
characters with no control character. *hardware server set rate*
_number_ _currency_ writes the price of a kilowatt hour and its currency:
_number_ is 0.001 to 100, written with up to 3 digits, and a point and 1
to 6 digits if it needs them; _currency_ is three capital letters
(*EUR*). *--none* in place of the value takes the rack, or the rate and
its currency, away. Both need an administrator, as the file is root's:
run them with *elevate*(8). The other key stays. See *server.toml*(5).

# FIRMWARE

*hardware firmware --json* prints one line of JSON, with _format_ 1 and
the list _firmware_, a row for each part:

```
{"format":1,"firmware":[
 {"part":"BIOS","version":"2.19.1","date":"2023-06-12","from":"firmware-tables"},
 {"part":"BMC, Dell","version":"3.40","date":null,"from":"bmc"},
 {"part":"RAID controller, PERC H740P Mini","version":"51.16.0-5150","date":null,"from":"controller"},
 {"part":"Bays 2 to 7, SEAGATE ST1200MM0099","version":"ST31","date":null,"from":"disk"},
 {"part":"Network ports net6 and net7, Intel X710 SFP+","version":"9.53","date":null,"from":"card"},
 {"part":"Processor microcode","version":"0x2007006","date":null,"from":"kernel"}]}
```

_part_ says what it is, _version_ what it runs, _date_ when it says as
*YYYY-MM-DD*, and _from_ who said it, which is how far to trust it:
*firmware-tables* for the BIOS (_bios_version_ and _bios_date_ of
_/kernel/class/dmi/id_), *bmc* for the BMC (its snapshot), *controller*
for a RAID controller (its firmware package, else its application
version, from _/kernel/raid/_*n*_/controller_), *disk* for the disks,
*card* for a network card (from _/kernel/class/net/_*name*_/card_), and
*kernel* for the microcode the processor runs
(_/kernel/firmware/microcode_). A disk behind a RAID controller says its
revision to the controller; the others say it themselves
(_/kernel/block/_*name*_/device/firmware_rev_). Disks of one model with
one revision are one row: *Bays 0 and 1, INTEL SSDSC2KB48* or *Bays 2 to
7, SEAGATE ST1200MM0099*, and *Disks sda and sdb, Samsung SSD 860*. With
more than one RAID controller, each is named by its number. The ports of
network cards of one model with one version are one row too; a card whose
driver does not say what it runs, which is all but Intel's X710 family,
has none.

The text has a line for each part: the part, the version and date, and in
brackets who said it.

# SHARING A HARDWARE PROFILE

A hardware profile says which parts a machine has and whether each one
works, so that the drivers people need are written first (ADR 0750).
*reportd*(8) makes it from a fixed list of fields, which *dukovo-privacy*(7)
names in full; nothing is typed into it, and it holds no name, address,
serial number or ID of the machine or of a person. Only an administrator
drafts, sends and deletes one. With *profiles = false* in *report.toml*(5)
none is drafted or sent (RPT-107), and those sent before can still be read
and deleted.

*hardware share* drafts a profile and shows it in the pager (_$PAGER_, or
*less*(1)): the parts by number, with the devices that are plugged in
apart, as they may say something about their owner; what was left out by
itself, because it held a serial number or a name of this machine, is a
device for personal health, or is past what a profile holds; what is
never sent; and then the exact text. A part the machine has several of is
listed once, with the count, which is not sent. Then one key:

|[ *Key*
:< *Does*
|  *S*
:  sends the text that was shown
|  *L*
:  leaves a part out, or puts it back, by number
|  *P*
:  marks a device as having problems, or takes the mark away
|  *W*
:  writes the text to a file (_profile.json_) and ends
|  *Q*
:  quits

After *L* and *P* the text is shown again, and *S* sends what was shown
last. Nothing is sent before *S*.

```
Sent profile 4f3a9c0e. It counts on dukovo.org/hardware from 2026-12-02; "hardware share delete 4f3a9c0e" removes it.
```

When the server cannot be reached, the profile waits, *reportd*(8) tries
again for 30 days, and the command says why it waits. It is not sent the
moment the server can be reached: each profile that waits is held for a
random time of its own, so it goes within a few hours of that, apart from
problem reports and from other profiles. One that the server
may have all the same stays in the list after that, to be deleted. A server that takes
no profiles is RPT-106.

*hardware share list* shows the profiles sent, each with the start of its
ID, when it was sent, how many devices it lists and the first day whose
totals count it, and those that still wait, with why. *hardware share
text* _id_ prints the exact text of one, and *hardware share delete* _id_
has the server delete it, without asking first: once it was counted, it
leaves the totals with the next count. _id_ is 8 or more digits of the profile's ID.

*draft*, *change* and *send* are for the web console and scripts, and
print one line of JSON. *draft* and *change* print the draft: _draft_,
its ID, and _sha256_, the hash of its text, which *change* and *send*
name; _server_; _text_, the exact bytes; _parts_, each with its
_number_, _group_ (*device*, *plugged-in*, *disk* or *monitor*), _name_,
_class_, _count_, _id_, _driver_, _state_, _error_, _included_ and
_problems_; and _matched_, _health_ and _past_limits_, what was left out
by itself. *change* takes the whole choice each time: a part it does not
name is in the profile and unmarked. *send* prints _id_, _counted_from_
and _waiting_, why it waits, or _null_. *list --json* prints _enabled_,
_server_, _version_, _offer_, _sent_ and _waiting_.

*hardware devices* ends with a line that names *hardware share* when a
device has no driver, unless *report.toml*(5) refuses profiles.

# THE MEMORY TEST AT THE START

*hardware memtest --next-start* writes the file _/system/state/hardware/memtest-asked.json_
and makes the start menu take the next start as a test, the way it takes
a try of *changes bisect* (*changes*(1)): the start's own boot options
and *memtest=once*, as the start numbered 99 that *changes --list* names
a memory test at the start. It changes no slot and no update, and a test
that hangs or loses the power leaves the next start the usual one. The
menu has one such start at a time, so the command refuses while an update
waits to be tried, or while a search of *changes bisect* waits on a try
(*HW-105*), and *changes bisect* refuses while a test is asked for.
Asked twice, it is asked once. *--cancel* takes the file and the menu's
choice away while the menu has not taken it; with nothing asked it says
so and changes nothing.

The kernel tests the free memory in blocks, leaving 64 MiB for itself,
before the first program, says in the log how far it has come at each
tenth and how it ended, takes each page that has an error out of use
until the next restart, and keeps its result in _/kernel/boot/memtest_
(*radix-sysfs*(5)), which is there only when the test ran. Once the start
has been seen through (*sysupdate*(8) checks every start), *hardware*
keeps the result, clears what was asked, and tells *alertd*(8): errors
raise the critical alert *memory-test* (*HW-103*), a pass clears it, and
a test the menu took that never told its end, because the power went or
the machine stopped, is said once as a warning (*HW-104*). Both are of
the kind *hardware* (*alerts*(8)). A test that
ran, or did not finish, also has a line in *hardware history*. A test
that was asked for and not taken, because an update was tried first, is
kept as *not-taken*, and nothing is said.

*hardware memtest --status --json* prints one line of JSON:

```
{"format":1,"asked":{"at_ms":1794000000000,"by":1000,"by_name":"alice"},"last":{"at_ms":1794000600000,"start":12,"result":"passed","complete":true,"tested_bytes":16106127360,"total_bytes":16623468544,"errors":0,"bad":[],"retired":0,"seconds":241},"history":[]}
```

_asked_ is _null_ when no test is asked, and otherwise when it was asked,
in milliseconds since 1970, and by whom, _by_ the number of the user
*elevate* ran it for and _by_name_ the name, or the number again where
there is none. _last_ is _null_ when no test has run at a start, and
otherwise the last one, which _history_ begins with: the newest first,
at most the last ten. A test has _at_ms_, when its result was kept, the
number of the _start_ that kept it, its _result_ (*passed*, *errors*,
*unfinished*, or *not-taken*), whether it was _complete_, which is false
when it stopped after an hour, the _tested_bytes_ of the _total_bytes_ it
could take, the number of words that read back wrong, _errors_, the
ranges they were in, _bad_, as objects of _from_ and _to_, the first and
the last byte in physical addresses of hexadecimal, and _errors_ for the
range, the pages taken out of use, _retired_, and the _seconds_ it took.

The text says whether a test is asked, and where the last found errors:

```
$ hardware memtest --status
asked for the next start (2026-11-16 10:12)
last: 2026-11-15, start 12: passed, 15.2 of 16 GiB tested in 4 minutes
```

# IDS

Each warning and failure has an ID, and a page with that ID in the
support center says what it means and what to do.

[[ *ID*
:- *Area*
:- *Result*
:- *When*
|  HW-101
:  memory
:  warning
:  The memory controller counted corrected errors since the start
|  HW-102
:  memory
:  failure
:  It counted uncorrected errors
|  HW-103
:  memory
:  failure
:  The memory test read back a wrong value, in a check or at the start
|  HW-104
:  memory
:  warning
:  The memory test at the start did not finish
|  HW-105
:  memory
:  refusal
:  The next start is taken already, so the memory test cannot be asked for, or a search cannot start
|  HW-111
:  disks
:  failure
:  The disk says it is failing
|  HW-112
:  disks
:  failure
:  The disk's self-test failed
|  HW-113
:  disks
:  failure
:  The read scan found sectors that cannot be read
|  HW-114
:  disks
:  warning
:  Reads were very slow, or failed and worked when tried again
|  HW-115
:  disks
:  warning
:  Counts that come before a failure rose, or the disk warns
|  HW-121
:  cpu
:  warning
:  The kernel's log holds corrected machine-check errors
|  HW-122
:  cpu
:  failure
:  A CPU gave a wrong result under load
|  HW-123
:  cpu
:  failure or warning
:  A processor was at its critical limit, or near its high limit, under load
|  HW-131
:  sensors
:  failure or warning
:  A temperature is at its critical limit, or over its high limit, at rest
|  HW-132
:  sensors
:  failure
:  A fan stopped, or turns under its minimum
|  HW-141
:  battery
:  warning
:  The battery holds under 80% of its design capacity
|  HW-142
:  battery
:  warning
:  A UPS says its battery should be replaced
|  HW-152
:  network
:  warning
:  A link at half duplex
|  HW-153
:  network
:  warning
:  Receive errors were counted during the check
|  HW-161
:  errors
:  failure
:  An error was not corrected, or the firmware recorded one from before this start
|  HW-162
:  errors
:  warning
:  A memory device had many corrected errors in a day
|  HW-163
:  errors
:  failure
:  A PCIe device stopped after a fatal error
|  HW-171
:  raid
:  failure or warning
:  A volume is degraded or offline, or partly degraded
|  HW-172
:  raid
:  failure
:  A disk behind the controller has failed
|  HW-173
:  raid
:  failure
:  A disk behind the controller is predicted to fail
|  HW-174
:  raid
:  failure or warning
:  The controller's battery has failed or is gone, or is worn
|  HW-175
:  raid
:  failure
:  The controller reports a fault
|  HW-181
:  screens
:  warning
:  A person saw dots that stay dark or lit
|  HW-182
:  screens
:  failure
:  A person saw lines or bands
|  HW-183
:  screens
:  warning
:  A person saw color or brightness that is not even
|  HW-184
:  screens
:  warning
:  A person saw a picture cut off at an edge

# EXIT STATUS

*hardware check*:

0
	Every check that ran passed, and some did.

1
	A check failed.

2
	No check failed, and one gave a warning.

3
	It could not run: a mistake in the command line, no disk of that
	name, the person was not an administrator, a full check was not
	confirmed, Ctrl-C stopped it before it found anything, or no check
	could be made (every one was skipped).

*hardware last* gives the status the saved check ended with, or 3 when
none is saved. *hardware history*, *hardware show*, *hardware sensors*,
*hardware devices*, *hardware errors*, *hardware power*, *hardware screens*,
*hardware inputs*, *hardware server* and *hardware firmware* give 0, or 3
when the command line is wrong or what they read cannot be read; for
*hardware inputs --hid* that includes a _name_ that is no HID device, and
for *hardware inputs --record* a caller who is not an administrator.
*hardware server set* gives 0 when it wrote the file; 3 for a mistake in
the command line, for a person who is not an administrator, and for a
file it cannot read or write.

*hardware share* gives 0 when it did what was asked, or when you quit
without sending; 3 for a mistake in the command line, for what reportd
refuses, and when reportd does not answer.

*hardware memtest*: 0 when it did what was asked, or when there was
nothing to take back; 1 when it was refused, because the person is not an
administrator or the next start is taken (*HW-105*); 3 for a mistake in
the command line.

# SIGNALS

Ctrl-C, or SIGTERM or SIGHUP, stops the check at once. It aborts the
disk self-tests it started, and leaves any that were running before.

# FILES

_/system/state/hardware/last.json_
	The result of the last check, as described under *RESULT*.

_/system/state/hardware/history_
	A line for each check that was kept, as described under *HISTORY*.

_/system/state/hardware/memtest-asked.json_
	That a memory test is asked for the next start, with when and by
	whom. It is there from *--next-start* until the start that is
	told of it, or *--cancel*, and anyone may read it.

_/system/state/hardware/memtest.json_
	The last memory test at a start and the ten before it, as
	*hardware memtest --status --json* prints them.

_/kernel/boot/memtest_, _/kernel/cmdline_
	The kernel's result of the test of this start, which is there only
	when it ran, and the start's boot options, which have *memtest=once*
	for it (*radix-sysfs*(5)).

_/system/live/diskhealth/_
	What *hardware sensors* reads of the disks (*diskhealth*(8)).

_/kernel/class/dmi/id_, _/kernel/cpus_
	What *hardware show* reads of the firmware and the processors, and
	*hardware server* and *hardware firmware* of the machine and the
	BIOS.

_/system/live/metrics/bmc_
	What the BMC last said, which *metricsd*(8) writes and *hardware
	server* and *hardware firmware* read.

_/system/settings/server.toml_
	The rack location and the electricity rate that *hardware server
	set* writes and *hardware server* shows (*server.toml*(5)).

_/kernel/raid_, _/kernel/firmware/slots_, _/kernel/firmware/microcode_,
_/kernel/bus/pci/devices_
	The disks in their bays, the slots, the microcode and the labels of
	the onboard devices that *hardware server* and *hardware firmware*
	read (*radix-sysfs*(5)).

_/devices/ipmi0_
	The BMC's interface, which *hardware show* and *hardware sensors* ask
	for the BMC's name and sensors when the caller may open it, and which
	only root may (*bmc*(8), *radix-ipmi*(4)).

_/kernel/ras/errors_, _/kernel/ras/counts_
	What *hardware errors* and the errors area read (*radix-sysfs*(5)).

_/kernel/class/display/state_
	What *hardware screens* reads, and *hardware show* counts the
	screens from (*radix-sysfs*(5)).

_/kernel/class/input/state_
	What *hardware inputs* reads, and *hardware show* counts the input
	devices from (*radix-sysfs*(5)).

_/kernel/bus/hid/devices_
	The HID devices and their report descriptors, which *hardware
	inputs --hid* prints (*radix-sysfs*(5)).

_/devices/input/N_
	The device whose events *hardware inputs --record* writes
	(*radix-input*(2)).

_/system/state/hardware/input-N-DATE-TIME.events_
	A recording of input device N that *hardware inputs --record* made.

_/kernel/devices/system/edac_, _/kernel/class/hwmon_,
_/kernel/class/power_supply_, _/kernel/class/net_, _/kernel/block_
	What the checks and *hardware power* read (*radix-sysfs*(5)).

_/system/live/reports/socket_
	Where *hardware share* asks *reportd*(8).

_/system/settings/report.toml_
	The reports server, and whether profiles are sent
	(*report.toml*(5)).

_/devices/kmsg_
	The kernel's log, which the check reads for machine checks and
	writes its line to (*dmesg*(1)).

# EXAMPLES

A quick check:

```
elevate hardware check
```

Only the disks, and only one of them, with the processors left alone:

```
elevate hardware check disks --disk sdb
```

A full check, which asks first, and with its result to read later:

```
elevate hardware check --full
elevate hardware last
```

The result for another program:

```
elevate hardware check --json > result.json
```

A check that says how far it is on standard error, with its result alone
on standard output:

```
elevate hardware check memory cpu --json --progress > result.json
```

The screens by eye, from a terminal in the desktop:

```
elevate hardware check screens
```

The checks that were kept, and what the machine is:

```
hardware history
hardware show
```

The temperatures, and what the machine's cards and disks are:

```
hardware sensors
hardware devices
```

The screens, and the modes each monitor offers:

```
hardware screens
```

The keyboards, mice and other input devices:

```
hardware inputs
```

The report descriptor of input device 3, to attach to a report of a
touchpad that does not work:

```
hardware inputs --hid 3
```

Ten seconds of what input device 3 says, to move a finger over it
meanwhile:

```
elevate hardware inputs --record 3 10
```

The hardware errors of the last hour:

```
hardware errors --since 3600
```

What a server is: its power supplies, fans, bays and ports, for a script
and for a person, and the firmware it runs:

```
hardware server --json
hardware server
hardware firmware
```

Say where the server stands, and what its electricity costs a kilowatt
hour:

```
elevate hardware server set rack "Rack B4, U12"
elevate hardware server set rate 0.25 EUR
elevate hardware server set rate --none
```

Read what would be shared, and send it or not:

```
hardware share
```

The same with the third part left out, written to a file and not sent:

```
hardware share --leave-out 3 --save profile.json
```

See what was sent, and take one back:

```
hardware share list
hardware share delete 4f3a9c0e
```

The memory tested at the next start, and the restart that takes it:

```
elevate hardware memtest --next-start
elevate shutdown -r now
hardware memtest --status
```

# SEE ALSO

*consoled*(8), *diskhealth*(8), *sensors*(1), *nic*(8), *netcheck*(8), *dmesg*(1),
*elevate*(8), *hwinfo*(8), *inputd*(8), *lscpu*(1), *lspci*(8), *lsusb*(8),
*radix-block*(2), *radix-display*(2), *radix-input*(2), *radix-sysfs*(5), *log*(1), *metrics*(1),
*metricsd*(8),
*changes*(1), *alertd*(8), *shutdown*(8), *screen-check*(8), *desktop*(1), *systools*(1), *bmc*(8),
*radix-ipmi*(4), *server.toml*(5), *storage*(8), *reportd*(8),
*report.toml*(5), *dukovo-privacy*(7)
