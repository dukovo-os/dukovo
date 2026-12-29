metricsd(8) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

metricsd - keep the machine's history, warn early, and answer Prometheus

# SYNOPSIS

*metricsd run* [*--step* _seconds_]

# DESCRIPTION

metricsd reads the machine once a step (ADR 0484): the processors,
load, memory and swap, each disk's reads and writes, each filesystem's
use, each network card, the temperatures, including those of the disks,
what each service uses, each network module and bond (see *PORTS, MODULES
AND BONDS*), each Btrfs volume's missing disks, the hardware
errors the kernel has heard of, each RAID controller's volumes, disks and
battery, and on a server its BMC's temperatures, fans and power (see *THE
BMC*). It keeps each reading in a history of
two weeks at the step and a year at one record an hour, and writes the
newest reading as text, so that *metrics*(1) and the web console show
the machine's past and now with nothing to install. Spark runs *metricsd
run* as the *metricsd* service, after the network (*spark*(8)).

metricsd also warns before trouble turns into lost data: a filesystem
nearly full or filling fast, a Btrfs volume with a disk missing, memory
nearly used up, a sensor close to its limit, a certificate about to end,
a hardware error that was not corrected, a memory device that corrects
many errors, a RAID volume that lost a disk, and a RAID controller's
disk, battery or fault. It gives its warnings to *alertd*(8), which tells the owner of each once
(*alerts*(8)).

When *metrics.toml*(5) names an address, metricsd answers a Prometheus
server there with node_exporter's metric names, so that dashboards made
for node_exporter work as they are. Nothing leaves the machine
otherwise: metricsd sends nothing on its own (*dukovo-privacy*(7)).

The step is 60 seconds. *--step* sets it from 1 second to an hour, for
tests; the history's files hold rows at the step they were written at.

metricsd never ends because of what it reads or writes. A source that is
not there, a machine with no sensor or no Btrfs, has no series. A folder
that cannot be made or a disk that takes no writes is said once in the
log (*log*(1)) and again when it is over, and the rows wait in memory, a
day of them at most, until the disk takes them.

# SERIES

A series is a metric and, for what there are several of, an instance:
*fs.used{/data}*. At most 1024 series are kept; one that would be the
1025th is left out, and the log says so once. A series that has no value
at a step, or no value yet, is missing for it.

[[ *Metric*
:[ *Instance*
:[ *Unit, for each step*
|  cpu, cpu.user, cpu.system
:  none
:  percent of all processors
|  load
:  none
:  the load over 1 minute
|  memory.used, memory.available, swap.used
:  none
:  bytes
|  disk.read, disk.write
:  the disk
:  bytes a second
|  disk.busy
:  the disk
:  percent of the step with a request in flight
|  fs.used, fs.size
:  the mount point
:  bytes
|  net.rx, net.tx
:  the card
:  bytes a second
|  net.errors
:  the card
:  receive and send errors and drops in the step
|  temp
:  chip/label, or chip/tempN without a label; zone/type for a thermal zone; disk/name for a disk
:  degrees Celsius
|  bmc.temp
:  the BMC's sensor, by the name the BMC gives it
:  degrees Celsius
|  bmc.fan
:  the BMC's sensor
:  revolutions a minute
|  bmc.power
:  the BMC's sensor
:  watts, or the unit the sensor has
|  bmc.watts
:  none
:  watts the whole machine draws, from the BMC's DCMI power reading
|  service.cpu
:  the service
:  percent of one processor
|  service.memory
:  the service
:  bytes resident
|  btrfs.missing, btrfs.behind
:  the volume's label, else its UUID
:  disks
|  raid.rebuild
:  the RAID controller's number
:  percent done of the disk furthest behind, only while one is rebuilt
|  raid.battery
:  the RAID controller's number
:  percent the battery is charged
|  raid.temperature
:  the RAID controller's number
:  degrees Celsius
|  ras.corrected, ras.uncorrected
:  none
:  hardware errors the kernel counted in the step, corrected and not
|  ras.dimm
:  the memory device's place on the board, else its handle
:  corrected errors of the device in the step
|  cpu
:  _socket0_, _socket1_..., only with two or more processors
:  percent of the processor's time at work
|  cpu.power
:  the processor's socket
:  watts
|  memory.used
:  _node0_, _node1_..., only with two or more NUMA nodes
:  bytes of the node not free, the file cache among them
|  ras.processor
:  the processor's socket
:  corrected errors of the processor in the step

Rates are over the real time between two readings, on the monotonic
clock. The first reading after metricsd starts has no rates, and a
counter that went backwards, because a card or a disk was replaced, gives
no value for that step, never a negative one.

*memory.used* is what is neither free nor the page cache, which the
kernel gives back when programs need it; *memory.available* is the free
memory and the page cache. *fs.used* is the blocks that are not free,
times the block size, and *fs.size* all of them. The filesystems are
those of _/processes/mounts_ that are Btrfs, ext4, XFS, FAT, NTFS or
exFAT, wherever they are mounted, and those mounted read-only too. One
mounted in several places, as the system's volume is at
_/volumes/sda3_ and its folders at _/system_, _/users_ and the rest, is
one series, named by the first of its mounts there, so that its history
and its warnings are not repeated for each. The
loopback card is left out of the history's *net.rx*, *net.tx* and
*net.errors*, but not of the endpoint's, as node_exporter has it. A
thermal zone of the firmware whose type another zone has is told by its
number: *zone/acpitz-0*. A disk's temperature, *temp{disk/sda}*, is what
*diskhealth*(8) read at its last look, which it makes every 10 minutes;
the series has a point for each step that reading is not older than 15
minutes, and has none for a disk that sleeps, which is not read so as
not to wake it. *service.cpu* and *service.memory* are those of
the processes of a service's resource domain (*spark*(8)); the processes
of sessions and apps count in *cpu* and *memory.used* only. The
*ras* series are the differences of the counts in _/kernel/ras/counts_
(*hardware errors* shows them): the first step after metricsd starts and
the first after the machine starts again have no value, and a machine
whose kernel keeps no such record has no *ras* series. A memory device
is the place its locator names in the firmware's tables, such as
*DIMM_A1*, with its handle, as *A1 (0x1100)*, where two devices have the
same locator, and its handle alone, as *0x1100*, where the tables give none.

The kernel forgets its counts of errors when the machine starts again, so
metricsd also keeps them by local day, for each memory device
(_dimm:DIMM A1_) and processor (_processor:1_), in
_errors-by-day.json_, which *hardware memory* and *hardware processors*
read. It is written when a count grew, and once when there is none, so
that it says since when no error has been seen. A day's growth of the
counts goes to the day it is read, 400 days are kept for each part, and
the totals keep growing. A module's part also keeps its serial and part
number, which metricsd reads from the firmware's tables with the read-only
platform capability, and begins anew when another module is in the slot; a
firmware that gives neither number leaves the errors with the slot. A file
that does not read is begun again, which the log says.

# PORTS, MODULES AND BONDS

Once an hour metricsd reads the module in each cage (SFP+ or QSFP), by its
memory in _/kernel/class/net/_name_/module_, and keeps the light it sends
and receives and its temperature by port. It keeps each bond's failovers
with their times, each card's errors by hour and the speeds each port's
link had, all for 30 days, in _links.json_ of the history's folder.
*metrics network* prints it, and the web console's Networking page draws
it. A module that is changed starts its port's history again.

# THE BMC

A server's baseboard management controller (*bmc*(8)) is asked through
_/devices/ipmi0_ at each step, when the machine has one and the service file
gives it. The sensor data repository is read when metricsd starts, and again
when the BMC says its repository changed; each step after that sends
Get Sensor Reading for every sensor. The temperatures, fans and power
sensors are the series *bmc.temp{name}*, *bmc.fan{name}* and *bmc.power{name}*. A
sensor's name is as the BMC gives it, with braces and control characters
made underscores, and two sensors of one kind with one name are told apart
by their numbers: *bmc.temp{Temp #4}*. A sensor the BMC has no reading for
at a step, or that another controller owns, has no value for it. Voltages and
currents are not kept as series, but are in the snapshot. A BMC with DCMI
power management also gives the series *bmc.watts*, the machine's draw.

metricsd is the one regular reader of the BMC, which is slow and for an
administrator. Each step it writes what it read to _/system/live/metrics/bmc_,
which anyone may read (mode 0644): one line of JSON, written beside the file and
renamed. A machine with no BMC has no such file, and a BMC that stops answering
leaves the last one, whose _time_ says how old it is. It has _format_ (1),
_time_ (RFC 3339 in UTC), _bmc_ (_maker_, _firmware_, _ipmi_version_ and
_lan_address_, asked at the start and every 60th step, or _null_), _identify_
(*off*, *timed*, *on*, or _null_ when the BMC does not tell), _power_ (_watts_,
_minimum_, _maximum_, _average_ and _period_seconds_, or _null_ without DCMI or
when the BMC does not measure), _power_cap_ (_watts_, or _null_ for none, and
_active_, asked every 10th step, _null_ without DCMI), _sensors_ (every sensor
as *bmc sensors --json* has it), _series_ (a list beside _sensors_: for each,
the instance its series is kept under, as *Inlet Temp* of *bmc.temp{Inlet
Temp}*, or _null_ for one that has none), _log_ (_entries_, _free_bytes_, _capacity_,
which is the entries and the room for more at 16 bytes each, and _overflow_)
and _events_ (the newest 200 entries of the log as *bmc events --json* has
them, oldest first). Their _time_ is RFC 3339 in UTC, as in the log lines.

A blink of the identify light longer than the 255 seconds IPMI counts is kept
by metricsd: *bmc identify* turns the light on until it is turned off and writes
when it is due, as RFC 3339 in UTC, to _/system/live/metrics/identify-until_;
at each step metricsd sends the BMC the seconds that are left, 255 at most, and
when it is due turns the light off and removes the file. With a step longer than
255 seconds the light goes out between steps.

Each step also asks the BMC whether its event log changed, and reads it
only when it did. A BMC that refuses the log or gives a broken one still
has its sensors and snapshot, and the log is said once to be unreadable and
tried again at each step. Each entry that is new since the last look is written to
the log (*log*(1)) as *BMC event log, record* _id_, _when_*:* _what_. The
id is decimal. _When_ is the entry's time as RFC 3339 in UTC to the second
(*2026-12-01T16:14:01Z*), *start +*_HH:MM:SS_ (with _D-_ before it past a
day) for an entry stamped before the
BMC's clock was set, or *no time*. _What_ is the plain sentence the entry has,
else the sensor and the event, *SENSOR: EVENT*. It is said at the priority its
severity has: informational,
warning, error for a critical one and critical for a non-recoverable one. An
entry that is critical or non-recoverable is also told to *alertd*(8), once,
as an alert about hardware, whose key is *bmc-event:*_id_. The place the log
was read to is kept in _bmc-events_ of the history's folder, so that a
restart tells only of what came after it. With no such file, as at the first
start, the entries that are there are taken as seen: a machine's start does
not replay its log. A log that was erased and filled again is new from its
first entry.

A machine with no _/devices/ipmi0_ has no such series and entries. A BMC
that metricsd may not open, or that does not answer, is said once in the log
and tried again at each step.

# THE HISTORY

The history is in _/system/state/metrics_. A file for each UTC day in
_minutes_ holds a row for each step, and a file for each UTC month in
_hours_ holds, for each hour, the average, the least and the greatest of
each series over it. Each file is a run of records, each with its kind,
its length and a CRC-32, and is only ever added to, so that Btrfs never
rewrites an old extent for it and snapshots go on sharing them.

Rows are kept in memory and written, with a sync, after each 10 steps
and when metricsd is stopped: a power cut loses the last 10 steps' at
most. A file that a power cut left with half a record is cut back to its
last whole record when metricsd starts, and a record that fails its
checksum ends the reading of its file, with no error. A series that is
new is added at the step it first has, and its earlier rows have no
value for it.

Once an hour, minute files older than 15 days are deleted, and hour
files older than 13 months, but the newest 14 of the first kind and 13
of the second always stay, so that a machine that was off for a month
keeps what it had.

*metrics*(1) and the web console read these files themselves, from the
minute files for a range that starts within 14 days, and from the hour
files, which give their averages, for an older one.

The newest row is also written, as lines of a series' name, a space and
its value, to _/system/live/metrics/now_, at each step: it is written
beside the file and renamed over it, so that a reader never has half of
it. A name may hold spaces, a sensor's label, so the value is what
follows the last one. A series with no value has no line. The file is
in the live folder, so a boot begins without it.

# EARLY WARNINGS

After each step metricsd works out the whole set of problems the reading
shows and gives it to *alertd*(8) as its alerts, when it has changed
since the last time and in any case every 10 minutes, so that alertd's
view catches up after a restart of either. A set that alertd does not
take, because it is not running, is tried again after 10 seconds, and
said once in the log. Each check has a hysteresis, so that a value on its
line does not raise and clear its alert again and again. The lines are
set in *metrics.toml*(5).

[[ *Key*
:[ *Raised when*
:[ *Severity*
:[ *Cleared when*
|  fs-full:_mount_
:  the filesystem is *filesystem* percent full (90 unless set)
:  warning; critical from 97 percent
:  it is below *filesystem* less 3 percent; a critical one is a warning again below 94 percent
|  fs-filling:_mount_
:  the filesystem is half full and the line through the last 6 hours of its use, 30 readings at least, reaches its size within *filling-days* (3)
:  warning
:  the line reaches it in more than 1.5 times *filling-days*, or it is under half full
|  btrfs-missing:_volume_
:  a disk of the volume is missing or failed
:  critical
:  none is
|  btrfs-behind:_volume_
:  a disk of the volume missed changes
:  warning
:  none has
|  memory:low
:  less than 5 percent of memory is available for 5 steps in a row
:  warning
:  10 percent is
|  temp:_chip/label_
:  a sensor is *temperature-margin* degrees (5) below its critical temperature, or at its maximum where it has no critical one, for 5 steps in a row
:  warning; critical at its critical temperature
:  it is 3 degrees below the line it was raised at; a critical one is a warning again 3 degrees below its critical temperature
|  temp:disk/_name_
:  a disk is at its warning temperature, the disk's own or the usual for its kind (*diskhealth*(8)), for 5 steps in a row
:  warning; critical at its critical temperature
:  it is 3 degrees below the line it was raised at; a critical one is a warning again 3 degrees below its critical temperature
|  ras:_start_:_number_
:  the kernel recorded an error that was not corrected (recoverable or fatal), or the firmware recorded one from before this start (the BERT); _number_ is the error's number in _/kernel/ras/errors_, and _start_ tells this start of the machine from another
:  critical
:  metricsd or the machine starts again; the newest 20 are kept
|  ras:_start_:unlisted:_count_
:  the kernel counts more errors that were not corrected than _/kernel/ras/errors_ has lines for; _count_ is how many more
:  critical
:  metricsd or the machine starts again; kept with the others, the newest 20
|  ras-dimm:_locator_
:  a memory device had *dimm_corrected_per_day* (24) corrected errors or more in the last 24 hours
:  warning
:  it is under three quarters of that
|  certificate:_file_
:  the first certificate in a *.pem* or *.crt* file of _/system/settings/ssl_ ends within *certificate-days* (14)
:  warning; critical within 3 days, or once it has ended
:  it is renewed, or the file is gone
|  raid-volume:_controller_-_target_
:  a volume of a RAID controller (*storage raid*, *storage*(8)) is degraded or offline, or partly degraded
:  critical; a warning when it is partly degraded
:  the volume is optimal again
|  raid-disk:_controller_-_id_
:  a disk behind a RAID controller has failed, or the controller or the disk itself expects it to fail
:  critical when it failed; a warning when it is expected to
:  the disk is replaced, or no longer expected to fail
|  raid-battery:_controller_
:  the controller's battery has failed or is missing, or is worn, or its last test of its capacity failed
:  critical when it failed or is gone; a warning when it is worn
:  the battery is replaced, or its state is good again
|  raid-controller:_controller_
:  the controller reports a fault
:  critical
:  it no longer does
|  raid-foreign:_controller_
:  disks of the controller hold another controller's setup
:  warning
:  it is imported or cleared
|  net-optics:_port_
:  a module reads past a warning limit its maker gives, or receives 2 dB less light than 30 days ago (with 7 days of history at least), twice in a row
:  warning
:  it does not
|  net-bond:_name_
:  a bond of several ports has no spare, or its ports answer to two switch partners, twice in a row
:  warning
:  neither is so
|  net-slow:_port_
:  a link is slower than both the card and the module can go and than it was in the last 30 days, twice in a row; a link that has always been slow is none
:  warning
:  it is not
|  raid-test:_controller_-_id_
:  the newest self-test in the log of a disk behind a RAID controller that passed or failed is a failed one (read once an hour from _/kernel/raid/n/test/id_)
:  warning
:  a later test passes, or the disk is gone

A filesystem mounted read-only is not checked, since freeing space on it
is not something its owner can do. A sensor with neither a critical
temperature nor a maximum is not checked, and neither is a disk that gives
no temperature or no limits. A file in _/system/settings/ssl_
that holds only a key is skipped, and the certificates are read at start
and then once an hour, not at each step. After a restart the line of a
filesystem's filling starts from the history, not from nothing.

A hardware error is alerted once. Its key has the mark of the start of
the machine, which is in _/system/live/metrics/errors-boot_ and does not
move when the clock is set, so that the next start's errors, numbered from 1
again, are told. A restart of metricsd raises the same keys again from the
record, which tells nobody. A memory device's corrected errors of the last
24 hours are the most that the history (*ras.dimm*), the record's lines
and, less than a day after a start, the counts since it know of.
A corrected error alone is no alert: it is in the history, and a device
with many of them is the warning.

Each title names the thing and the number: "/data is 93% full (1.2 TB of
1.3 TB)", "/data will be full in about 2 days at the last 6 hours' rate",
"Btrfs volume data is missing 1 of its 2 disks (device ID 2); its data has
no second copy until it is replaced". Each detail says what to do, and ends
with an error ID, *MET-101* for a full filesystem, *MET-102* for a filling
one, *MET-103* and *MET-104* for a missing and a lagging disk, *MET-105*
for memory, *MET-106* for a sensor, *MET-107* for a certificate, *MET-108*
for a disk that is too hot, whose title has the disk's model, *MET-109* for
a hardware error and *MET-110* for a memory device with many corrected
errors. A RAID volume that is degraded or offline is *MET-111*, a disk
behind a RAID controller that failed or is expected to *MET-112*, a
controller's battery *MET-113*, a controller in fault *MET-114*, a foreign
setup *MET-115* and a failed self-test *MET-116*. A module whose light is
weak or whose reading is past a limit is *MET-117*, a bond with no spare or
two partners *MET-118* and a slow link *MET-119*. The support center has a
page for each.

# PROMETHEUS

With *listen* and *allow* in *metrics.toml*(5), metricsd answers *GET
/metrics* on each address in Prometheus's text format, version 0.0.4, as
node_exporter does for the metrics it has. The values are read when they
are asked for, not taken from the history, and counters count from boot.

*node_cpu_seconds_total*{cpu,mode}, with the modes *user*, *system* and
*idle*; *node_load1*, *node_load5* and *node_load15*;
*node_memory_MemTotal_bytes*, *node_memory_MemAvailable_bytes*,
*node_memory_SwapTotal_bytes* and *node_memory_SwapFree_bytes*;
*node_filesystem_size_bytes*, *node_filesystem_free_bytes* and
*node_filesystem_avail_bytes*{device,fstype,mountpoint};
*node_disk_read_bytes_total*, *node_disk_written_bytes_total*,
*node_disk_reads_completed_total*, *node_disk_writes_completed_total*
and *node_disk_io_time_seconds_total*{device};
*node_network_receive_bytes_total*, *node_network_transmit_bytes_total*,
*node_network_receive_errs_total* and
*node_network_transmit_errs_total*{device};
*node_hwmon_temp_celsius*{chip,sensor}, a disk's with the chip *disk*;
*node_boot_time_seconds* and
*node_time_seconds*; *node_uname_info*{sysname,release,machine,nodename};
*node_rapl_package_joules_total*{index}, the energy a processor has used;
and *node_memory_numa_MemTotal_bytes* and
*node_memory_numa_MemFree_bytes*{node}.

Dukovo's own are *dukovo_service_cpu_seconds_total*{service} and
*dukovo_service_memory_bytes*{service}; *dukovo_btrfs_disks_missing*{volume}
and *dukovo_btrfs_disks_behind*{volume}; *dukovo_optics_receive_dbm*,
*dukovo_optics_transmit_dbm* and *dukovo_optics_temperature_celsius*{device},
the last hourly reading of each module;
*dukovo_bond_failovers_30d*{master}; and
*dukovo_alerts_active*{severity}, the alerts that are active as alertd
says, left out when alertd does not answer.

One thread answers one connection at a time. A request from an address
that is not in *allow* is closed before a byte of it is read. The head of
a request may be 8 KiB, and all of it has to arrive within 5 seconds; a
longer one is answered with 431, and one that is slow is closed. Any path
other than _/metrics_ is answered with 404 and any method but GET with
405, and each answer closes the connection. The endpoint is plain HTTP,
for a network the owner trusts: it has no TLS and no password, and *allow*
is what says who may ask. An address that cannot be bound yet, because
the card has not got it, is tried again every 10 seconds, and said once.

# SIGNALS

*SIGHUP*
	Read _metrics.toml_ again: *service metricsd reload* (*service*(8))
	sends it. An endpoint whose *listen* and *allow* did not change is
	left alone, and the thresholds apply from the next step.

*SIGTERM*
	Write the rows waiting and end.

# FILES

_/system/settings/metrics.toml_
	The Prometheus endpoint and the warnings' thresholds
	(*metrics.toml*(5)). The file that comes with the system holds
	only comments.

_/system/state/metrics/minutes/_YYYY-MM-DD_
	A UTC day's rows, one for each step.

_/system/state/metrics/hours/_YYYY-MM
	A UTC month's hours.

_/system/state/metrics/links.json_
	The modules' light and temperature, the bonds' failovers and the cards'
	errors and speeds, for 30 days.

_/system/state/metrics/errors-by-day.json_
	The hardware errors of each memory device and processor by day.

_/system/live/metrics/errors-boot_
	The mark of this start of the machine, which the ledger's last counts
	and the keys of the hardware errors' alerts are of.

_/kernel/ras/errors_, _/kernel/ras/counts_
	The kernel's record of hardware errors (*radix-sysfs*(5)).

_/system/live/metrics/now_
	The newest row as text, for *metrics now*.

_/system/settings/ssl_
	The certificates that are checked for their end.

_/system/live/alerts/socket_
	alertd's socket, where the alerts are given.

_/system/live/diskhealth/_
	What each disk's temperature is read from (*diskhealth*(8)).

_/system/state/metrics/bmc-events_
	The last entry of the BMC's event log that was looked at: its number
	and time, or *empty*.

_/system/live/metrics/bmc_
	The snapshot of the BMC.

_/system/live/metrics/identify-until_
	When a long blink of the identify light is due.

_/devices/ipmi0_
	The BMC's interface (*radix-ipmi*(4)).

_/system/settings/spark/services/metricsd.toml_
	Its service. It holds the history, the newest row and the port 9100
	to listen on, and the BMC's interface (*service.toml*(5)). It reads each filesystem's space
	from the kernel's _/kernel/fs/space_ (*radix-sysfs*(5)), so it needs
	no view of the mounts themselves.

# EXIT STATUS

*run* exits with 0 when it was stopped, and with 1 for a mistake in the
command line.

Not yet: TLS and passwords on the Prometheus endpoint, which *allow*
stands in for.

# EXAMPLES

See the machine now, then the last hour of a filesystem's use, with
the points averaged to the quarter hour:

```
$ metrics
$ metrics show fs.used --since 1h --every 15m
```

Let a Prometheus server at 192.168.1.20 scrape the machine, which is at
192.168.1.10:

```
# cat /system/settings/metrics.toml
[prometheus]
listen = ["192.168.1.10:9100"]
allow = ["192.168.1.20"]

# service metricsd reload
$ curl http://192.168.1.10:9100/metrics
```

# SEE ALSO

*metrics*(1), *metrics.toml*(5), *alertd*(8), *alerts*(8), *diskhealth*(8),
*hardware*(8), *bmc*(8), *radix-ipmi*(4), *log*(1),
*dukovo-privacy*(7), *radix-proc*(5), *radix-sysfs*(5), *service*(8),
*spark*(8), *systools*(1)
