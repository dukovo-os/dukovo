<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Updates, snapshots, backups and recovery

This chapter describes how Dukovo updates its system, and what happens
when an update goes wrong. The full references are sysupdate(8),
updates.toml(5), health.toml(5), spark(8) and dukovo-boot(7); ADRs 0450
to 0459 and 0466 record the design.

An update never leaves the machine unable to start, never touches your
files, and never installs or restarts without your say. A new version is
built beside the running one, tried at a restart you choose, and kept
only if it proves itself; anything short of that brings the version you
had back, by itself.

## Two slots

An installed Dukovo keeps its whole system, everything under `/system`
except the settings and the state, in a slot: a read-only Btrfs
subvolume, `@system.a` or `@system.b`. One slot runs. The other holds
the version before, or an update waiting for a restart. Each slot holds
its own kernel, startup archive and boot menu, so a slot changes all at
once.

`sysupdate status` shows where things stand:

```
$ elevate sysupdate status
Running:  slot A, Dukovo 0.15.0
Slot A:   Dukovo 0.15.0, the default
Slot B:   Dukovo 0.14.1, the previous version
Next start: slot A
Last health check: passed, 2026-11-11 09:14: slot A (Dukovo 0.15.0)
Slot state: on nvme0n1p1 (generation 1)
```

## One command for every update

`update` says what waits for the system, its firmware set and your apps,
in one place, and `elevate update apply` takes it all: the system update
is staged into the spare slot to start at the next restart you choose,
and the apps are updated. Without a system update, `update apply` stages
a new firmware set in its place.

```
$ update
System:
sysupdate: the stable channel offers Dukovo 0.15.2; this system runs Dukovo 0.15.0

Firmware:
update: this system runs firmware 2026.3.1, the newest offered

Apps:
0 to update, 4 up to date
```

`update undo system` goes back to the version before, and `update undo`
with an app's ID goes back on that app alone. `update hold system`
skips the version offered now; a newer one comes as usual, and `update
unhold system` lifts the hold. Keep a hold short: a held version gets
no security fixes. `update hold system --why "Waiting for the nginx fix"`
keeps a reason with the hold, one line of up to 200 characters, which
`update settings` and `update check` show to everyone who can sign in, so it
is not for what should stay private; `update unhold` lifts the reason with the
hold, and an app's reason is the note of its hold in `bundle history`.
`update history` lists each update by the start that first ran it, and
whether that start was good.

`update later system --for 7d` puts the reminder of an update off for a week,
`--for 1d` for a day and `--off` brings it back now. The update is not held,
and `update apply` takes it when asked; nothing tells of it meanwhile, and a
newer release ends the reminder. An update that fixes a security advisory, or
whose advisories could not all be read, is never put off
([UPD-107](../../errors/UPD-107.md)).

Each slot's startup files are also written to the EFI system partition,
where Dukovo's boot manager reads them. If a partition has too little
room, the update is not staged and nothing is changed (UPD-110): the line
says how much room there is and how much the files need.

Once a day, and ten minutes after each start, the *updated* service
checks for you. By default it only tells you, at the console, that an
update is ready: nothing is installed and the computer never restarts
on its own. In `/system/settings/sysupdate/updates.toml` you choose
otherwise: `check = "download"` fetches the system update ahead of
time, `apps = "auto"` keeps the apps current by itself, and `check =
"off"` stops the checks. A server nobody watches can take
`unattended = true`, which stages each update by itself, and
`restart = "04:00"`, which restarts into it at that time. The two slots
make that safe: an update that fails its health check is gone at the
next start. On a metered connection, such as a phone's hotspot, the
checks find updates and wait to download them (see [Metered
connections](#metered-connections)). updates.toml(5) and update(8) have
the details.

## From the web console

The web console's **Updates** page shows what each part of the machine can be
updated to and stages the system's update, restarts to finish it, goes back to
the version before, holds a version back, asking why, and sets how the machine
updates and what it checks after an update; see
[Updates](web-console.md#updates) in the chapter on the console, which says what
each button runs. **Later** puts the reminder of an update off for a day or a
week, as `update later` does, and is not offered for an update that fixes a
security advisory. **Tonight** asks that an app's update is installed in the
night's window, and **Install tonight** asks it for every app that waits, as
`bundle update --for-everyone --tonight` does. A restart that
finishes an update shows a banner on every page while the machine is away, and
an update that was taken back says so and says what happened (see [The update
was taken back](web-console.md#the-update-was-taken-back)). The apps, each
with its own update, hold, going back and removal, are on the **Apps** page
([Apps](web-console.md#apps)).

## Security advisories

When a flaw in Dukovo or in an app of its catalog is fixed, the project
publishes a security advisory for it: a Dukovo Security Advisory, DKSA,
with its severity (critical, high, medium or low), which releases have the
flaw, which release has the fix and what to do. The update server signs
each advisory as it signs a release, and `update advisories` says which of
them apply to your computer:

```
$ update advisories
update: Dukovo: DKSA-2026-0007, high: A local user can read another user's files (CVE-2026-12345)
update:   Dukovo 0.15.2 has the fix and is offered: `update apply` stages it
update:   Update to Dukovo 0.15.2 with `update apply`, then restart.
```

It matches the advisories here, against the release the system runs and
the apps installed, so nothing about your computer is sent. For each one
it says how the fix stands: staged in the spare slot, so that a restart
finishes it; offered, which `elevate update apply` stages; waiting for your
computer's wave or held back by a hold; or not offered yet. It also lists
the flaws that the apps' catalogs know in the versions you run. The
command ends with status 1 when something applies and 0 when nothing does,
so a script can ask it; `update advisories --json` says the same as JSON.
`update check` has a Security part with a line for each advisory that
applies to the system, and the *updated* service tells you at the console
when a critical or high one does and its fix is not staged yet.

A critical fix reaches the stable channel within 72 hours of the day it
exists, and a high one within 7 days; medium and low fixes come with the
next monthly release. The newest stable release gets every fix, and the
one before it gets the critical and high ones until the next stable
release ships. Keep that in mind before holding the system back: a held
version gets no security fixes.

To read the advisories yourself, the support center has a page for each,
newest first, at <https://dukovo.org/support/security/index.html>, and
an RSS feed to follow in a feed reader,
<https://dukovo.org/support/security/feed.xml>. To report a flaw, see
[Privacy and security reporting](privacy.md).

## Checking for updates

Updates come from Dukovo's update server, through a channel: **stable**,
the default, the releases most people run; **beta**, each release two
weeks before it is stable; or **nightly**, a build of every change, for
testing, which the update server does not offer yet. `sysupdate check`
says what the channel offers, and how much your system would fetch:

```
$ elevate sysupdate check
sysupdate: the stable channel offers Dukovo 0.15.2; this system runs Dukovo 0.15.0
sysupdate: Dukovo 0.15.2 needs 37 files this system lacks, 18.4 MiB; sysupdate stage fetches and stages it
```

Only the files your system lacks are fetched: a file it already holds,
in the same place or another, is never downloaded again. `sysupdate
download` fetches them ahead of time, and `sysupdate stage` fetches any
that are left. A download cut short goes on from where it stopped.
Every file is checked against the release's signed list as it lands,
and everything the server says is checked against the keys your system
trusts, so a server, a mirror or anyone between can delay an update but
never change one, or offer an older version as new.

The daily check also fetches the file of signatures that `troubleshoot`
goes by, which the server signs as it signs a release, and keeps it when
it is newer than the one in use; one that does not read is refused, and
the log says so once. So the causes `troubleshoot` knows improve between
releases, without a system update.

To follow another channel, `elevate sysupdate channel beta`. A system
never goes back to an older version through a channel: after moving
from beta to stable, it waits until stable passes the version it runs.
A machine that missed many updates may be told that a release comes
first, a bridge; it takes the bridge, then the newer release at its next
update. updates.toml(5) sets the channel and the server, for a mirror.

A new release reaches machines in waves: the project's own canary
machines take it on its first day, and the rest over the following
week, a few at first and then everyone, each machine by a number it
draws and keeps to itself. If something goes wrong, the project pauses
the waves, as does a canary that reports a failure or goes quiet (ADR
0533), and the machines not reached yet wait. Until your machine's
wave opens, `sysupdate check` says on which day it does; `elevate
sysupdate stage --version 0.15.2` takes the release at once. A release
the project withdraws is never staged, and `sysupdate check` says why;
one staged before the withdrawal is unstaged at the next daily check,
and the console tells you so. A machine can be a canary too, for an update
server of its own ([Run a canary](#run-a-canary)).

An app from a catalog goes out in waves of its own, on the same
schedule and by the same number, and `update` lists one waiting for its
wave in its Apps part, with the day it opens; `bundle update` and
`apps = "auto"` leave it until then, unless it ends a known flaw of the
version you run ([Bundles and permissions](bundles.md#updates)). A
canary takes each on its first day.

For a machine with no network, an update file holds a whole release,
`dukovo-0.15.2.update`. Copy it to a USB stick, then:

```
$ elevate sysupdate stage /volumes/UPDATES/dukovo-0.15.2.update
```

The file is checked where it lies, every signature and every file, and
staged as below.

## Metered connections

A connection that costs by the byte, a phone's hotspot or a mobile
plan, should not take a release of tens of megabytes unasked. netd(8)
knows which connection is metered: a card's `metered = yes` in
`/system/settings/network` (network(5)) says so, and so does the DHCP
server that gave the card its address, when it says so as an Android
phone's hotspot does. `metered = no` says it is not, whatever the server
says. netd writes the answer for the card that carries the default
route to `/system/live/netd/metered`, and logs it when it changes:

```
netd: net0 is metered: updates wait for another connection
```

While the connection is metered, updated(8) still fetches the channel's
few small signed files, so that it knows what is on offer, but downloads
and stages nothing, whatever `check` and `apps` say, whether of the
system, its firmware or the apps. Whoever is signed in is told that an
update is ready to download, that the connection is metered and that it
waits. The next daily check on a connection that is not metered goes on
as usual, and `elevate update apply` goes ahead on any connection.

A machine whose only connection is metered, and that must stay current,
takes it as any other in `/system/settings/sysupdate/updates.toml`
(updates.toml(5)):

```
metered = "download"
```

## Run a canary

A canary is a machine that takes each release on the day its channel
offers it, before the waves reach the rest, and tells the update server
how it does each hour. While a canary is not green, the server holds the
waves of the release, and the machines not reached yet wait (ADR 0533).
The project runs canaries of its own; anyone who runs an update server
can enrol some, as the first machines to try each release.

A canary reports to the host that `server` names in updates.toml(5), so
it follows the update server itself, not a mirror of it. Three steps
make one:

1. **Enrol the machine.** On the canary, with a name of 1 to 32 of `a`
   to `z`, `0` to `9` and `-`, the first not `-`; without one, the
   host name, if that is a name:

   ```
   $ elevate sysupdate canary enrol ref-box
   sysupdate: this machine is the canary ref-box: it takes every release first and reports to the update server each hour; to list it there, run this on the maintainer's machine:
   ./ob release canary add ref-box 3b6a27bcceb6a42d62a3a8d02a6f0d73653215771de243a63ac048a18b59da29
   ```

   This makes the machine's key, `/system/settings/sysupdate/canary.key`,
   readable by root alone, and writes `canary = true` and
   `canary_name = "ref-box"` in updates.toml(5). Run again, it prints the
   same two lines and changes nothing.

2. **List it on the update server.** The last line, run on the
   maintainer's machine in the checkout of the project, puts the name and
   the public half of the key on the server's list of canaries. The server
   takes a report only from a key on that list, for the name it lists.

3. **Look at what it sends.** `--dry-run` shows the report and the exact
   bytes that a report sends, and sends nothing; without it, the command
   sends a report now:

   ```
   $ elevate sysupdate canary report --dry-run
   sysupdate: the report, as the canary signs it, laid out to read:
   {
     "type": "dukovo-canary-report",
     "version": 1,
     "canary": "ref-box",
     "time": 1794700000,
     "running": "0.16.0",
     "channel": "stable",
     "health": {
       "passed": true,
       "time": 1794690000
     },
     "check": {
       "failures": 0,
       "warnings": 2
     }
   }
   sysupdate: --dry-run sends nothing. The next line is the exact bytes that a report sends to https://updates.dukovo.org/canary/v1/report, as the body of a POST:
   {"report":"{\"type\":\"dukovo-canary-report\",...}","key":"...","signature":"..."}
   ```

The Spark job `dukovo-canary-report` sends the report each hour, a little
after the hour begins so that canaries do not all report at once, and
updated(8) starts it once after its first check since the start, so that
a restart into a new release is reported soon. A canary's updated checks
for updates each hour in place of once a day. On a machine that is not a
canary the job prints one line, that it is not a canary, and ends. A report
that the update server does not take is a failed run of the job, with the
server's words in `elevate log dukovo-canary-report`; the next hour's
report makes it good.

The report says:

| Field | What it says | The canary is not green when |
| --- | --- | --- |
| `running`, `staged`, `channel` | The release the machine runs, the release staged for its next start, if there is one, and the channel it follows | The channel has offered a newer release for more than 6 hours and the canary still runs the old one |
| `health` | The health check's last result: whether it passed, when it ran and what it said | It failed |
| `fell_back` | When the last update was tried and never proved itself: the release it `tried` and the one it went `back_to` | It is there |
| `check` | What `dukovo-check` finds when run now: how many `failures` and `warnings`, and up to 32 `failed` checks, each as `area: check: detail` | A check failed, or the checks could not run, so that `check` is missing |
| `services_failed` | Up to 32 services that Spark gave up on or finds not running as asked, as `service list --failed` says them | There is one other than `dukovo-check`, which `check` covers |
| `time` | When the report was made | The last report is more than 2 hours old |

Each text in a report is on one line of at most 512 characters, and a
report is at most 16 KiB. A canary with no report at all is not green.

`./ob release canaries` on the maintainer's machine lists each canary
with its color, the reasons it is not green, the time of its last
report, the release it runs and its override. `./ob release canary NAME
red REASON` and `green REASON` hold or free the waves by hand, and `auto`
goes back to the rule above. To retire a canary, take `canary` out of
updates.toml(5) on the machine, and run `./ob release canary remove
NAME` on the server; a canary that is only switched off falls silent,
and a silent canary holds the waves.

## Staging an update

`sysupdate stage` builds a release into the spare slot while the system
runs. It starts from a snapshot of the running slot, so unchanged files
cost no space, writes only the files that changed, reads every file
back against the release's signed list, and seals the slot read-only.
It also snapshots the settings and the state. Until its very last step,
a power cut leaves the machine exactly as it was.

```
$ elevate sysupdate stage /volumes/UPDATES/dukovo-0.15.1
sysupdate: checking the release against the root this system trusts
sysupdate: building slot B from slot A and the release's changes
sysupdate: wrote 41 changed files; reading the slot back against the signed list
sysupdate: snapshotting the settings and the state, for a fallback
sysupdate: staged Dukovo 0.15.1 in slot B: it starts at the next restart, with 3 tries to prove itself, and Dukovo 0.15.0 starts again if it does not
```

Nothing else happens until you restart. To change your mind first,
`elevate sysupdate unstage`.

On an [encrypted disk](encrypting.md) that the TPM opens, the stage also
tells the TPM of the new slot, so that the restart asks nothing; if it
cannot, it says so, and that start asks for the passphrase.

A release must be signed by the root your system trusts and newer than
the version that runs. `sysupdate stage` with no folder or file stages
what the channel offers; it also takes a repository folder, as `ob
release` makes one, or an update file.

On a computer that starts with Secure Boot on and holds your own keys
without Dukovo's certificate, the stage does not offer the slot until you
sign what it wrote with `secureboot sign` ([Secure Boot](secure-boot.md#updates-with-your-own-keys)).

## Trying and proving

At the restart, the boot loader starts the update as a try, and counts
the try before it starts it, so a hang, a panic or a power cut each
spend one of its three tries. Then the health check watches the
essential services: logging, sign-in, the consoles, the network and SSH.
When they have all run for two minutes with no restart, a person could
sign in, and any checks you require pass, the update proves itself. It becomes the default, and
the version before stays in the other slot as the previous version.

You can ask more of an update in `/system/settings/sysupdate/health.toml`,
such as your web site answering:

```toml
[[check]]
name = "web site"
command = ["curl", "-fsS", "http://localhost/"]
required = true
```

health.toml(5) describes every setting.

## Your settings after an update

A new version may need something new of the settings, such as one more
right for a service of its own. At its first start it brings
`/system/settings` up to date:

- A setting you never edited becomes the new version's.
- A service file you edited keeps what you changed, and takes the rest from
  the new version. If you took a right away from a service, it stays away.
- Any other setting you edited stays as it is.

The sign-in screen then names each file you had edited. Beside it,
`NAME.before` is what it was before the update and `NAME.default` is what
the new version ships, so you can compare them:

```
$ cd /system/settings/spark/services
$ diff authd.toml.before authd.toml
```

If the update falls back, or you go back later, the settings go back with
it.

## When an update fails

An update falls back to the version you had when:

- an essential service keeps restarting, or stops after a failure;
- the essential services are not all running within ten minutes;
- nobody could sign in, which the system tries by itself at each start,
  without anyone's password;
- a required check fails;
- or it runs out of tries: a kernel that panics restarts by itself after
  10 seconds, and a system that hangs is restarted by the hardware
  watchdog, where the machine has one.

The version before then starts with no keypress, and before any service
starts it puts back the settings from before the update. The settings
the failed update had are kept in `@snapshots/update/settings-failed`,
for a look at what went wrong, and the log says why it failed:

```
$ elevate log sysupdate
sysupdate: slot B (Dukovo 0.15.1) failed its health check: logd has restarted 3 times (BOOT-102)
sysupdate: the update gives up its tries; restarting into slot A (Dukovo 0.15.0) (UPD-101)
```

Each failure ends with an error ID, such as `BOOT-102`; the support
center has a page for each, saying what it means and what to do.

Every start of the computer is recorded: what it ran and how it ended.
`changes` says what changed since the last good start, and `changes
--failed` what the newest failed start changed, with when each new
thing was installed and when a start first used it:

```
$ changes --failed
Start 42 on 2026-11-11 21:04, Dukovo 0.15.1, slot B: failed: logd has restarted 3 times (BOOT-102)
From the last good start, 41 on 2026-11-11 08:02, Dukovo 0.15.0, to start 42:
  Dukovo: 0.15.0 to 0.15.1; installed 2026-11-11 20:58; first used 2026-11-11 21:04 (start 42)
```

A change installed days before it was first used points at the restart
that brought it in. `changes --list` lists the starts kept.

You do not have to look for a failure: the next sign-in says it, at the
screen and on the serial port, until the next start. It names the start
that failed and why, what Dukovo did about it, what changed, the likely
cause when `troubleshoot` knows it, and the support page of its error ID.
The first line also shows at the bottom of the screen until you press a
key. `troubleshoot` says the likely cause and what to do about it, with
nothing sent anywhere, and `startup` says why starting took as long as
it did (see [Logs, monitoring and
troubleshooting](logs.md#when-a-start-failed)).

## Troubleshooting at start

When the computer starts, the start menu stays hidden for a second;
press Esc or F4 then, or hold Shift as the computer starts, to show it.
It shows by itself after a start that did not finish. On a UEFI computer
Dukovo's own boot manager draws it: the mark and the name on deep navy,
in the same look as the screen that follows it, with only the chosen
entry in a blue box. On a serial terminal it is plain text. On a computer
with a BIOS, GRUB draws it in the same colors, in the console's font.
The arrow keys, Home and End choose an entry and Enter starts it; the
number keys start the entry of that number; and **E** shows the words
that start it, for this start only, and starts it with the changes you
make, saving nothing (it says so when Secure Boot is on, which refuses the
change; [Secure Boot](secure-boot.md)). Its **Troubleshooting** menu, which the right arrow opens and
Esc or the left arrow leaves, starts Dukovo once in another way, changing
no setting:

- **Start with all of the kernel's messages**, in place of the startup
  screen, to see where a start stops.
- **Start only the essentials**: only Dukovo's own services start, none
  an app or you added. `elevate service NAME start` starts one by hand.
- **Start without the desktop (text consoles only)**: a desktop you set
  to start when you sign in is not started, and you are at your
  console's prompt. `desktop` starts it by hand. See
  [The desktop](desktop.md).
- **Start with the previous firmware**, when the version before this one
  names another firmware set: its CPU microcode in place of the new.
- **Start the previous version**.
- **Test the memory (memtest86+)**: tests every byte of the memory
  before Dukovo starts, as the memory test on the install stick does. It
  runs pass after pass until you press Esc, which restarts the computer,
  or turn it off. When the menu shows on a serial port COM1 to COM4, the
  test shows there too. `hardware check` tests memory while the system
  runs, and says where to look for more; see
  [Checking the hardware](hardware-check.md).

After a start that did not finish, a UEFI computer shows **Dukovo did not
finish starting last time** (or **the last 2 times**) in place of the
menu, says **Nothing has been changed. Pick what to try:** and offers
**Start normally**, which starts by itself when you do nothing,
**Go back to the previous version** when there is one, **Start only the
essentials**, **Rescue: repair, restore or reinstall** and **More
choices**, which shows the whole menu. When an update has used up its
tries, the screen says instead that Start normally goes back to the
version, or for a firmware update the firmware, before it. If a start
cannot begin at all, a
file the update left is missing or damaged, say, the screen says
**could not start**, tells why, and ten seconds later starts the other
version if it is whole, or shows the menu with Rescue chosen. It never
waits for a key, so a computer nobody is at starts something. A BIOS
computer's menu shows the whole menu after such a start instead, and
stops at GRUB's message when a start fails.

After three starts in a row that do not finish, **Rescue** starts by
itself. Once you sign in, it says why it may have started and what
changed, and offers its repairs. When those starts reached their
services, Rescue says so, and the start with only the essentials is the
one to try; when none did, they stopped in the kernel or mounting the
root, and the start with all of the kernel's messages shows where.

### Finding the change that broke a start

When a start fails and several things changed since the last good one,
say an update, a boot option and two apps, `changes --failed` lists them
all but cannot say which one did it. The failed start's notice offers a
way to find out:

```
To find which change did it: `elevate changes bisect`, up to 2 restarts.
```

`elevate changes bisect` shows what it can try and asks before it does
anything:

```
$ elevate changes bisect
Start 42 failed its health check: sshd has restarted 3 times
From the last good start, 40, these changes can each be left out for one start:
  1. the system: Dukovo 0.15.2 to Dukovo 0.15.3
  2. the boot options: `quiet` to `quiet nowatchdog`
  3. app org.nginx.nginx: new, 1.30.6; installed 2026-11-12 14:03
  4. app org.python.python: 3.14.0 to 3.14.1; installed 2026-11-12 14:05
Finding which one takes up to 2 restarts. The machine restarts by itself for each try, ...
Restart for the first try now? [y/N]
```

Each **try** is one start of the computer with some of the changes left
out: the other version of the system, the old boot options, or an app's
services not started. The computer restarts by itself for each try, a
minute after the one before has shown how it went, and halves what is
left: with four changes, two tries are enough. A try never changes the
version, the settings or an app's data, and the start menu takes it
only once, so a hang, a panic or a power cut during a try costs only
that try; the next start is the usual one, and the search tries again.
To stop it between tries, run `elevate changes bisect --stop`, and
`changes bisect --status` shows each try and what it found.

At the end it says which change broke the start, and how to undo it:

```
The start fails with org.nginx.nginx 1.30.6, installed 2026-11-12 14:03, and starts without it.
To remove it: `elevate bundle remove org.nginx.nginx --for-everyone`.
```

It changes nothing itself. The computer is left running the last try,
and starts as before at the next restart, until you take the fix. The
result is shown at the next sign-in. When the search can only say that
every other change was cleared, it says the change was found **by
elimination**, and `elevate changes bisect --confirm` makes sure with one
more restart that leaves out only that change. `changes --list` marks
the tries.

It can try apart the version, the boot options and apps with services
that are installed for everyone. It says what it cannot: a network card,
a disk, an app that is gone, or a version built again since the good
start. Two changes that break a start only together are not found, and
it says so. It does not begin while an update is being tried, or when no
start has failed since a good one.

Rescue's **Find the change that broke the start** says which starts to
look between and what to run, but cannot run the search itself: each try
is a start of the installed system, which judges it with its own health
check. Start Dukovo normally, and run `elevate changes bisect` once it is
up, even with a service failing.

### Repair startup

If no Dukovo menu shows at all, because the boot manager (or GRUB, on a
computer with a BIOS) or its files are gone from the EFI system partition
or the firmware lost its boot entry, start the install stick and choose
**Repair startup of an installed Dukovo**, or press R at its menu. It
finds Dukovo on your disks and puts back what starts it: on a UEFI
computer the boot manager, the startup files of each version, the start
settings and the firmware's boot entry, and on a BIOS computer GRUB and
its menu. It keeps which version starts. Nothing else on the disk
changes. Pull the stick when it says so, and press Enter to restart.

If the EFI system partition, the small partition the boot manager and the
menu are on, cannot be read at all, as when something overwrote its start,
Repair startup says so and asks before it does more. Making the partition again
erases it, including the startup files of Windows or another system that
share it, so it waits for you to type the name of the disk, such as
`sda`, and press Enter. Pressing Enter alone, or typing anything else,
leaves the partition as it is. Once you have typed the name, it makes
the partition again as FAT32, puts the boot manager (or GRUB), the start
menu and Rescue's files from the stick on it, and your system, files and settings, which
are on another partition, are as they were.

If it finds no Dukovo, a setting of the computer's firmware may hide the
disks: when the disk controller is set to RAID, or to IDE, only Windows
sees them. Repair startup says so when it finds that, and the setting to
change, usually called SATA Mode, SATA Operation or Storage
Configuration, to AHCI. It also says when Secure Boot is on, which a
firmware that does not hold Dukovo's certificate answers by refusing the
startup files, and which the firmware's settings turn off ([Secure
Boot](secure-boot.md)); the chapter on supported hardware lists the
firmware settings of the computers Dukovo has been tried on.

## Checking the system's files

Once a week the updater reads every file of the running system back
against the release's signed list, and tells you if one differs. To
check now:

```
elevate sysupdate verify
```

It says what differs, if anything. A disk that is failing is the usual
cause: Rescue's reinstall puts the release's files back, and the
`scrub` command checks the whole disk.

## Going back later

If you find a problem days later, `elevate sysupdate rollback` makes the
previous version the default from the next restart on. Your settings
stay as they are: each release writes only what the release before it
can read, so nothing you changed since the update is lost.

That rule covers one step. When the update skipped a release, the
version you go back to may not read the settings as the newer one wrote
them, so the rollback stops and asks you to choose:

- `elevate sysupdate rollback --settings-from-before` puts back the
  settings as they were before the update. What you changed since is
  kept in `/volumes/<disk>/@snapshots/update/settings-failed`, so you
  can copy back what you need.
- `elevate sysupdate rollback --keep-settings` keeps them as they are.

You can also ask for the settings from before the update when the
rollback does not stop, for example when the update changed a setting
in a way you do not want.

## Firmware

Closed firmware, such as your processor's microcode, is not part of the
system: it comes in an optional firmware package, as signed firmware
sets. You take the package by staging a set:

```
elevate sysupdate firmware stage
```

That stages the set your channel offers; `sysupdate firmware` shows the
set each slot uses, its files and their licenses. A new set is tried
the way an update is: it starts at the next restart, with three tries,
and if the health check finds its microcode damaged or refused, or a
network card or disk partition missing that the last good start had,
the computer goes back to the set before it by itself, and the boot menu
says the firmware update failed. A system update never changes your
firmware; `elevate sysupdate firmware remove` stages a slot without any.

## The boot menu

The boot menu stays hidden unless you hold Shift as the computer starts,
or the last start did not get as far as the health check seeing it
through; then it shows for 10 seconds and starts Dukovo by itself.
Besides the version that starts, it offers the previous version, which
starts once without becoming the default, and, while an update is being
tried, the version without the update. On a computer that has Windows it
offers **Windows Boot Manager** too and always shows, for at least five
seconds, remembering which you chose last; where the firmware has a menu
of its own settings, it offers **UEFI firmware settings**. Its last entry,
Rescue, is the next section.

Started once in this way, the previous version runs with the settings of
the version that is there now, since nothing is put back for one start.
You can sign in and work, but a service that is new in the later version,
or needs more than the previous one gives, does not run: with
1.0.0-alpha.1 these are `inputd` and `tune-battery`. To stay on the
previous version, use `elevate sysupdate rollback`, which puts its own
service files back.

On a UEFI computer the menu is Dukovo's boot manager's (see [Moving to the
boot manager](#moving-to-the-boot-manager) for a computer that has not
yet moved), and the same menu starts a restart that asks for one start of
something else: `reboot --into previous`, `rescue`, `windows` or
`firmware` restarts once into that and starts as usual after it. On a BIOS
computer GRUB shows the menu, and `--into previous`, `rescue` and
`windows`, which are the boot manager's, are refused there, as on a UEFI
computer that GRUB still starts.

## Moving to the boot manager

A computer installed with a version from before the boot manager, such as
1.0.0-alpha.1, starts through GRUB. A UEFI computer installed since starts
through Dukovo's own boot manager, which draws the menu in Dukovo's look,
falls back to the other version when a start cannot begin, and is the
program later releases sign. A computer moves by itself, in the
background, once its updates allow it: you do nothing, and nothing about
how it starts changes while it moves. A computer with a BIOS keeps GRUB.

The move waits until both versions the computer holds have the files the
boot manager starts from, so a computer that updates to the first
version with the boot manager keeps GRUB until its next update has
proved itself. Then, at a start that
the health check sees through:

1. The computer writes the files the boot manager needs, on every EFI
   system partition, and reads each back: the startup files of both
   versions, the start settings and the boot manager itself. GRUB is
   still what starts the computer.
2. It asks the firmware to start the boot manager once, at the next
   start, through the firmware's *BootNext*. Any start after that goes
   where it always went.
3. If the boot manager started that start and the health check sees it
   through, the boot manager becomes the first entry in the firmware's
   order and takes GRUB's place at the file the firmware starts a disk by.
4. If GRUB started that start instead, the firmware did not start the boot
   manager: the move gives up, GRUB goes on starting the computer, and a
   newer release of the boot manager tries again.

A computer whose firmware cannot be written to, as some virtual machines
and cloud images, takes step 3 at once, after step 1.

`boot-setup status` says where a computer is. It says what started this
computer, where the move stands, the firmware's entries that start the
boot manager, and, for each EFI system partition, whether the boot manager
files are those of the running release and which version each folder of
startup files holds:

```
$ boot-setup status
Started by: Dukovo's boot manager
Move from GRUB: done, with the boot manager of Dukovo 1.2.0
Firmware entry: Boot0003 Dukovo: HD(1,GPT,5f0c2d1e-...,0x800,0x100000)/File(\EFI\Dukovo\boot.efi)
EFI system partition sda1:
  EFI/Dukovo/boot.efi: the running release's boot manager
  EFI/BOOT/BOOTX64.EFI: the running release's boot manager
  EFI/Dukovo/a: Dukovo 1.2.0
  EFI/Dukovo/b: Dukovo 1.1.4
```

Before the move it says *Move from GRUB: not made*. After step 2 it says
the boot manager is tried once through *BootNext* and the next start
decides, and when the move gave up, *given up* and the version of the
boot manager that did not start. `log sysupdate` says what each step did.

**Repair startup** (see above) puts the boot manager, the startup files of
each version, the start settings and the firmware's entry back on a UEFI
computer, whether it has moved or not, so a disk whose boot manager is gone
starts again. If the update that stages the startup files stops with
[UPD-110](../../errors/UPD-110.md), the EFI system partition has too
little room for them.

## Rescue

Rescue is a small, whole Dukovo kept on the EFI system partition, for a
computer whose system will not start at all: both slots broken, or a
root that will not mount. It needs nothing from the root to start, and
changes nothing until you choose. It holds the newest release the system
has proved: once an update starts well, the system writes Rescue again
from it while you go on working, at the lowest disk priority, and
`sysupdate status` says which release Rescue holds (`Rescue: Dukovo
0.16.0`). A rollback leaves Rescue on the newer release.

The boot menu starts Rescue by itself when three starts in a row did not
finish, or when it finds no slot to start; you can also choose it from
the menu (hold Shift as the computer starts). Networking stays off, and
Rescue asks for one of the computer's administrators before anything
else:

```
Dukovo Rescue 0.15.0
The Dukovo root is 5f0c2d1e-..., on sda4.
Rescue needs one of this computer's administrators.
Name: alice
Password:

What would you like to do?
   0  Why the last start failed, and what changed
   1  Find the likely cause
   2  Find the change that broke the start
   3  Reinstall Dukovo, keeping settings, apps and files
   4  Put back the settings from before the last update
   5  Check the root's disk
   6  Copy the users' and shared files to another disk
   7  Check the hardware
   8  Turn networking on
   9  Check the network
  10  Open a shell (type exit to come back)
  11  Start Dukovo normally
  12  Restart
  13  Power off
```

**Find the likely cause** says what `troubleshoot` would, from what Rescue
can read, even when the root does not mount, and **Find the change that
broke the start** says how to find it, as above.
**Reinstall** builds the system again from Rescue's own copy (press
Enter), from the update server (type `server`), or from an update folder
or update file on a USB stick (type its path), every file checked
against the signed list. From the update server, Rescue turns networking
on with the system's own network settings, takes the newest release of
the channel the system follows, or the release it must update through
first, and fetches only the files the slot lacks; it turns networking
off again afterwards. Settings, apps and everyone's files are not
touched. Once it says the system is back, choose Restart. **Put back the settings** undoes
the settings of the last update, as a fallback would. **Check the disk**
looks for damage to the root's filesystem; if it finds any, copy your
files off first, with **Copy files off**, onto another disk or stick.
**Check the hardware** runs `hardware check`, which tests the memory,
the processors and the disks, and **Check the network** turns networking
on and runs `netcheck`, which says at which layer the network stops
working ([Checking the network](checking-the-network.md)); each waits
for Enter before the choices come back.
**Start Dukovo normally** clears the count of unfinished starts, for when
the cause, such as a loose cable, is fixed.

The installer puts Rescue on each disk that starts the system; it takes
about 190 MiB of the 512 MiB EFI system partition the guided layout
makes. See dukovo-rescue(8) for the details.

### SSH in Rescue

A computer with no screen, or one far away, can be repaired over SSH when
the system had it on. If the system's `sshd` service was enabled, its
accounts can be read and name an administrator, and its host key is
there, Rescue turns networking and SSH on by itself, before it asks for
anyone at the screen; otherwise nothing listens, as before, and Rescue
says why in one line:

```
The Dukovo root is 5f0c2d1e-..., on sda4.
SSH is on, as it was on this computer: its administrators can reach Rescue over it.
```

```
The Dukovo root is 5f0c2d1e-..., on sda4.
Networking is off until you turn it on, and SSH stays off: this computer had it off.
```

Rescue takes the system's own network, DNS, firewall and blocking
settings, so the computer is at the address where you reached it before,
and `sshd` has the system's host key, so `ssh` shows no warning. The
system's administrators sign in with the keys of their `authorized_keys`,
and with their passwords only if the system's `sshd_config` let passwords
in; its `AllowUsers` and `AllowGroups` apply, and root never signs in.
Addresses that keep guessing are blocked as they are on the running
system.

```
$ ssh alice@dukovo
Dukovo Rescue 0.15.0
Rescue repairs this computer's Dukovo. Files, apps and settings stay as they are
unless you choose otherwise.

The Dukovo root is 5f0c2d1e-..., on sda4.
alice signed in over SSH from 192.168.1.5.
```

What you get is Rescue's menu, as root, with no password asked again;
**Open a shell** is the shell. There is no command to run over SSH, no
`sftp` or `scp`, and no port forwarding in Rescue: to copy files off, use
the menu's **Copy files off** to another disk. Rescue changes no account
and writes nothing to the system but what you choose.

Two people at once may look around, but only one may repair: reinstalling,
putting back settings, checking the disk, copying files off, starting
normally, restarting and powering off take a lock, and a second person who
chooses one is told who holds it:

```
Rescue: alice is reinstalling Dukovo, over SSH from 192.168.1.5: wait for it to finish, then choose again
```

**Turn networking on** never starts SSH: it comes up only when Rescue
starts. A system that had SSH off stays unreachable over the network in
Rescue.

## Snapshots

A snapshot holds a folder as it was at a moment, read-only, and takes
room only for what changes after it. Dukovo makes one of `/users`,
`/shared` and `/system/settings` every day, and one in each hour in which
something in them changed. It keeps the newest of each of the last 24
hours that have one, of the last 7 days and of the last 4 weeks, and
removes the rest. On a battery below 20 percent, and on a disk with less
than 5 percent free, it makes the day's alone. They are in `/snapshots`, a
folder for each:

```text
$ ls /snapshots/users
2026-10-25-2310  2026-11-05-2310  2026-11-08-2310  2026-11-11-0910  2026-11-11-1410
2026-11-01-2310  2026-11-06-2310  2026-11-09-2310  2026-11-11-1010  2026-11-11-1510
```

A file you deleted or changed by mistake comes back with `snap
restore`, from the newest snapshot that has it, without an
administrator: your files in a snapshot are yours, and no one else can
read them there either.

```text
$ snap restore ~/notes.txt
Restored /users/alice/notes.txt from /snapshots/users/2026-11-11-0300/alice/notes.txt
```

It never writes over a file that is there: `--to` restores beside it,
and `--from` picks an older snapshot. Folders are restored the same
way. You can also open a snapshot like any folder and copy from it.

An administrator makes a snapshot before a risky change, and gives it a
name so that it is kept until deleted:

```sh
elevate snap create --name before-the-move /users
snap list /users
elevate snap delete /users before-the-move
```

`snap list /users` says why each is kept. The places, and how many hours,
days and weeks are kept, are in `/system/settings/snap.toml`, which can
also name a Btrfs disk in `/volumes`; see snap.toml(5). `elevate snap set
--hourly 48` changes how many hours are kept, and `--hourly 0` makes one
snapshot a day again. Apps never see
`/snapshots`, and nothing in a snapshot can be changed.

A deleted file keeps its room on the disk until the last snapshot that
has it is removed, up to four weeks later. To free it sooner, delete
those snapshots with `snap delete`. See snap(1) for the details.

## Copying snapshots to another disk

A snapshot can go to another Btrfs disk, whole the first time and then
only what changed, with `subvolume send` and `subvolume receive`. The
copy is a read-only snapshot on that disk, with every file's owner,
permissions, times and access lists. The stream between the two is
Linux's own format, so Linux's `btrfs receive` reads what Dukovo sends,
and Dukovo receives what Linux sends.

```sh
elevate sh -c 'subvolume send /snapshots/users/2026-11-10-0300 | subvolume receive /volumes/backup'
elevate sh -c 'subvolume send -p /snapshots/users/2026-11-10-0300 /snapshots/users/2026-11-11-0300 | subvolume receive /volumes/backup'
```

The second command sends only the changes from the snapshot before,
which the backup disk already holds. A stream can also go to a file with
`-f` and be received later, or on another machine. See subvolume(8).

## Backups

`backup` keeps encrypted copies of `/users`, `/shared`,
`/system/settings` and the apps installed for everyone, `/applications`,
on a USB disk, a NAS's share, a server reached over SSH or S3 storage
in the cloud, every day by default. The first backup of each is whole; each one after holds
only what changed. A disk of any filesystem works, FAT and exFAT
included, and a server needs only SSH and a shell: what it keeps is a
folder of files, each a send stream (as above) encrypted with age, so
whoever holds the disk or the server reads nothing but names, sizes and
times.

A backup never holds the keys of an [encrypted system
disk](encrypting.md): restoring onto an encrypted computer keeps that
computer's own, and onto a plain one leaves it plain.

```sh
elevate backup add stick /volumes/BACKUP
```

This checks that it can write there, makes the destination's key and
shows it once as the recovery key, a line that starts
`AGE-SECRET-KEY-1`. Keep it somewhere other than the computer: with it,
the backups can be read on any machine, Linux included; without it and
the computer, no one can read them. `elevate backup key stick` shows it
again.

For a server, the computer signs in with a key of its own, which `backup
ssh-key` shows: add it to the backup account's `~/.ssh/authorized_keys`
there, then add the destination with an `ssh://` address. The first
contact records the server's key, and every later one must match it.

```sh
elevate backup ssh-key
elevate backup add --every week nas ssh://backup@nas.local/srv/backups
```

The backup service backs up to each destination when it is due, and
passes over a disk that is not plugged in until it is. `backup list`
shows each destination's last backup and whether it went well, and
`elevate backup run` backs up now. The sign-in screen tells of a backup
or a check that failed, and of a destination that has gone 3 days
without a backup when it backs up daily, or 14 days when weekly, until
the next one goes well. Services that keep a database can
name commands to bring it to a state it can start again from before the
snapshots are made, in their files' `[backup]` table (service.toml(5)).

Once a month by default, a backup is followed by a check: the newest
backup of each place is restored and compared, file by file, with what
it was made from. `elevate backup verify --restore stick` runs it by
hand.

To get files back, restore a backup as a snapshot, then copy from it with
`snap restore`:

```sh
elevate backup restore --place /users stick
snap restore --from restored-2026-11-11-030012 notes.txt
```

Restoring on another computer takes the machine's folder of backups and
the recovery key. See backup(8) for both, and for restoring with Linux's
`age` and `btrfs receive`.

Each backup is tagged with a key made from the recovery key, so a backup
that someone else put on the disk or the server is refused rather than
restored.

### Shares and cloud storage

A destination can also keep its backups as a restic repository: each
file is cut into pieces by its content, and a piece any backup already
holds is stored once, so many backups, of many places, cost little more
than one. The recovery key is the repository's password, and Linux's
`restic` reads it too. Choose it with `--format restic`. A NAS's share
is mounted first and named as a folder:

```sh
elevate smb mount -o user=ann //nas/backups /volumes/nas
elevate backup add --format restic nas /volumes/nas
```

S3 storage, from Amazon or any of the services and servers that answer
the same calls (Backblaze B2, Wasabi, Cloudflare R2, MinIO, Garage),
always keeps this format. Its access key comes from the environment, as
Amazon's tools take it:

```sh
export AWS_ACCESS_KEY_ID=AKIA... AWS_SECRET_ACCESS_KEY=...
elevate backup add --append-only cloud s3://s3.eu-central-1.amazonaws.com/family-backups
```

After each round, a restic destination keeps the newest backup of each
place, one a day for a week, one a week for a month and one a month for
a year (`daily`, `weekly` and `monthly` in backup.toml(5)), and removes
the rest. With `--append-only` it never removes anything: give it an
access key that cannot delete, and even someone who takes over the
computer cannot destroy its backups. Removing old backups is then done
with a key that can, from elsewhere.

### Restoring a whole machine

When a computer is lost, or its disk dies, install Dukovo on the new one,
plug in the backup disk (or reach the server), and restore the whole
machine with the recovery key:

```sh
elevate backup restore --machine --key /volumes/BACKUP/recovery.key /volumes/BACKUP/dukovo-backup/atlas
elevate reboot
```

`backup restore --machine` brings the newest backup of `/system/settings`,
`/applications`, `/users` and `/shared` onto the disk beside what is
there, and changes nothing in use. At the restart, before any service
starts, they take the places of the new install's, which are kept in
`/snapshots/machine-restore`. The computer then has the old one's name,
accounts and passwords, settings, files and apps, and every app has the
permissions it was given, without asking again: each backup carries a
record of the apps installed and of what each person allowed them, and
of what signs each person in, their password, their sharing password,
their second steps for the web console and their keyring.
`--at` restores an older backup. The same command, run on the computer
that was backed up, takes it back to that backup; what it replaced stays
in `/snapshots/machine-restore` until `subvolume delete` removes it.

## What is on the way

A staged update that is withdrawn before its restart being unstaged by
itself; firmware for the cards that need their own; one `update`
command for the system, firmware and apps; and repairing GRUB and the
EFI system partition from an install stick. This chapter grows with each.
