<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Privacy and security reporting

This chapter is Dukovo's privacy promise, which the installer will show
too, and how to report a security problem. The reference is
dukovo-privacy(7).

## The promise

- **No telemetry.** Dukovo collects nothing about how you use it. No
  part of it sends usage figures, crashes, identifiers or anything else
  about you or your machine to us or to anyone else on its own. A crash
  is reported only when you choose to, read the whole report and send it
  ("Reporting a problem").
- **Nothing leaves the machine unless you start it,** but for what a
  network needs to work and the update checks, each listed below with
  how to turn it off. A program you run, a page you open or a file you
  share sends what you ask it to; Dukovo itself sends nothing on its
  own.
- **No account and no ads.** Dukovo needs no online account to install
  or use, and shows no ads.

Every service that sends something on its own is listed here, with
what it sends, where and how to turn it off, before it ships. If you
find Dukovo sending anything that is not listed, it is a bug: report it
as below.

## What stays on the machine

| What | Where | Kept |
| --- | --- | --- |
| The system's log and its audit log | `/system/state/log`, kept by logd | 90 days, and a year for the audit log, in at most 4 GiB or a tenth of their file system ("Logs, monitoring and troubleshooting") |
| When Dukovo went to the internet by itself: the day, the server and how often, for the time, for updates and for apps, never what was said | `/system/state/timed/went-out`, `/system/state/sysupdate/went-out` and `/system/state/went-out/apps`, which everyone can read; the makers' servers of the apps that you alone have are in a file that only you and root read. Settings shows them on its page Overview, under **See each** | 90 days |
| The crash log | Reserved memory, shown at the next boot and kept in the log | Until the log trims it |
| Crash dumps | Reserved memory until the next boot, then `/system/state/crash`, readable by root alone | The ten newest, in at most 64 MiB ("Debugging the kernel") |
| Crash records of programs: the registers and up to 64 KiB of the stack of a program that a signal ended | The kernel's memory, read from `/devices/crashes` by reportd, which only root can do; never written to a disk | Until reportd reads them, and the 8 newest at most; `crashrecords=off` on the kernel's command line makes none |
| Crashes: what crashed, when, as which user, and the functions on the stack, with a signature of them; no registers, stack bytes or environment | `/system/state/reports/crashes`, kept by reportd, in files that root alone reads | At most 100, in 8 MiB, each for 30 days or until `report forget` |
| Reports: the number the server gave, a key that asks about it, the title and the time of each sent, and the text of each that waits for the network | `/system/state/reports`, kept by reportd | A report that waits is tried for 30 days and then dropped; `report delete` forgets a sent one |
| Hardware profiles: the text of each that an administrator sent, the ID the server gave it, the day it counts from and the key that deletes it | `/system/state/reports/profiles`, kept by reportd, in files that root alone reads | Until `hardware share delete`; one that waits for the network is tried for 30 days and then dropped, but one that the server may have all the same is kept until it is deleted. An empty file that says that one was sent stays |
| Notifications | `/system/state/notifyd`, in files that only root reads; notifyd gives yours to you and root | The last 200 of each account, for 14 days or until you clear them; none on the disk after `notifications set history session` |
| The machine's history: processors, memory, disks, networks, temperatures and services | `/system/state/metrics`, kept by metricsd | A reading a minute for two weeks, and each hour's average, least and greatest for 13 months ("Metrics and early warnings") |
| Alerts | `/system/state/alerts`, kept by alertd, in files that root alone reads | The active alerts, the newest 1000 to 2000 changes, for 24 hours at most the messages not yet delivered, the key that signs notices to browsers, and the subscription of each browser that gets alerts until it is turned off ("Alerts: email, ntfy and webhooks") |
| Websites: the time, status and bytes of each request a website answers, with no address, path or agent; then each day's visits, errors and bytes, and the size of each site's folder | The requests in a file for each site in nginx's data folder, `/shared/services/org.nginx.nginx/nginx/logs/sites`, which root and nginx read; the counts in `/system/state/websites/counts.json`, kept by `website count`, which anyone can read | The requests for about two days, in two turned copies, or until the site is removed; the counts for 400 days a site, and for 30 days after a site is removed ("Websites, a file each") |
| Database copies: all that a database holds, as `pg_dump` writes it | `/shared/services/org.postgresql.postgresql/postgres/dumps`, made before each backup, in files that only the account postgres and root read; so also in each snapshot of `/shared` and each backup of it | The newest copy of each database in the folder, and the older ones in the snapshots and backups as long as those are kept; none on a machine with no backup place ("PostgreSQL") |

A crash goes nowhere by itself. Dukovo offers to report it once, at the
next sign-in, and sends nothing until you have read the whole report and
sent it ("Reporting a problem"). A kernel dump goes into a report only as
its panic report, which is what the screen showed; to add more, copy it
into the report yourself, as "Debugging the kernel" says.

## What the machine sends on its own

Only what a network needs to work, each listed here with how to turn it
off; anything else sent on its own is a bug:

| Service | What it sends, and where | How to turn it off |
| --- | --- | --- |
| netd | On each network card, a DHCP request for an address, router and DNS servers, which carries the card's hardware (MAC) address and no host name, and a renewal at half the lease's time | Give the card an address of its own, or `dhcp = no`, in network(5) |
| resolved | Only the names programs look up, to the DNS servers DHCP gave or that you name, over DNS over TLS when they take it; `localhost` and `.local` names never leave the machine | It sends nothing on its own |
| timed | A request for the time to `time.cloudflare.com`, `nts.netnod.se` or `ptbtime1.ptb.de`, over Network Time Security, every 1 to 17 minutes, and to `pool.ntp.org` over plain NTP only while none of them answers; the requests carry random numbers and the server's own cookies, nothing about the machine | Other servers, or none, in timed(5); `enabled = false` in its service file |
| netlog | The log, to a computer you name, only when you name one to debug a machine | It sends nothing by default |
| logforward | The log, to the syslog servers you name in logforward.toml(5), over TLS, TCP or UDP, from when you name each, and again to a server that missed some | It sends nothing until you name a server; take the destination out, or `enabled = false` in its service file (logforward(8)) |
| metricsd | Nothing on its own. A Prometheus server that metrics.toml(5) names gets the machine's figures when it asks | It listens nowhere by default; take `listen` out of metrics.toml(5), or `enabled = false` in its service file (metricsd(8)) |
| alertd | The title and detail of each alert, which can name a disk's model and serial number, a mount point or a service, with the machine's name and the time, to the email account and the webhook addresses you name in alerts.toml(5), over TLS only; and to the push service of the maker of each browser that you turned alerts on in, encrypted for that browser (below) | It sends nothing until you name a channel or turn alerts on in a browser; take the channel out of the file and run `service alertd reload`, turn alerts off in the browser or run `alerts push remove ID`, or `enabled = false` in its service file (alertd(8)) |
| discoverd | The machine's name and addresses, by multicast DNS on the local network only, so that `ssh name.local` works, and WS-Discovery probes that find Windows machines, printers and scanners there; nothing leaves the local network | `enabled = false` in its service file (discoverd(8)) |
| updated | Ten minutes after each start, then once a day, a read of the update channel at `updates.dukovo.org`, or the server you name, for a newer system and firmware set, and of the app catalogs; nothing about the machine | `check = "off"` in updates.toml(5), which turns off what bundled looks for too, or `enabled = false` in its service file (updated(8)) |
| dukovo-canary-report | Nothing on a machine that is not a canary. A canary, which the owner makes with `sysupdate canary enrol`, sends each hour a signed report to the update server it follows: the machine's name on the server's list, the version it runs and the one staged, its channel, its last health check, the failures and warnings of `dukovo-check`, and the services that failed; the words of a failed check can name a service, a file or a setting, and no log line, address or file content is sent | Take `canary` out of updates.toml(5), or `enabled = false` in its service file (sysupdate(8)) |
| bundled | Ten minutes after each start, then once a day, a read of each catalog that an installed app came from, at `updates.dukovo.org` for Dukovo's own, and of the feed of each app that came from none and names one, for known flaws and withdrawn versions; nothing about the machine, but a maker's server sees that somebody at your address has the app | `check = "off"` in updates.toml(5), and what you run yourself, as `bundle update`, still asks; nothing is read for an app that is removed, and updates by themselves stay off unless you turn them on with `bundle update --automatic on` (bundle(1)) |
| certd | Only for a certificate that you got from an authority with `cert get`: a request to renew it, with the machine's names on it | `cert remove` (cert(8)) |
| backup | Only where you set a backup up: your files, encrypted, to the disk or server you name | Take the destination away (backup(8)) |
| wgd | Only where you set a tunnel up: what goes through it, and what keeps it open, to the peers you name | Take the tunnel away (wgd(8)) |

### Alerts to a browser

A push notice goes from this server to the push service of your browser's
maker (for Chromium-based browsers, Google's; for Firefox, Mozilla's), which
hands it to the browser. The notice's words are encrypted on this server for
this browser alone (RFC 8291): the push service cannot read them. The push
service does see this server's IP address, when each notice is sent and how big
it is, the address it gave your browser (which it can tie to that browser), and
this server's push key, which is the same on every notice, with the project's
address as its contact, not yours. Nothing is sent until you turn push on in a
browser, and Turn off ends it. The web console's Alerts page says this under
**This browser**, before push is turned on and after (see [This
browser](web-console.md#this-browser)).

## What you send when you report a problem

A problem report is sent only by you: `report` shows every byte of it
first, and sends exactly that text and nothing else. It goes to
`reports.dukovo.org`, or the server report.toml(5) names, over TLS. It
holds your answers to three questions, facts about the machine (the
Dukovo version and channel, the maker and model, the processor, the
amount of memory, the vendor and device IDs of the PCI and USB devices
with no serial number, and the language), and what the report is about: for
a crash, the program, the signal and the functions on its stack; for a
service, its last 200 lines of log, which only an administrator may add
and which you can leave out. Before you see it, the text is cleaned: user
names, home folders, the host name, IP and MAC addresses, email
addresses, Wi-Fi network names, serial numbers and the machine's ID are
cut out and marked, in your own words too.

No registers, no bytes of the stack, no environment, no files, no account
and no cookie go with it. The server is given a hash of a key made for the
report, so that only you can ask where it stands and have it deleted. A
report for the security team is encrypted to its keys before it leaves
the machine. `report --save` writes the text to a file or hands it to a
phone, and sends nothing to a server.

The first lines of a report say where it came from: the version of Dukovo, the
kind of computer, what the report is about and how many lines its sender cut.
They hold nothing that names you, your computer or your network. You may cut any
line that the system gathered for the report, a crash's frames or a service's
log, whole or in part, and it then reads `[cut]`; you may write your own answers
again; you may not type into a line the system gathered. The web console's
Report a problem page does exactly this, and shows the report before it sends it
(see "Reporting a problem" and [Report a
problem](web-console.md#report-a-problem)). At a terminal `report` lets you
change the whole text in your editor, and what you leave is cleaned again.

`reports.dukovo.org` keeps no address of yours: it logs none, and it
limits how often one sender may send by a keyed hash of the address that
it forgets after 10 minutes. It keeps a report a year, unless you delete
it sooner with `report delete`; a deleted report is gone from every
backup within 30 days. The reference is dukovo-privacy(7).

## What you send when you share a hardware profile

A hardware profile tells the project which parts a machine has and whether
each one works, so that the drivers people need are written first. An
administrator sends one with `hardware share` or from the web console's
Hardware page, and only after reading it: the preview shows every byte, and
exactly that text is sent ([Sharing a hardware
profile](hardware-check.md#sharing-a-hardware-profile)). Nothing sends one by itself, and nothing in
Dukovo sends a second one because you sent a first.

It holds the Dukovo version, the maker and model of the machine, its board,
firmware, processor and memory, the vendor and device IDs of its PCI and USB
devices with the driver and whether each works, and the models of its disks
and monitors. dukovo-privacy(7) lists every field. It holds no name of yours or
the machine's, no address, no Wi-Fi network, no serial number, no machine ID,
nothing about where you are or what is installed, and nothing you type. If a
model name happens to have one of those in it, it is left out and the preview
says so; dukovo-privacy(7) says where this check ends. What is plugged in by USB can say something about you, so the preview
shows those devices apart. One that declares the USB class for personal health
is always left out. Many medical and assistive devices declare another class, so
leave out by hand any that you would rather not share; you can leave out every
other part too.

Nothing ties a profile to you, to the machine or to the one you sent before.
The server gives each a random ID, and your machine keeps a key that deletes
it: `hardware share delete`, or **Delete** under **Sent profiles**. The server
keeps the day a profile came, not the time and no address, for a year.
<https://dukovo.org/hardware/> shows only totals that at least 5 profiles
share, in multiples of 5. A row counts one device (with whether it works, and
under which release), one machine's model (with its kind) or one processor,
and no row joins one part of a machine with another. A profile is never published, sold or given
to anyone, and the project does not try to find out whose one is.

To take the offer away on every screen, put `profiles = false` in
report.toml(5).

## From the web console

The web console says what leaves the machine where it would leave it. The Alerts
page says what a push service sees before alerts are turned on in a browser and
after (see [Alerts and the phone](web-console.md#alerts-and-the-phone)), and the
Report a problem page says **Nothing leaves this server until you press Send,
and you see every byte first.** and shows the whole report before it sends it
(see [Report a problem](web-console.md#report-a-problem)).

## Reporting a security problem

Report a vulnerability privately, never in a public issue: open the
repository's Security tab on GitHub and choose **Report a
vulnerability**, as `SECURITY.md` in the source tree says. The
maintainers acknowledge a report within 3 working days, agree on a
disclosure date with you within 14, and release a fix and an advisory
within 90 days of the report.
