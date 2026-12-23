<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Checking the hardware

`hardware check` looks for hardware that is failing: a disk with sectors
it cannot read, memory that gives back a wrong value, a processor that
computes a wrong answer when it works hard, a fan that stopped, a battery
that is worn out, a network cable that has dropped to half duplex. It
runs while the system does, says what it found as it goes, and keeps the
result. The full reference is hardware(8); each warning and failure has a
page in the support center under its ID, such as HW-113.

Run it when a machine behaves oddly, when a disk or the memory is new or
second-hand, after a fall or a hot day, and before a machine is trusted
with data that matters. It changes nothing on any disk. It needs an
administrator, since only one may read the disks whole and start their
self-tests:

```
elevate hardware check
```

## The quick check

A quick check takes about three minutes, most of it a disk testing itself,
and says how long before it starts. Each check prints a line when it
ends, in the order they end:

```
Checking the hardware: a quick check, about 3 minutes. Ctrl-C stops it.
sensors  hardware monitors      skipped  the kernel shows no temperature or fan on this machine
battery  battery                skipped  this machine has no battery or UPS
disks    sda health             passed   Samsung SSD 860: PASSED, 31 °C, 1,204 hours on
memory   memory test            passed   1.0G tested by 4 CPUs; Test the memory in the start menu tests all of it
memory   memory errors          passed   none counted since the start
disks    sda self-test          passed   the short self-test ended without an error, at hour 1204
disks    sda read scan          passed   read 1.0G of the disk's 477G; none unreadable, none slow
cpu      load                   passed   4 CPUs ran 148,203 rounds in 60 seconds, and every answer agreed
cpu      temperature            passed   hottest is Package id 0 at 71.0 °C (high limit 100.0 °C)
cpu      machine checks         passed   none in the kernel's log since the start
network  enp1s0                 passed   link up at 1000 Mb/s, full duplex; no receive errors during the check
errors   hardware errors        passed   none heard of since the start
10 passed, 0 warnings, 0 FAILED, 2 skipped
```

Each line is one check, and each ends in one of four ways:

| Result | What it means |
| --- | --- |
| `passed` | The check found nothing wrong |
| `warning` | Something is wrong or about to be, and nothing has been lost yet |
| `FAILED` | The hardware is faulty: do not trust it with data |
| `skipped` | The check could not be made, and the line says why: this machine has no battery, a disk keeps no record of its health, a self-test was already running |

A warning or a failure has a second line, under it, with the ID of its
page and one sentence on what to do. The page says more: what the line
means, the steps in order and how to tell that they worked.

```
disks    sda read scan          FAILED   unreadable sectors: 40000-40001; 1.0G read
         HW-113: Back up what is on the disk now, and replace it.
```

The command ends with a status that a script can read: 0 when every check
that ran passed, 1 when one failed, 2 when none failed and one warned,
and 3 when it could not run, for instance because the person was not an
administrator, or because every check was skipped.

### What it looks at

| Area | What the check does |
| --- | --- |
| Memory | Reads the memory controller's count of the errors it found since the start, and tests part of the free memory: a quarter of it, at most 1 GiB |
| Disks | For each disk: what it says of its own health, its short self-test, and a read of 1 GiB of it, in 256 pieces spread over its whole size |
| CPU | Runs every processor at full load for a minute, with the same work on each, and every answer must be the same; reads the temperatures meanwhile, and counts the machine checks in the kernel's log |
| Sensors | The temperatures and fans of the hardware monitors, at rest, against the limits each monitor gives |
| Battery | How much each battery holds when full, against what it held new |
| Network | Each card's link: its speed and duplex, and the receive errors it counted during the check |
| Errors | The hardware errors the kernel has heard of since the start, from the processors and from the firmware (see "Hardware errors" below) |
| RAID | Each RAID controller: whether it is in fault, whether each volume is optimal, whether a disk behind it has failed or is expected to, and whether its battery holds. The disks area reads the health of those disks too, as `raid0:bay4` |
| BMC | On a server with a BMC, from what `metricsd` last read of it: that it answers, that its event log has room and, run as root, that no account keeps the factory password |
| Power | On a server with a BMC, each power supply and whether the supplies cover each other |
| Population | On a machine with two processors or a board Dukovo knows (today the Dell PowerEdge R740), how the memory is spread over the slots |
| Screens | Only when named: shows each screen plain pictures and asks you what you saw ("The screens, by eye" below) |

To check only some areas, name them: `elevate hardware check memory disks`.
`--disk sdb` checks one disk, `--time 30` runs the processors for 30
seconds instead of a minute.

A disk that fails a read is not given up on at once. The check reads the
failed piece again in halves, down to single sectors, and names the
first ten ranges of sectors that cannot be read. The kernel tries each
failed read several times first, so a disk with bad sectors takes longer.

The check leaves a disk's own test of itself to the disk: it starts the
test, asks how far it is every five seconds, and reads the result from the
disk's own log. If the person presses Ctrl-C, the check stops at once and
aborts the self-tests it started.

## Hardware errors

The kernel records every hardware error it hears of. Some come from the
processors, which find them in the memory, the caches and the buses, and some
from the firmware, which reports them in its own words. The kernel keeps the
last 256 in `/kernel/ras/errors`, and counts all of them in
`/kernel/ras/counts`. Anyone may read both, and `hardware errors` shows them:

```
$ hardware errors
TIME    SOURCE  SEVERITY   KIND    PART    WHAT
40.002  ghes3   corrected  memory  DIMM 0  memory error: type single-bit ECC, address 0x12345000

Memory devices with errors since this boot:
  DIMM_A1 (16G): 1 corrected, 0 uncorrected
```

A machine with none says **No hardware errors since this boot.** `--since 3600`
shows only the last hour, and `--json` gives the same for another program.

Each error says how bad it was. A **corrected** error was made right by the
hardware and lost nothing. A **recoverable** error was not corrected, and the
machine went on. A **fatal** one was not corrected, and the machine could not
go on. The firmware also keeps a record of the error that ended the last run,
if one did, and the kernel reads it at the start: it has the source `bert`, and
the check says it is from before this start.

The errors area of the check passes when none is heard of or only a few are
corrected. It **fails** when this start has an error that was not corrected, or
the firmware recorded one from before it
([HW-161](../../errors/HW-161.md)). It **warns** when one memory device had 24
corrected errors or more in the last 24 hours
([HW-162](../../errors/HW-162.md)); the memory line of the check names the
devices that have errors, too. It also **fails** for each PCIe device the kernel
stopped after a fatal error, with a line of its own
([HW-163](../../errors/HW-163.md)); `hardware devices` shows it as failed. The history that `metricsd` keeps has them as
`ras.corrected`, `ras.uncorrected` and `ras.dimm{NAME}`, and it alerts for each
error that was not corrected, and for a memory device over the line, which
`dimm_corrected_per_day` in `/system/settings/metrics.toml` sets.

## The full check

```
elevate hardware check --full
```

A full check takes hours. The disks run their long self-tests, which take
from one to many hours a disk, and are read from end to end; the processors
run for ten minutes; and three quarters of the free memory is tested.
The machine is usable meanwhile and slower. It says how long it expects to
take, and asks before it starts; `--yes` starts it without asking, for a
script.

Run a full check when a quick one finds a warning, before a machine goes
to a new job, and when a disk is old. The self-tests of the disks run side
by side, so a machine with several disks takes about as long as its
slowest one.

## The memory test

A running system cannot test the memory it is using, which is the memory
of the kernel and of every program that runs, nor the memory the firmware
keeps for itself. The check tests a share of what is free. It writes
three patterns to it, each written and read back twice, so that a word that
changes between two reads is found as well: each word's own address,
which finds a fault in an address line; bytes of alternate bits, 0x55 and
then 0xAA, which flip every bit both ways; and random values.

A memory test that finds nothing, in a system that runs, is a good sign
and not a proof. Two things test more of it.

`elevate hardware memtest --next-start` asks the kernel to test all the free
memory at the next start, before the first program runs, with the same three
patterns, and to take each part that reads back wrong out of use until the next
restart. It takes about 4 minutes for each 16 GiB of memory and stops after an
hour. It is asked for once: restart when it suits you, and the start after the
test is the usual one. The machine is offline while the test runs and nobody
needs to be at it. `elevate hardware memtest --cancel` takes the ask back, and
`hardware memtest --status` says whether one is asked and what the last
tests found. The start menu has one start for something other than the usual
one, so an update waiting to be tried or a search of `changes bisect` refuses the
ask ([HW-105](../../errors/HW-105.md)). A test that finds errors says in how
many places, and is [HW-103](../../errors/HW-103.md) and an alert of the kind
Hardware; one that did not end, because the power went or the machine stopped,
is [HW-104](../../errors/HW-104.md).

To test every address, with more tests, choose *Test the memory* in the start
menu. It runs memtest86+ before Dukovo starts, which needs someone at the
machine. memtest86+ is a separate program, free software by its own authors;
[memtest.org](https://memtest.org) says what it tests and how to read its
screen.

The check can also say of memory's faults without a test: the memory
controller counts the errors it corrects, and the ones it cannot. A
corrected error is a warning (HW-101), since memory that needs correcting
may be starting to fail; an uncorrected one means the memory gave wrong
data, and is a failure (HW-102). A machine that counts none, as a virtual
machine does not, gets a `skipped` line that says so.

## The screens, by eye

Some faults of a screen no program can find: a dot that stays dark, a
line down the picture, a corner dimmer than the rest, a picture that
reaches past the glass. For those the check shows the screen and asks
you. It is the one area that is checked only when it is named, since it
needs a person. Run it from a terminal in the desktop:

```
elevate hardware check screens
```

Each screen in turn names itself and then shows eight pictures over the
whole of it: red, green, blue, white, black, a gray ramp, a grid and
color bars. **Space** or **Enter** goes on, **Backspace** goes back, and
**Esc** ends the check. Look at each picture for a moment, from straight
in front:

| Picture | Look for |
| --- | --- |
| Red, green, blue, white | A dot that stays dark or is the wrong color; a patch that is dimmer or tinted |
| Black | A dot that stays lit; light that comes in at an edge |
| Gray ramp | 32 steps from black to white, each apart from the next; bands |
| Grid | A white line at every edge of the screen, with a red one just inside it; thin lines that are sharp |
| Color bars | White, yellow, cyan, green, magenta, red, blue and black, from the left |

After the last picture the screen asks *Was every picture whole and
even?* **Y** passes the screen, **S** skips it, and **N** asks what you
saw: press the number of each thing that fits, then Enter. Each is a
finding with a page of its own (HW-181 to HW-184):

```
Checking the screens by eye: each screen shows its pictures in turn, and asks what you saw. Esc ends it.
screens  DP-1                   passed   every picture was whole and even, at 1920 by 1080
screens  HDMI-A-1 dots          warning  dots that stay dark or lit were seen
         HW-181: Ask the screen's maker whether the number of such dots is within its warranty: they do not spread.
1 passed, 1 warning, 0 FAILED, 0 skipped
```

A laptop's panel has one more step, which follows the pictures: its
backlight is set to about half for two seconds and put back, and the
terminal asks *Did the panel get darker and then brighter again?* A no
is a failure (HW-185). It needs the device file of the backlight, which
only root opens, and a person at the terminal; without either it is
skipped, with the reason on its line.

A picture is drawn pixel for pixel whatever scale the screen is set to.
Turn a color filter and the magnifier off first, since they change what
every picture shows. With the screen reader on, each picture is said by
its name and what the screen should show, and the questions are read.
`screen-check` alone shows the pictures and keeps nothing;
screen-check(8) has the keys and the pictures in full.

## Seeing the last result

Each check that ends keeps its result in
`/system/state/hardware/last.json`, and writes one line to the log with
the status and the IDs of what it found. A check that Ctrl-C stopped does
neither, so that the last result is always of a whole check.

```
elevate hardware last
elevate log -s hardware
```

`hardware last` shows what the last check showed, with when it ended and
what release ran it. `hardware last --json` gives the file itself, and
`hardware check --json` gives the result in the same form, in place of
the lines as they end, for another program to read.

## From the web console

The web console's **Hardware** page runs the quick and the full check from
**Check the hardware**, shows the last result and the five before it, tests the
memory in the same three ways (**Test part of the memory**, **Test at the next
restart…** and the start menu's test), runs a disk's short or extended test, and
restarts or shuts the machine down. See [Hardware](web-console.md#hardware),
[Checking the hardware](web-console.md#checking-the-hardware) and [Testing the
memory](web-console.md#testing-the-memory) in the chapter on the console.

## Server management

A server has a baseboard management controller (BMC), such as Dell's iDRAC,
HPE's iLO or Lenovo's XClarity Controller: a small computer on the board that
watches the fans, power supplies, temperatures and voltages whether the
system runs or not, and keeps a log of what it saw. Dukovo talks to it through
the KCS interface that servers have, at `/devices/ipmi0`. The file belongs to
root, so run these with `elevate`. A machine with no BMC has no such file, and
none of what follows is there.

- `bmc` says what the BMC is: its maker, firmware, the IPMI version it speaks
  and the address of its network port. `bmc sensors` lists every sensor it
  has with what it reads now, `bmc events` its event log, `bmc fru` the
  inventory of the board, and `bmc lan` its network settings, which `bmc lan
  set` changes. `bmc identify` lights the machine's identify light, for 15
  seconds or the number you give, to find it in a rack. Each takes `--json`.
  See bmc(8).
- `ipmitool`, the tool server administrators script against, works as it is
  on `/dev/ipmi0`: `ipmitool sdr list`, `ipmitool sel list`,
  `ipmitool chassis identify`. Only its in-band `open` interface is there,
  which is the one that matters on the server itself.
- The BMC's watchdog is the machine's watchdog when the BMC has one: Spark
  starts it, and a machine that hangs is restarted by the BMC with the
  expiry in the BMC's event log, where `bmc events` shows it. See
  watchdog(8) and radix-ipmi(4).
- `hardware show` names the BMC, and `hardware sensors`, run with `elevate`,
  has the BMC's temperatures, fans, voltages, currents and power in a group of
  their own.
- metricsd keeps the BMC's temperatures, fans and power as the series
  `bmc.temp{name}`, `bmc.fan{name}` and `bmc.power{name}` in `metrics show`,
  writes each new entry of the event log to the log, and raises an alert, about
  hardware, for an entry that is critical or non-recoverable. It does not
  replay the log when it starts: the entries there at its first start count as
  seen. See metricsd(8).
- The web console's **Hardware** page, for an administrator whose console is
  unlocked, has the BMC's temperatures and fans among the **Temperatures and
  fans**, and a **Baseboard management controller** card: the maker, the
  firmware and the BMC's address, what is not well among its power, current and
  voltage sensors with the rest under **Show all** sensors, the last ten entries of
  the event log, and **Identify**, which lights the identify light for 15
  seconds.

The BMC's sensors that belong to other controllers on the board are listed as
not reachable; only the BMC's own are read. A BMC that is reached only through
SSIF, BT or memory-mapped KCS is not found yet; `docs/deferred.md` lists what
waits.

## What to do with a result

| ID | What it says | What to do |
| --- | --- | --- |
| HW-101 | The memory controller corrected errors | Replace the memory module if the count keeps rising |
| HW-102 | The memory gave wrong data | Back up and replace the module |
| HW-103 | The memory test read back a wrong value | Do not trust the machine's data; confirm with *Test the memory* |
| HW-104 | The memory test at the start did not finish | Ask for it again; if the machine stops while it runs, test one module at a time |
| HW-105 | The next start is taken already, so no memory test was asked for it | Finish or drop what holds the next start, then ask again |
| HW-111 | A disk says it is failing | Back up now, and replace the disk |
| HW-112 | A disk's self-test failed | Back up now, and replace the disk |
| HW-113 | Sectors that cannot be read | Back up now, and replace the disk |
| HW-114 | Reads were very slow, or failed and worked again | Check the cable and the port |
| HW-115 | Counts that come before a failure rose | Make sure it is backed up; plan to replace it |
| HW-121 | The kernel's log holds corrected machine-check errors | Check the cooling and settings |
| HW-122 | A processor gave a wrong answer under load | Undo an overclock; check power and cooling |
| HW-123 | A processor got too hot under load | Check the fans, vents and cooler |
| HW-131 | A temperature at rest is over its limit | Check the fans, vents and cooler |
| HW-132 | A fan stopped or is too slow | Check it is plugged in, and replace it |
| HW-141 | A battery holds under 80% of what it held new | Replace the battery |
| HW-142 | A UPS says its battery should be replaced | Replace the UPS's battery |
| HW-152 | A network link is at half duplex | Check the cable and the switch port |
| HW-153 | A card counted receive errors during the check | Replace the cable; try another port |
| HW-161 | An error was not corrected, or the firmware recorded one from before this start | Back up; find the part with `hardware errors`; replace it if it reports again |
| HW-162 | A memory device corrected many errors in a day | Test the memory; replace the module if it keeps on |
| HW-163 | A PCIe device stopped after a fatal error | Restart; reseat the card and try another slot if it fails again |
| HW-171 | A RAID volume is degraded or offline | Replace the failed disk now |
| HW-172 | A disk behind a RAID controller has failed | Replace it in its bay |
| HW-173 | A disk behind a RAID controller is predicted to fail | Back up, and replace it before it fails |
| HW-174 | A RAID controller's battery failed, is gone or is worn | Replace the battery |
| HW-175 | A RAID controller reports a fault | Back up, restart, and contact its maker if it comes back |
| HW-181 | A person saw dots on a screen that stay dark or lit | Ask the screen's maker about its warranty |
| HW-182 | A person saw lines or bands on a screen | Reseat or replace the cable; try another port |
| HW-183 | A person saw uneven color or brightness | Reset the screen's own picture settings |
| HW-184 | A person saw a picture cut off at an edge | Turn off overscan in the screen's own menu |
| HW-185 | The panel did not get darker and brighter when the backlight was set | Try the other backlight, `backlight=video` or `backlight=native` |
| HW-191 | A processor has no memory of its own | Move some modules to its slots |
| HW-192 | A processor has empty memory channels | Add modules to them when you next open the case |
| HW-193 | The memory is spread unevenly | Fill both processors alike |
| HW-201 | The BMC does not answer | Check metricsd, then restart the BMC |
| HW-202 | The BMC's event log is nearly full | Read it, then clear it |
| HW-203 | A BMC account has the factory password | Give it a password of its own |
| HW-211 | A power supply failed or has no power | Check the cord, then replace the supply |
| HW-212 | The power supplies are not redundant | Check that each supply is in and has power |

Most of these say the same first thing: **back up what is on the disk, now**.
A disk that is failing may be readable today and not tomorrow, and a
check that reads it is no help to the files on it. The `diskhealth`
service watches the disks' own counts all the time and raises an alert
when they rise ("Metrics and early warnings" and "Alerts" say more); the
check is what to run when that alert comes, or to look before it does.

## Sharing a hardware profile

Which drivers are written next depends on which parts people's machines
have. An administrator can tell the Dukovo developers about one machine:

```sh
hardware share
```

This shows everything that would be sent, in the pager: the parts by
number, what was left out, what is never sent, and then the exact text.
Nothing is sent until you press **S**. **L** leaves a part out or puts it
back, **P** marks a device as having problems, **W** writes the text to a
file instead, and **Q** quits. `hardware share list` shows what you sent,
and `hardware share delete` with its ID takes it back. The web console's
Hardware page does the same. What a profile holds, and what it never
holds, is in "Privacy and security reporting" ([What you send when you
share a hardware
profile](privacy.md#what-you-send-when-you-share-a-hardware-profile)); the
reference is hardware(8).

## When it does not work

| What you see | What to do |
| --- | --- |
| `hardware check needs an administrator` | Run it as `elevate hardware check` |
| `no check has run yet` from `hardware last` | Run `elevate hardware check` first |
| `only an administrator shares this machine's hardware profile` | Ask an administrator of the machine to run `hardware share` |
| `hardware share` says RPT-106 or RPT-107 | The reports server takes no profiles, or `report.toml` keeps them on the machine; the page of the ID says what to do |
| A line says `skipped` and why | It is not a fault: the machine has no such part, or the part keeps no record, or a self-test was already running; the line says which |
| Every check says `skipped` and the status is 3 | Nothing could be checked: the lines say why |
| It says `no area named` or `no disk named` | The areas are memory, disks, cpu, sensors, battery, network, errors, raid, screens, bmc, power and population; `--disk` takes a name from `lsblk` |
| The screens' line says `skipped` and to start a desktop | The pictures show in a desktop: run `desktop`, and the check in its terminal |
| The check ends at once with `not run: a full check was not confirmed` | A full check asks; answer `y`, or give `--yes` |
| A disk's self-test line says it was aborted or interrupted | A reset or another program stopped it: run the check again |
| The disk scan takes long | A disk with bad sectors does, since each failed read is tried again several times; Ctrl-C stops it |
