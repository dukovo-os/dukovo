<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Running services: web, databases and certificates

Servers such as a web server come from the catalog as bundles that run
services. This chapter describes how they run, then each of them. The
full references are bundle(1), service(8), service.toml(5),
manifest.json(5) and log(1).

## How a bundle's services run

A bundle that runs services installs only for everyone, so an
administrator installs it through elevate. Its install sheet names each
service, the account it runs as and when it starts:

```
$ elevate bundle install --for-everyone org.nginx.nginx
```

Each service runs as an account of its own, which the install makes, with
no password and no shell. Its data folder is that account's home,
`/shared/services/ID/ACCOUNT`, which only the account reads: its
settings and what it keeps are there, and an administrator reaches them
through elevate. A service reaches only what its manifest asks for and
the install sheet showed: its own folders, the ports it listens on, the
folders of `/shared` it names, and the network if it connects out.

Most services wait until an administrator turns them on. `service`
starts, stops and reloads them as it does the system's own:

| Task | Command |
| --- | --- |
| Start it now and at each boot | `elevate service NAME enable` |
| Stop it, and no longer start it at boot | `elevate service NAME disable` |
| Start, stop or restart it now, and watch it happen | `elevate service NAME start` (`stop`, `restart`) |
| Read its settings again | `elevate service NAME reload` |
| List every service and how it runs | `service list` |
| See what Spark knows of it, and what it may reach | `service NAME status` |
| Read its log, with Spark's lines about it | `elevate service NAME logs` |

What a service writes goes to the system's log, under its name, so
`log NAME` reads it and logtrim keeps it within the log's room (see
[Logs, monitoring and troubleshooting](logs.md)).

An update stops the services, copies their data folders, installs the
new version and starts them again; if one fails its health check, the
bundle goes back to the version before, with its data. A settings file
an administrator changed stays as it is, and the new version's file is
written beside it as `NAME.default`, to compare and take over by hand.

`elevate bundle remove --for-everyone ID` stops and removes the services
and their accounts, and keeps their data in `/shared/services/ID`;
installing the app again gives each account its old number back, so the
data is its own again. `--purge` removes the data too.

## Services that wait for each other

A service can name the services it needs, say when it is ready to be
used, and have Spark check its health. A bundle's manifest says so for
its own services, and an administrator writes it into a service file of
their own with `service_version = 2` (service.toml(5) has every key):

```toml
service_version = 2
description = "Shop"
program = "/applications/commands/shop"
requires = ["postgres"]
after = ["netd"]
give_up_after = 5

[ready]
when = "listening"
port = 8080

[health]
command = ["/system/commands/curl", "-fsS", "-o", "/dev/null", "http://localhost:8080/health"]
every = 30
```

| Key | What it does |
| --- | --- |
| `requires` | Starts those services first, and this one only once they are ready; if one stops for good, this one stops too |
| `wants` | Starts those services first, and this one once they are ready or have stopped |
| `after` | Waits for those services when they are starting too, without starting them |
| `ready.when` | `started`, `listening` (on `ready.port`), `socket` (once `ready.path` is made), `healthy` (once the check passes) or `ended` (a setup step) |
| `ready.timeout` | Seconds it has to get ready, 90 unless set; past them its start has failed |
| `health.command` | A check run as the service runs, every `health.every` seconds; `health.failures` failures in a row restart it |
| `give_up_after` | Failed starts in a row after which Spark stops trying, until `service NAME start` |

`service NAME start` starts what the service requires and wants first,
and waits until the service is ready, showing each step as Spark takes
it:

```
$ elevate service shop start
started postgres (/applications/postgresql/bin/postgres) as process 212
postgres is ready (listening on 5432) 2.1 s after its start
started shop (/applications/commands/shop) as process 220
shop is ready (listening on 8080) 0.4 s after its start
```

When one it requires cannot start, it stops and says why, with the last
line the failed program wrote:

```
$ elevate service shop start
started postgres (/applications/postgresql/bin/postgres) as process 212
postgres (process 212) exited with code 0x1
service: shop waits for postgres, which could not start: it exited with code 0x1 ("FATAL: data directory has wrong ownership"); Spark tries postgres again in 0.1 s
```

Ctrl-C stops the watching, not the start; `--no-wait` returns at once.
`service NAME status` says what it waits for, why it is not running,
what it needs and what started it:

```
$ service shop status
shop - Shop
   Active: activating (waiting for postgres)
    Needs: requires postgres; after netd
  Started: by a request
  Restart: on-failure, 0 restarts so far; gives up after 5 failed starts in a row
```

Stopping a service stops those that require it. When Spark gives up on
a service, or a service it requires stops, the reason is in `status`'s
`Why` line and in the log:

```
$ elevate service shop logs
Nov 13 10:40:12 web spark: stopping shop: it requires postgres, which Spark gave up on
```

Restarting a service leaves those that require it running: they
reconnect. Shutting down stops a service before those it needs.

The system's own services keep their start order by `order` in this
release; their files move to version 2 in the release after it.

One of them starts only when it is needed: coded(8), which gives each app
that shows code a process of its own that reads the text for its colors and
folds. `service list` shows it as `listening` until such an app opens. It
ends again a minute after the last one closed. While it is off, code has no
colors, and everything else works.

## Seeing what a service does

`service list` shows every service, its state, whether it starts at
boot and since when, and names those that are not running as asked:

```
$ service list
SERVICE   STATE                    AT BOOT  SINCE     DESCRIPTION
nginx     running                  on       10:42:03  nginx web server
postgres  failed                   on       10:43:10  PostgreSQL
shop      stopped                  on       10:43:10  Shop

Not running as asked: postgres and shop. `service postgres explain` says why.
```

`service list --failed` lists those alone, and exits 1 when there are
some, for a script or a monitoring check. A service that is off as it
is meant to be is not among them: a network driver the kernel left no
cards to drive, as on most virtual machines, or a service Rescue or
essentials leave off.

`service NAME status` says what Spark knows of a service, what its
file lets it reach, which processes it runs and its last lines in the
log:

```
$ service nginx status
nginx - nginx web server
   Active: active (running) as process 57 since 10:42:03, 2 min ago; ready in 10.4 s
    Needs: after netd, resolved
  Started: by boot
    Holds: its own view, acting for org.nginx.nginx
           reads /applications/nginx, /shared/www
           changes /system/state/org.nginx.nginx
           listens on 80 (open), 443 (open); connects out
   Limits: memory up to 256M; CPU weight 100; at most 4096 threads; 65536 open files
           disk weight 100
      Use: memory 12M, peak 14M
           threads 3 of 4096
           disk read 1.1M, written 52K; waited 0.0 s for a disk, held 0.0 s by its rates
Processes: 3 (57 nginx, 58 nginx, 59 nginx), 12.3M of memory, 1.2 s of CPU
  Restart: on-failure, 0 restarts so far

Nov 13 10:42:03 spark: started nginx (/applications/nginx/bin/nginx-service) as process 57
Nov 13 10:42:13 spark: nginx is ready (listening) 10.4 s after its start
```

`Holds` is the whole of what the service may touch beyond what every
service reads: a port marked `(open)` is one something listens on now.
`Limits` is how much it may use, and `Use` how much it has, as the next
section explains. A service stopped by hand says who stopped it and when (`Asked`), and
one that ended says the last line it wrote (`Last`).

### Why a service is not running

`service NAME explain` says why a service is in its state, in one
sentence, and what to do about it. It follows what the service waits for,
or what stopped it, to the service at the root, and says what each is
doing:

```
$ service shop explain
shop is stopped because it requires postgres, which was given up on: it failed to start 5 times in a row (the last: it exited with code 0x1) ("postgres: /shared/db: no such folder"). Fix what stops postgres (`service postgres logs` shows what it wrote), then `service shop start` starts both.
```

The service at the root, here postgres, is the one to look at; the
last words say what to do. When a signature of `troubleshoot` knows the
service at the root, its fix takes the place of the generic one, with
the error ID that has the support page, as "Make room: ... (BOOT-104,
`troubleshoot` says more)". `service NAME explain --json` gives the
sentence, the services it followed, the root and the fix as one line of
JSON, for a script. The command exits 0 for a service that is done or
runs well, and 3 for any other.

## What a service can reach

Each service sees a view of the machine, built from what its file asks
for and what every service has. Most of it is the places its file names:
`files.read`, `files.read-write` and the rest of `[permissions]` in
`service.toml(5)`. Three things the system keeps whole are asked for in
other ways, so that a service takes only what it needs.

**Its processes.** A service sees its own processes at `/processes`, and
those of the services it starts, and no one else's: not Spark, not
another service, not a person's. A service that must find another's, as
the updater finds the one that holds the update lock, notifyd and alertd
name who sent a notice or an alert, and metricsd counts each service's
use, names `/processes` in `files.read`, and `service NAME status` then says it
*sees every process*. A person's session sees every process, as on any
desktop, though another person's details stay that person's.

**Disks.** A service that manages disks asks for them as a class, since
disks come and go after it starts. `files.disks = "read"` gives it every
disk and partition at `/devices`, as they come and go, and the four
devices every service has (`null`, `zero`, `random`, `urandom`), and
nothing else: no keyboard, no screen, no kernel log. `"read-write"`
lets it write them. `files.efi-system` gives the EFI system partitions
alone. `volumed` holds the disks read-write and mounts what is plugged
in; `diskhealth` reads them; the updater holds the EFI system
partitions.

**The root's own subvolumes.** The top of the root's Btrfs holds the
system's slots, `@system.a` and `@system.b`, the snapshots, and also the
people's files: `@users`, `@shared` and `@applications`.
`files.root-subvolumes = ["@snapshots"]` gives a service that top, at
`/volumes/DISK`, with the names it asks for in it and no other. It
cannot see the others, make a new one, remove one that is not its own,
or rename a folder to one, and a file that asks for a person's names is
refused when it is read. The snapshot service holds `@snapshots`, and
the updater the slots; neither can reach a home folder.

`service NAME status` says all of it in its `Holds` lines:

```
$ service snap status
snap - Snapshots
   Active: active (running) as process 61 since 10:42:03, 2 min ago
    Holds: its own view, acting for root
           reads /users, /shared, /snapshots
           changes @snapshots at the top of the root, and nothing else there
           no network
           memory up to 32M; CPU weight 100
```

A service that holds the whole tree, as the ones that sign people in or
look after their apps still do, says `the whole tree, with Spark's
access`. When a place a service needs is missing from its view, the
service says so in the log, and the fix is to name it in its file:
`snap`, for one, logs that the place is not in its view and names
`service edit snap` as the way to add it.
## Limiting what a service uses

Every service runs in a resource domain of its own, and its file may say
how much of the machine the domain may use. The limits go in a
`[limits]` table, each one optional:

```toml
[limits]
memory = "512M"      # memory, with K, M or G; "none" is no limit
cpu_weight = 100     # a share of the CPUs when they are busy, 1 to 10000
io_weight = 100      # a share of each disk when services wait for it, 1 to 10000
io_read = "50M"      # bytes it may read from disks each second
io_write = "20M"     # bytes it may write each second
io_read_ops = 2000   # read requests each second
io_write_ops = 1000  # write requests each second
threads = 4096       # the most threads, in all its processes together
open_files = 65536   # the files each of its processes may have open
```

A service that names none has no limit on memory or on the rate of its
disk use, a weight of 100 for the CPUs and the disks, 4096 threads, and
the 1024 open files a program has in any case. The limits take effect at
the service's next start, so an edit to the file needs `service NAME
restart`, and `service check` refuses a number outside its range,
saying which line and column.

What a limit does depends on what it limits:

- Memory: a service that asks for more than its limit is refused it
  and, as nothing can be done without the memory, ended. Spark logs
  that it was *stopped at its memory limit*, and `service NAME status`
  says so, with how many charges the limit refused. It is not the
  out-of-memory policy, which acts only when the machine itself is out
  of memory.
- Threads: a program that tries to start more than the limit gets the
  error `EAGAIN` from `fork` or `pthread_create`, as it does on Linux
  with a cgroup's `pids.max`. A fork bomb in a service fills the
  service's own 4096 and no more, and everything else goes on working.
- Disk weights: while several services wait for a disk, each gets its
  share of it by weight, so one that reads 400 gets four times the bytes
  of one that reads 100. With nothing else waiting a service has the
  whole disk.
- Disk rates: a program that goes faster than its rate is held back, and
  notices only that its reads and writes take longer. The rate is for
  the service's domain across all the disks together. What the kernel
  writes back from the page cache later is not held to it.
- Open files: Spark sets both the soft and the hard limit before the
  program starts. A server that holds many connections needs more than
  1024: nginx's file names 65536.

```
$ service shop status
...
   Limits: memory up to 64M; CPU weight 100; at most 4096 threads
           disk weight 100; reads up to 50M a second
      Use: memory 64M, peak 64M; 3 charges refused; stopped at its memory limit
           threads 0 of 4096
           disk read 8.4M, written 0; waited 0.3 s for a disk, held 41.2 s by its rates
```

`Use` is counted for the service's domain since Spark made it, and stays
after the service ends, so it says what a service that was stopped had
used. `waited` is the time its requests waited for a disk's room, and
`held` the time its rates held it back. Those two say whether a service
is slow because the disk is busy or because its file says to be: see
[Performance profiles](performance.md) for the machine's own settings.

## Checking a change

`service edit NAME` opens a service's file in the editor, checks it when
the editor ends and puts it in place only once it reads. `service check`
checks the files you changed by other means, one service's or every
service's. A file that does not read is shown as a compiler shows a
mistake: the file, the line and the column, the line itself with carets
under the setting, and a fix where there is one:

```
$ service check postgres
/system/settings/spark/services/postgres.toml:7:1: `discription` is not a setting here; service.toml(5) lists them
  |
7 | discription = "PostgreSQL"
  | ^^^^^^^^^^^
  = fix: did you mean `description`?
```

A mistake in an override file, in `settings.d` beside it, names that
file and its line, and which file it is set over. `--brief` prints the
first line alone, for a script.

A file that reads says what putting it to use would do. For a service
that runs, that is the restart that applies the change and what the
restart touches; for one that does not, when the change applies and
whether the service would start with it:

```
$ elevate service check postgres
/system/settings/spark/services/postgres.toml: ok; postgres runs an older copy: health.every differs; `service postgres restart` applies the change: it restarts postgres (its last start took 3.1 s); shop, which requires postgres, keeps running
$ elevate service postgres restart
$ elevate service check postgres
/system/settings/spark/services/postgres.toml: ok
```

Only an administrator sees this second part, since Spark's copy of the
file, which it compares, is theirs to read; anyone else is told so. A
change to a service on a machine you reach over the network is better
tried than checked alone: the next section undoes it if it goes wrong.

## Trying a change with an undo

`service try NAME` changes a service's settings the safe way on a
machine you reach over the network. It opens the service's file in the
editor as `service edit` does, restarts the service with the change,
and asks whether to keep it:

```
$ service try sshd
/system/settings/spark/services/sshd.toml: trying the change for 60 s
stopping sshd
started sshd (/system/commands/sshd) as process 912
sshd is ready (listening on 22) 0.2 s after its start
Keep the change to sshd? (y)es keeps it, (n)o undoes it now; Spark undoes it by itself in 58 s, unless `service keep sshd` keeps it from another session: y
kept: sshd runs the change
```

Before you answer, open a second session. If it signs in, keep the
change from there with `service keep sshd`. If the change cut you
off, do nothing: Spark puts the old file back and restarts sshd as it
was once the time is up. A start that fails with the change is undone
at once, and so is a change still being tried when the machine starts
again, so even a power cut brings the old settings back. `--for 300`
gives you five minutes; `service sshd status` shows `Trying:` and the
time left, and `service undo sshd` undoes the change at once.

## Sockets Spark holds

A server that listens for itself refuses connections while it restarts. A
service can ask Spark to listen for it instead: Spark makes the sockets
before the service runs, keeps them open, and hands them over when the
service starts. A connection that comes in while there is no process
waits, and is served once there is one. Name the sockets in the
service's file, with the port among the ones it may listen on:

```
[permissions]
network.listen = [8090]

[[sockets]]
port = 8090
name = "web"
```

A socket is a TCP port, a UDP port with `udp = true`, or a Unix socket
with `path = "name"`, a plain name in the service's own live folder.
`address` narrows a port to one address: `"0.0.0.0"` for every IPv4
address, `"::"` for every IPv6 address, or one address such as
`"127.0.0.1"`; without it one socket takes both kinds. At most 16 sockets
may be named, and `backlog` says how many waiting connections the
kernel keeps (4096 unless set).

The service receives them as any program built for systemd's
`sd_listen_fds` does: the descriptors from 3 on, with `LISTEN_FDS` their
number, `LISTEN_PID` its own process number and `LISTEN_FDNAMES` their
names, separated by colons. A server that takes them needs no change;
for one that does not, a small wrapper script can turn them into what it
reads, as nginx's does.

`start = "on-connection"` goes further: the service is not started at
boot, and the first connection starts it. `service status` says
`waits for a connection on port 8090` until then, and `service stop`
puts it back to waiting. `service disable` closes the sockets.

What happens to the sockets decides what a client sees:

| You do | The port |
| --- | --- |
| `service restart`, or the service fails and Spark starts it again | Stays open; connections wait for the new process |
| A bundle updates | Stays open; connections wait while the new version is put in place |
| `service stop` of a service that starts at boot | Closes, and refuses connections |
| `service stop` of an `on-connection` service | Stays open, and the next connection starts it |
| `service disable` | Closes |

How a service stops is its `[stop]` table: `signal`, `SIGTERM` unless
set, and `timeout`, the seconds Spark waits for it to end before it ends
what is left, 5 unless set (ADR 0477).

A program that cannot take an inherited socket still has a gap between
the old process ending and the new one listening, which connections
wait out; Spark does not start the new one before the old one ends.

A bundle can also offer a socket to other bundles and to the people on
the machine. Who may connect is the provider's choice: `anyone`, the
same publisher's bundles, the bundles you approve, or the system's own
programs. A bundle that uses a socket is given it as it is installed
when the provider allows it, and for a socket offered to the bundles you
approve, the install's sheet asks you, and your yes, or `--yes`, approves
it. A bundle that requires a socket it cannot have is not installed. A
person's own programs do not reach a socket offered to the approved yet.

## Timers

A service can start at set times, and each time it runs and ends: a
backup each night, a clean-up each hour. Its file says when, in a
`[timer]` table (ADR 0478):

```toml
[timer]
at = ["daily"]          # or "30 3 * * *": half past three each night
spread = "30m"          # up to 30 minutes later, a time of its own per machine
```

or

```toml
[timer]
every = "6h"            # six hours after it last started
after_boot = "10m"      # the first time, 10 minutes after the machine starts
```

`at` takes the five fields of a crontab line (`crontab(5)`) or one of
`hourly`, `daily`, `weekly`, `monthly` and `yearly`. A machine that was off
at the time runs the service once soon after it starts, unless the table
says `catch_up = false`. A time that comes while the last run still
runs is skipped, and the log says so.

A timer does not turn a service on: it starts the service when it is
enabled, and boot leaves it off between its times. `service list --timers`
shows each timer's next and last start, and `service NAME status` has the
same on a line of its own:

```
$ elevate service list --timers
SERVICE  NEXT RUN             LAST START
logturn  2026-11-14 12:03:41  2026-11-14 11:03:44
```

`timerd` keeps the times; `log timerd` says what it did, and `man timerd`
how it treats a clock that moved. Whatever starts a service at a time,
Spark checks what it needs and runs it as its file says.

## Log files of a service

A service that writes files of its own, not through the system's log,
says which in a `[logs]` table:

```toml
[logs]
files = ["logs/*.log"]    # in its data folder
turn_over = "daily"       # or "weekly", or a size such as "100M"
keep = 14                 # turned files kept
reopen = "SIGUSR1"        # how it opens its files again
```

`logturn` runs each hour. It renames a file that is due to `NAME.1`,
moves the older ones up, removes those beyond `keep`, asks Spark to have
the service open its files again, and then compresses the files from
`NAME.2` on. The service writes on into the renamed file until it has
opened a new one, so no line is lost. `reopen` is a signal the service
takes for that, or `"restart"`, or `"none"` for a service that opens
its file for every line. `elevate logturn --now NAME` turns a service's
files over now. See `man logturn` and `man service.toml`.

## A container as a service with service add

A service can run a container (see [A container as a
service](containers.md#a-container-as-a-service)). `service add` writes such a
service's file from one description of the container, so that you need not
write the file and its permissions yourself. Install Podman for everyone
first, then look at what the file would hold:

```
$ elevate service add web --container --spec '{"image":"docker.io/library/nginx:1.29.3","ports":[{"host":8080,"container":80,"protocol":"tcp"}],"folders":[{"source":"/shared/www","target":"/usr/share/nginx/html","read_only":true}]}' --dry-run
```

`--dry-run` prints the file and the permissions it asks for, and writes
nothing. Run the command without it to write
`/system/settings/spark/services/web.toml`, then start the service and have it
start at boot:

```
$ elevate service web start
$ elevate service web enable
```

The permissions come from the description: each published port may be
listened on, each folder read or written as you say, and the service may
connect out, to pull its image (`--no-outbound` takes that away). A service
takes no secrets, no restart setting, no health check and no host network.
Anyone who reads service files reads the environment values in it.

Put the folders you give it in `/shared`, where others may go through them and
read them. The service cannot go through a home folder, which is its owner's
alone, so `service add` refuses a folder in one (CTR-110).

`service remove web` stops the service and removes its file. It removes only
a file that `service add` made. The service's images and volumes stay;
`--forget` removes them too, also later, once the service is gone. service(8)
has the options.

The web console does the same from its **Containers** page: in **Run a
container**, choose the machine's and **Start it at boot as a service**. It
shows what the service may do, then adds it, starts it and has it start at
boot, and **Remove this service** on the service's page removes it (see
[Containers](web-console.md#containers)).

## Commands you know from other Linux servers

An administrator used to a Linux server can type what they know. These
four commands are front ends: each does what the Dukovo tool does, with
the words and exit statuses of the Linux one, and says in one line what
to run instead for what Dukovo does not have.

| You type | What it does |
| --- | --- |
| `systemctl status nginx`, `start`, `stop`, `restart`, `reload` | `service nginx status`, `start`, and so on; the verbs that change a service need `elevate` |
| `systemctl enable nginx`, `disable nginx` | `service nginx enable` and `disable`, which also start and stop it now |
| `systemctl is-active`, `is-enabled`, `is-failed`, `list-units`, `list-timers`, `show -p ActiveState nginx`, `cat nginx` | The answers systemd gives, from what Spark knows of the service |
| `journalctl -u nginx -n 50 -f`, `-b`, `-p err`, `-k`, `--since -1h`, `-o json` | `log -s nginx -n 50 -f`, with journalctl's options and its defaults |
| `hostnamectl status`, `hostnamectl set-hostname web01` | The machine's name and what it runs on; `set-hostname` needs `elevate` |
| `sendmail -t` | Sends the message on its input through the mail account in `alerts.toml`, as a script or `cron` expects; there is no mail queue |

A verb Dukovo does not have, such as `systemctl mask` or `systemctl
isolate`, and an option such as `--user`, says what to run instead and
ends with status 1: `systemctl mask nginx` says `elevate service nginx
disable`. systemctl(1), journalctl(1), hostnamectl(1) and sendmail(8)
list each form that is there and each that is not.

<!-- guide: org.nginx.nginx -->

## The web server: nginx

nginx serves websites and passes requests on to other servers. Install
it, then turn its service on:

```
$ elevate bundle install --for-everyone org.nginx.nginx
$ elevate service nginx enable
$ curl http://localhost/
```

It answers on port 80 with its welcome page until you put a site of your
own in `/shared/www`, which every account reads and only administrators
change:

```
$ elevate cp -R mysite/. /shared/www/
```

`/shared/www/index.html` is then the home page, or `index.php` once PHP is
set up (see [Websites with PHP](php.md#websites-with-php)). Files are served
as they are; a new file needs no reload.

nginx starts after the network and the resolver, since it looks up the
names in its `proxy_pass` lines as it starts, and Spark counts it ready
once it listens, so a service of yours that requires it starts only
then:

```
$ elevate log | grep 'nginx is ready'
spark: nginx is ready (listening) 0.3 s after its start
```

nginx's ports are held by Spark (see *Sockets Spark holds*), so a restart
or an update of the bundle refuses no request: connections wait for the
new nginx and are served. Its service file names port 80, on every IPv4
and every IPv6 address. If you turn on HTTPS, add port 443 to the file
(`elevate service edit nginx`, which keeps your change across updates);
port 443 is already among the ports it may listen on:

```
[[sockets]]
port = 443
address = "0.0.0.0"
non-blocking = true

[[sockets]]
port = 443
address = "::"
non-blocking = true
```

`non-blocking = true` is what nginx needs of a socket it is handed: it
waits for connections with poll, and on a socket that waits, a worker
that loses the race for a connection would wait in accept and miss the
next stop.

nginx's start-up script logs a warning, with this fix, when a `listen`
line of its settings names an address and port that has no socket. A
stop sends nginx SIGQUIT, which lets the requests in flight finish, for
up to 30 seconds.

### Its settings

nginx's settings are in its data folder,
`/shared/services/org.nginx.nginx/nginx/conf`. `nginx.conf` holds the
server on port 80 and, turned off, the same server over HTTPS, and it
includes the files of `/system/settings/websites`, one for each website (see
*Websites, a file each*); the other files are nginx's own, which
`nginx.conf` includes. The pages of nginx's own (`root html;`) are
relative to nginx's folder, which nginx takes from its program's path,
`/applications/nginx`. Edit the settings through
elevate, check them, have nginx read them again, and see what it said:

```
$ elevate nano /shared/services/org.nginx.nginx/nginx/conf/nginx.conf
$ elevate nginx -t
$ elevate service nginx reload
$ elevate log nginx | tail -n 3
```

The first time you run `elevate nginx -t`, Dukovo asks in your terminal
pane, with a warning, whether nginx may run with root's access, as for
any command of the catalog's that runs with its user's; answer `A` to
allow it always.

A reload loses no request: nginx starts workers with the new settings
and lets the old ones finish what they are serving. Settings that do not
read leave the running nginx as it was, and its log names the line that
is wrong:

```
Nov 11 10:20:31 web nginx: 2026/11/11 10:20:31 [emerg] 41#41: unknown directive "sevrer" in /shared/services/org.nginx.nginx/nginx/conf/nginx.conf:30
```

`elevate nginx -t` names the same line before a reload does. Fix the
line and reload again.

nginx's own documentation, at <https://nginx.org/en/docs/>, describes
every setting. What differs on Dukovo:

| On a Linux distribution | On Dukovo |
| --- | --- |
| `/etc/nginx/nginx.conf` | `/shared/services/org.nginx.nginx/nginx/conf/nginx.conf` |
| `/var/www/html` | `/shared/www` |
| `/var/log/nginx/access.log` and `error.log` | The system's log: `elevate log nginx`; and for each website, a file of the time, status and size of its requests (see *Websites, a file each*) |
| `systemctl reload nginx` | `elevate service nginx reload` |
| `sudo nginx -t` | `elevate nginx -t` |
| Runs as `www-data` or `nginx` | Runs as the account `nginx` |
| `sites-available` and `sites-enabled` | A file each in `/system/settings/websites` (`website add`), or servers in `nginx.conf` |

nginx reads only what its service may: its bundle, its data folder,
`/shared/www` and the system's own folders. A site kept elsewhere goes in
`/shared/www`, or in a folder of its data folder.

### Websites, a file each

`website` keeps each website as a file of its own, so that adding or
taking one away is not an edit of `nginx.conf`. The file is
`/system/settings/websites/NAME.conf`, which `nginx.conf` includes, and
the pages are in a folder, `/shared/www/sites/NAME` unless you choose
another under `/shared/www/sites`. An account of a person owns the folder
and changes its files; nginx only reads them.

```
$ elevate website add shop.example.org --name www.shop.example.org --owner alice
```

The first name is the site's name and its file's name; each `--name` adds
one more, up to 20 names in all. A name is a lowercase DNS name: an
address by number and a wildcard are not names a site answers to.
`--kind static`, the default, serves the files as they are and answers 404
to a `.php` URL; `--kind php` hands the files that end in `.php` to
PHP-FPM (see [Websites with PHP](php.md#websites-with-php)). Either way, a
file whose name starts with a dot, such as `.git` or `.env`, is never
served, except under `.well-known`.

`website add` makes the folder, with a starter page when it has no
`index.html` or `index.php`, and keeps a folder that is there as it is.
It turns nginx on, and PHP-FPM for a PHP site, when they are off, and
refuses when one is not installed ([WEB-105](../../errors/WEB-105.md)).
Before it changes anything it checks the names, the account, the folder
and nginx's settings, and has nginx check the new set of sites before
nginx reads it, so that a mistake stops the change and never a site that
runs ([WEB-103](../../errors/WEB-103.md)). When the change is made it asks
each name of the site, over the machine's own address, for a small file it
put in the folder; a site that does not answer is taken back, with every
step before it ([WEB-104](../../errors/WEB-104.md)). `--dry-run` does the
checks and says what would be made, written and started, and what the
firewall says of the ports, and changes nothing; with `--json` it says it
for a program.

`nginx.conf` must include the websites' folder, at the end of its `http`
block, answer 404 under `/sites/` in its default server, so that a
site's folder is never served as a path of the machine's own address, and
define the format of the sites' own logs in its `http` block, before the
servers (see *What a site counts*):

```
include /system/settings/websites/*.conf;
```

```
location ^~ /sites/ {
    return 404;
}
```

```
log_format site '$msec $status $body_bytes_sent';
```

The second goes in the default server, before `location / {`. The
`nginx.conf` of the bundle has all three. `website check` asks nginx whether it accepts the
settings as they are, and whether `nginx.conf` has all three; a file that
has not says which, with the lines to add
([WEB-102](../../errors/WEB-102.md)). `website list`, which anyone may run, shows
each site with its kind, its certificate, its size and its folder, and what is wrong
with it that can be seen from the files.

A site is served over HTTPS with a certificate of certd (see
[Certificates](certificates.md#a-websites-certificate)) that names every
name of the site ([WEB-106](../../errors/WEB-106.md)):

```
$ elevate cert get shop.example.org --name shop.example.org --name www.shop.example.org --agree-terms
$ elevate website https shop.example.org --certificate shop.example.org
```

`website https` makes port 80 answer with a redirect to `https://`, except
for what certd needs to prove the names to an authority, and gives nginx
the certificate and the sockets for port 443 by the override of nginx's
service file at `/system/settings/spark/services/settings.d/nginx.toml`,
which `website` keeps and an update of the bundle leaves alone. nginx
restarts once when that changes; Spark holds its ports, so no request is
refused. `website add` takes `--certificate` too, to do both at once, and
`website https shop.example.org --off` serves HTTP only again and gives back
what the service file held. The certificate stays in certd. A file whose
name starts with `_` is not a site: `_default.conf` is the server that
refuses the handshake of an HTTPS request for a name no site has, and
`website` writes it with the first site served over HTTPS and removes it
with the last.

`website remove shop.example.org` removes the site's file, has nginx read
its settings again and gives back what the service file held, and removes
the site's log of requests. The folder is kept unless `--files` is given.

#### What a site counts

Each site writes a line for each request to a file of its own, as well as
to the system's log: `/shared/services/org.nginx.nginx/nginx/logs/sites/NAME.log`.
The line holds the time, the status and the bytes of the answer's body,
as `1763175600.123 200 5120`, and no address, no path and no agent, so
it says how many and how big, never who or what. `logturn` turns the file
over and keeps two turned copies, so a request is kept for about two days.

Once a day, a little after midnight UTC, the service `website-count` runs
`website count`. It counts the visits (a status from 200 to 399), the
errors (400 to 599) and the bytes sent for the day just ended, measures
what each site's folder takes, at the lowest priority, and keeps the
numbers in `/system/state/websites/counts.json`, for 400 days a site. Both
show in `website list`: its Size column, and `visits` and `size` with
`--json`. The numbers of a day that a limit cut short (a log file of
more than 2 GiB, or one that took over a minute to read) are marked as at
least. `elevate website count --now` counts today so far. Each run counts one
day: a machine that was off at midnight counts when it starts, and a day it was
off through is not counted later, so one that was off for more than a day counts
only the last.

A site that `website` added before the sites were logged has no such
file, and `website list --json` says `"visits": null` for it until
`website https` writes its file again.

`website` writes a site's file from a template, so that it can tell a file
it wrote from one a person changed. A file you changed is served as you
wrote it, `website list` and the web console show it as changed by hand,
and `website` does not write it again: `website https` refuses it
([WEB-107](../../errors/WEB-107.md)), and you add the HTTPS server to the
file yourself. A file of your own in the folder is served as it is, and
shown as added by hand. `website add` makes sites that serve files or PHP
pages; a site that passes requests on to a program is written by hand, as
in *A reverse proxy*. website(8) has every command, and the web console's
**Websites** page runs them (see
[Websites](web-console.md#websites)).

### HTTPS

The HTTPS server in `nginx.conf` needs a certificate and its key. certd
keeps them and Spark gives nginx a copy: name the machine's own
certificate, `this-machine`, or one you added with `cert add`, in
nginx's service file, remove the `#` signs before the second `server`
block of `nginx.conf`, and restart nginx:

```
$ elevate service edit nginx          # add: certificates = ["this-machine"]
$ elevate nano /shared/services/org.nginx.nginx/nginx/conf/nginx.conf
$ elevate service nginx restart
```

These steps are for the server in `nginx.conf`. A site that `website add`
made is given its certificate by `website https` instead (see *Websites, a
file each*).

It serves HTTP/1.1 and HTTP/2 over TLS 1.2 and 1.3. A renewed
certificate reaches it without a restart or a lost request. Browsers
warn of `this-machine` until told to trust its fingerprint; the
[Certificates](certificates.md) chapter has that, adding a certificate
from an authority, and what to do when something is wrong.

### A reverse proxy

nginx may connect to other servers, so it passes requests on to an
application that listens on a port of its own:

```
location /app/ {
    proxy_pass http://127.0.0.1:8080/;
    proxy_set_header Host $host;
    proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
}
```

### Passwords for a site

`auth_basic` asks for a password, from a file of names and hashes in the
settings' folder. nginx checks the hashes it knows itself; make them with
`openssl passwd -apr1`:

```
$ printf 'alice:%s\n' "$(openssl passwd -apr1)" | elevate tee -a $conf/passwords
$ elevate chown nginx:nginx $conf/passwords
```

and in a `location`:

```
auth_basic "Private";
auth_basic_user_file passwords;
```

### Its log

nginx writes a line for each request, and its warnings and errors, to the
system's log:

```
$ elevate log nginx
Nov 11 10:12:04 web nginx: 2026/11/11 10:12:04 [notice] 41#41: start worker processes
Nov 11 10:12:09 web nginx: 192.0.2.10 - - [11/Nov/2026:10:12:09 +0000] "GET / HTTP/1.1" 200 896 "-" "curl/8.23.0"
```

A busy site can keep its requests out of the system's log with
`access_log off;`, or write them to a file of its data folder's `logs`
folder, by its full path:

```
access_log /shared/services/org.nginx.nginx/nginx/logs/access.log;
```

A path that does not start with `/` is in nginx's bundle, which it
cannot write to. A file in the `logs` folder is turned over for you:
`logturn` renames it once a day, has nginx open it again (nginx's file
says `logs = { files = ["logs/*.log", "logs/sites/*.log"], keep = 2,
reopen = "SIGUSR1" }`), keeps 2 turned files, and compresses all but the
newest with zstd, so `access.log.1` is yesterday's and `access.log.2.zst`
the day before's. The files of the websites, in `logs/sites`, are turned
the same way.
`zstd -d` reads one. [Log files of a service](#log-files-of-a-service)
says how.

nginx keeps 2 turned files, where a service's log files keep 14 unless its file
says otherwise. A service has one `logs` entry and so one number to keep, and
the requests of the websites, which are kept for about two days (see *What a
site counts*), need only that: so every file that `logs/*.log` names keeps 2
turned files too, a file of your own among them. Copy a turned file that you
want for longer before the next turn removes it.

### Limits

This first version of nginx for Dukovo waits for connections with `poll`
and copies files through its buffers, where nginx on Linux uses epoll
and sendfile, so a very busy site serves fewer requests a second on the
same machine. It has no HTTP/3. Each worker may have
65536 files open, and the service may use 512 MiB.

<!-- guide: com.caddyserver.caddy -->

## The web server: Caddy

Caddy serves websites and passes requests on to other servers, with
settings in a short file, its Caddyfile. Install it, turn its service
on, and put a site of your own in `/shared/www`, which every account
reads and only administrators change:

```
$ elevate bundle install --for-everyone com.caddyserver.caddy
$ elevate service caddy enable
$ elevate cp -R mysite/. /shared/www/
$ curl http://localhost/
```

It serves the files of `/shared/www` on port 80, `index.html` as a
folder's page. Files are served as they are; a new file needs no reload.
Caddy and nginx both serve ports 80 and 443, so turn on one of them,
not both.

The first time you run `caddy` yourself, Dukovo asks whether it may run
with your access, as for any command of the catalog's that does; answer
`A` to allow it always. `caddy` also serves a folder of yours for
whoever runs it, on a port of the machine alone, such as `caddy
file-server --listen 127.0.0.1:8080 --root site`.

Caddy's ports are held by Spark (see [Sockets Spark
holds](#sockets-spark-holds)), so a restart or an update of the bundle
refuses no request: connections wait for the new Caddy and are served.
Spark counts it ready once it listens, and a stop lets the requests in
flight finish, for up to 20 seconds.

### Its settings

Caddy's settings are its Caddyfile,
`/shared/services/com.caddyserver.caddy/caddy/conf/Caddyfile`. After a
change, check it, have Caddy read it again, which drops no request, and
see what it said:

```
$ conf=/shared/services/com.caddyserver.caddy/caddy/conf
$ elevate nano $conf/Caddyfile
$ elevate caddy validate --config $conf/Caddyfile
$ elevate service caddy reload
$ elevate log caddy | tail
```

Settings that do not read leave Caddy running as it was, and its log
says what is wrong. An update of the bundle leaves a Caddyfile you
changed as it is and writes its own beside it as `Caddyfile.default`.
Caddy's documentation, <https://caddyserver.com/docs/caddyfile>, says
what each setting does.

What differs from Caddy on a Linux distribution:

| On a Linux distribution | On Dukovo |
| --- | --- |
| `/etc/caddy/Caddyfile` | `/shared/services/com.caddyserver.caddy/caddy/conf/Caddyfile` |
| Caddy gets certificates and opens ports 80 and 443 itself | Spark holds its ports and certd keeps its certificates, so its Caddyfile has `auto_https off` and binds a port by number, `bind fd/3` |
| The admin API on `localhost:2019` | A socket only its account reaches, through which `service caddy reload` works |
| HTTP/3 | HTTP/1.1 and HTTP/2 |
| `systemctl reload caddy` | `elevate service caddy reload` |
| `journalctl -u caddy` | The system's log: `elevate log caddy` |
| `/var/lib/caddy` | `/shared/services/com.caddyserver.caddy/caddy/data` |

### HTTPS

The Caddyfile has an HTTPS site, turned off, with the machine's own
certificate, which certd(8) makes and keeps. Spark has to copy the
certificate for Caddy and hold port 443 for it. Edit Caddy's service
file, which keeps your change across updates:

```
$ elevate service edit caddy
```

and add the first line after its line `secrets = []`, and the rest at
its end:

```
certificates = ["this-machine"]

[[sockets]]
port = 443
name = "https"
```

Then remove the `#` signs before the `https://` site at the end of the
Caddyfile, and restart Caddy:

```
$ elevate service caddy restart
```

A renewed certificate reaches Caddy without a restart. Browsers warn of
`this-machine` until told to trust it; the
[Certificates](certificates.md) chapter has that, and how to get one
every browser trusts from Let's Encrypt with `cert get`, or to add one
you have with `cert add`. Name such a certificate in the service file
instead of `this-machine`, and in the site's `tls` line. While Caddy
holds port 80, `cert get` proves the names by DNS, with `--dns` (see
[Proving the names by DNS](certificates.md#proving-the-names-by-dns)):
it answers Let's Encrypt's check over HTTP only on a free port 80 or
through nginx.

### A reverse proxy

Caddy may connect to other servers, so it passes requests on to an
application that listens on a port of its own:

```
http:// {
	bind fd/3
	handle_path /app/* {
		reverse_proxy 127.0.0.1:8080
	}
	root * /shared/www
	file_server
}
```

### Passwords for a site

`basic_auth` asks for a password, checked against a hash that `caddy
hash-password` makes:

```
$ caddy hash-password
Enter password:
Confirm password:
$2a$14$...
```

and in a site:

```
basic_auth /private/* {
	alice $2a$14$...
}
```

<!-- guide: io.valkey.valkey -->

## The key-value store: Valkey

Valkey keeps keys and their values in memory, for a cache, sessions,
queues or counters, and saves them to disk. It is the open-source
continuation of Redis, and speaks its protocol, so Redis clients and
libraries work with it. Install it, then turn its service on:

```
$ elevate bundle install --for-everyone io.valkey.valkey
$ elevate service valkey enable
$ valkey-cli ping
PONG
```

The first time you run `valkey-cli`, Dukovo asks whether it may run with
your access, as for any command of the catalog's that does; answer `A`
to allow it always. Valkey answers on port 6379 of the machine itself
only, for programs on the same machine.

```
$ valkey-cli set greeting 'hello'
OK
$ valkey-cli get greeting
"hello"
```

### Its settings

Valkey's settings are in
`/shared/services/io.valkey.valkey/valkey/conf/valkey.conf`, which
holds the settings that differ from Valkey's own, each with a comment;
every setting, with Valkey's words on each, is in
`/applications/valkey/doc/valkey.conf`. Valkey does not read
its settings again on a reload: edit them, then restart it, which saves
its data as it stops:

```
$ elevate nano /shared/services/io.valkey.valkey/valkey/conf/valkey.conf
$ elevate service valkey restart
$ elevate log valkey | tail -n 3
```

`valkey-cli config set` changes most settings while Valkey runs, and
`valkey-cli config rewrite` writes them into `valkey.conf`.

To serve other machines, give the default user a password, or set up
users of your own, then name the addresses to listen on:

```
bind * -::*
requirepass a-long-password
```

Valkey's protected mode refuses clients from elsewhere while the default
user has no password. Clients then give it with `AUTH`, or `valkey-cli
-a`. For TLS, `valkey.conf` has the lines to turn on, with a certificate
and key the account `valkey` reads, such as ones made with `openssl req`
and given to that account with `chown`. Valkey does not read its
certificates again on SIGHUP, which Spark sends when a certificate of
certd's changes, so it names none of them.

What differs from a Linux distribution:

| On a Linux distribution | On Dukovo |
| --- | --- |
| `/etc/valkey/valkey.conf` | `/shared/services/io.valkey.valkey/valkey/conf/valkey.conf` |
| `/var/lib/valkey` | `/shared/services/io.valkey.valkey/valkey/data` |
| `/var/log/valkey/valkey-server.log` | The system's log: `elevate log valkey` |
| `systemctl restart valkey-server` | `elevate service valkey restart` |
| `/run/valkey/valkey-server.sock` | None yet: clients connect over TCP to `127.0.0.1:6379` |
| Runs as `valkey` | Runs as the account `valkey` |

### Its data

Valkey saves a snapshot of all its keys, `dump.rdb`, in its data
folder: an hour after a key changed, five minutes after 100 did, a
minute after 10,000 did, and when it stops. A crash loses what changed
since the last snapshot. For data you keep, turn on the append-only
file, which logs every write and loses a second of writes at most:

```
$ valkey-cli config set appendonly yes
$ valkey-cli config rewrite
```

To keep a copy, have it save, then copy the snapshot out of its data
folder into a file of yours:

```
$ valkey-cli save
$ elevate cat /shared/services/io.valkey.valkey/valkey/data/dump.rdb > valkey-backup.rdb
```

`valkey-check-rdb` and `valkey-check-aof` check a snapshot and the
append-only files, read from a copy you can read, such as the one above:
`valkey-check-rdb valkey-backup.rdb`.
An update of the bundle copies the data folder before it starts the new
version, as for every service.

### Limits

This first version of Valkey for Dukovo waits for its clients with
`poll`, where Valkey on Linux uses epoll, and uses the C library's
memory allocator rather than jemalloc, so its active defragmentation is
off and `info memory` reports less about fragmentation. Its Lua scripts
work; modules from files, which `MODULE LOAD` would load, do not, as
its programs are static. It has no Unix socket yet. Without a
`maxmemory` it grows until the machine has no memory left: for a cache,
set one and `maxmemory-policy allkeys-lru`.

<!-- guide: com.ollama.ollama -->

## Language models: Ollama

Ollama downloads large language models and runs them on this machine,
answering its API on port 11434, which editors, chat front ends and
scripts talk to. Models run on the processor, with code for the best
vector instructions it has, such as AVX2 or AVX-512; not on a GPU.
Install it, turn its service on, then pull a model and ask it something:

```
$ elevate bundle install --for-everyone com.ollama.ollama
$ elevate service ollama enable
$ ollama pull llama3.2
$ ollama run llama3.2 "Why is the sky blue?"
```

The first time you run `ollama`, Dukovo asks whether it may run with
your access, as for any command of the catalog's that does; answer `A`
to allow it always. `ollama run llama3.2` with no prompt starts a
conversation, which `/bye` ends. `ollama list` shows the models the
server has, `ollama ps` those loaded now and the memory each takes, and
`ollama rm` removes one. Programs on the machine reach the API at
`http://127.0.0.1:11434`:

```
$ curl http://127.0.0.1:11434/api/generate -d '{"model": "llama3.2", "prompt": "Hello", "stream": false}'
```

A model takes about its download's size in memory while it is loaded,
and more for a long context: a model of 3 billion parameters about
2 GiB, one of 8 billion about 5 GiB, at the 4-bit quantization most of
Ollama's library uses. It stays loaded for five minutes after its last
request. How fast it answers depends most on the memory's bandwidth,
so a server with many memory channels runs a large model faster.

### Its settings

Ollama's settings are in
`/shared/services/com.ollama.ollama/ollama/conf/ollama.conf`, a line
each of `NAME=value`, Ollama's own settings, which `ollama serve
--help` lists, with the most used ones there with a comment. Edit it,
then restart Ollama:

```
$ elevate nano /shared/services/com.ollama.ollama/ollama/conf/ollama.conf
$ elevate service ollama restart
$ elevate log ollama | tail -n 3
```

Ollama answers only on the machine itself until told otherwise. To
answer other machines, such as the editors and coding tools of the
people on the network, set the address to listen on to every address
of the machine and restart Ollama as above:

```
OLLAMA_HOST=0.0.0.0:11434
```

The firewall lets other machines reach a port a service listens on
while it runs, so no rule is needed ([The
firewall](networking.md#the-firewall)). Rules come first, so two keep
the port to your own network:

```
$ elevate firewall allow tcp 11434 from 192.168.1.0/24
$ elevate firewall deny tcp 11434
```

A tool then takes the machine's name and the port as its Ollama
server, such as `http://server.local:11434`, and one that speaks
OpenAI's API takes `http://server.local:11434/v1`.

Ollama's API has no password: anyone who reaches the port can run,
pull and remove models. Open it only on a network you trust, or keep it
on `127.0.0.1` and put nginx in front of it with a password ([Passwords
for a site](#passwords-for-a-site)), as a reverse proxy to
`http://127.0.0.1:11434`. The port is always 11434, the one the service
may listen on; another stops the start, and its log says why.

What differs from a Linux distribution:

| On a Linux distribution | On Dukovo |
| --- | --- |
| `Environment=` lines in `systemctl edit ollama` | `/shared/services/com.ollama.ollama/ollama/conf/ollama.conf` |
| `/usr/share/ollama/.ollama/models` | `/shared/services/com.ollama.ollama/ollama/models` |
| `journalctl -u ollama` | The system's log: `elevate log ollama` |
| `systemctl restart ollama` | `elevate service ollama restart` |
| Runs as `ollama` | Runs as the account `ollama` |

### Its models

The models are in the service's data folder, so backups carry them,
and an update of the bundle copies the folder before it starts the new
version, as for every service: allow for the room. Models are
downloaded again with `ollama pull`, so to keep backups small, remove
those you no longer use.

### Limits

This first version of Ollama for Dukovo runs models on the processor
only: no GPU, and not the MLX engine.

<!-- guide: io.github.fmaclen.hollama -->

## A chat page for Ollama: Hollama

Hollama is a chat page for the models Ollama runs on this machine,
which anyone on the network opens in a browser, behind a password. The
page runs in the browser and keeps its chats there; the server passes
its requests on to Ollama, which keeps answering on the machine alone.
Install it beside Ollama, set its password and turn it on:

```
$ elevate bundle install --for-everyone io.github.fmaclen.hollama
$ elevate hollama-server password
$ elevate service hollama enable
```

Then open `http://server.local:4173/`, with the machine's name, and
give the password, under any user name. The settings list this
machine's Ollama; *Verify* turns it on, and a new session chats with
any model Ollama has, or pulls one from Ollama's library. It does
Markdown, code, math, images for the models that read them, system
prompts and Ollama's parameters.

Chats stay in the browser they were made in: another browser or device
starts empty, and the settings export chats and import them.

### HTTPS

Without a certificate the page is served over HTTP, and the password
crosses the network as readable as the chats; the log says so. Name the
machine's own certificate, `this-machine`, or one you added with `cert
add`, in its service file and restart it, and it is served over HTTPS
alone:

```
$ elevate service edit hollama        # add: certificates = ["this-machine"]
$ elevate service hollama restart
```

A renewed certificate reaches it without a restart. Browsers warn of
`this-machine` until told to trust it; the
[Certificates](certificates.md) chapter has that.

### Its password

`elevate hollama-server password` sets a new one at once, without a
restart. The page answers nothing until a password is set, and says
how to set it. After 10 wrong passwords within a minute, the address
that gave them waits a minute, and the log names it.

The page's server also passes Ollama's API on with the password: a tool
that can send one, such as `curl -u any:PASSWORD
https://server.local:4173/ollama/api/tags`, reaches Ollama this way
while Ollama stays on `127.0.0.1`.

### Its settings

Its settings are in
`/shared/services/io.github.fmaclen.hollama/hollama/conf/hollama.conf`:
the address of Ollama's API, `127.0.0.1:11434` unless changed, and the
name of the certificate to serve HTTPS with. hollama-server(8) has the
rest.

<!-- guide: com.openwebui.open-webui -->

## A chat interface with accounts for Ollama: Open WebUI

Open WebUI is a chat interface for the models Ollama runs on this
machine, which anyone on the network opens in a browser, with an account
of its own. It keeps the chats, prompts, model presets and folders on
the machine, has users, groups and roles, and runs code in the browser.
Install it beside Ollama, turn it on and make its administrator:

```
$ elevate bundle install --for-everyone com.openwebui.open-webui
$ elevate service open-webui enable
$ elevate open-webui-server admin --name Admin --email admin@example.com
```

The command asks for the administrator's password, twice, or reads it
from its input when that is not a terminal, and has the service make
the account, so the service must be on: it waits for the service for up
to two minutes. Then open `http://server.local:8080/`, with the
machine's name, and sign in with the email and the password. The models
Ollama has are in the model list; pull more from the admin pages. Until
an administrator exists the page answers 503 and says how to make one,
so that nobody on the network can claim the first account; the same
command with `--reset` sets a new password for the existing one.

Spark holds the service's port, so the service is ready at once, but
the first start takes a while, as Open WebUI loads about 150 modules:
the first requests wait in the port's queue until it answers. The
bundle is large, about 600 MiB installed.

### Accounts and sign-ups

New sign-ups are off. The administrator opens them in *Admin Panel,
Settings, General*, or adds users there, and sets what each role and
group may do. These settings are kept in Open WebUI's database, which is
in the service's data folder, so a backup keeps them.

### HTTPS

Without a certificate the page is served over HTTP, and the passwords
cross the network as readable as the chats. Name the machine's own
certificate, `this-machine`, or one you added with `cert add`, in its
service file and restart it:

```
$ elevate service edit open-webui        # add: certificates = ["this-machine"]
$ elevate service open-webui restart
```

A renewed certificate reaches it without a restart. Browsers warn of `this-machine` until
told to trust it; the [Certificates](certificates.md) chapter has that.

### What it reaches

A new installation reaches nothing but Ollama on `127.0.0.1`: its checks
for new versions, its model lists of outside services and its downloads
are off, and the machine's firewall needs only port 8080. The service
may connect out (`network.outbound`, which the bundle requires, as
reaching Ollama even on `127.0.0.1` takes it), so web search, image
generation and OpenAI-compatible services work once the administrator
turns them on in the admin pages.

### Limits

This first version of Open WebUI for Dukovo does not have documents,
knowledge bases and memory (they need a vector database, which Dukovo
does not have yet), nor speech to text on the machine; the browser's own
speech input works. open-webui-server(8) has the rest.

## The database: PostgreSQL

PostgreSQL, the relational database server, runs as a service of its
bundle. Install it and turn its service on, and `elevate psql -U postgres`
opens a session as its superuser:

```
$ elevate bundle install --for-everyone org.postgresql.postgresql
$ elevate service postgresql enable
$ elevate psql -U postgres
```

The [PostgreSQL](postgresql.md) chapter describes the roles and databases
for people and for applications, the settings, backups, and a server of your
own for development.
