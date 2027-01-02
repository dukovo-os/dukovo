spark(8) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

spark - the first program, which starts every other

# SYNOPSIS

Kernel command line: [*init=*_path_] [_flags_ ...] [*--* [*--no-volumes*] [*--compress* _disk_ ...] [*--watchdog* _seconds_] [*--test-hang*] [*--services* | *--service-dir* _directory_] [*--posix*] [*--network*] [*--firewall*] [*--names*] [*--jit*] [_program_ [_argument_ ...]]]

# DESCRIPTION

Spark is the first program Dukovo runs. At the end of boot the Radix
kernel finds it in the boot archive, starts it in a process of its own,
and starts nothing else: every other program is started by Spark, or by
a program Spark started. The kernel keeps Spark's process for good, and
Spark must not end. If it does, the kernel stops with a panic that names
its exit code, since nothing could start a program again.

This page describes Spark v2, as of Phase 9 of the roadmap. It builds
the directory hierarchy and mounts the filesystems on it, mounts the FAT
filesystem of each disk under _/volumes_, and then supervises: it starts
the system's services (see *SERVICES*), each in a resource domain of its
own, starts them again when they end, answers requests on its control
socket (see *CONTROL SOCKET*), and stops them all in order when the
machine is to be turned off or restarted (see *SHUTTING DOWN*).

A boot test instead names one program on the kernel command line. Spark
starts that program, logs over the kernel log, waits for it to exit,
reaps it and checks that all of the program's memory came back, or runs
it as a POSIX program (see *POSIX PROGRAMS*); it starts the services too
only when *--services* comes first. *--service-dir* _directory_ starts
the services that _directory_ describes instead of
_/system/settings/spark/services_, with or without a program: the *spark-oom*
boot test points it at _/system/tests/services_. *--no-volumes*, before
the rest, leaves every disk's filesystems unmounted, for the disk check
(*ob image --disk-check*), which writes over a whole disk. *--compress*
_disk_, before the rest and as often as needed, mounts the Btrfs of the
device _disk_ (such as *vdb* or *nvme0n1p2*) to compress the data written
to it with zstd, as Linux's *compress=zstd:1* mount option does; other
disks are written as they are. *--watchdog* _seconds_, before the rest,
sets the hardware watchdog's timeout (60 seconds unless it is given; 0
leaves the watchdog off), and *--test-hang* has Spark stop responding
once it has started the watchdog, unless the watchdog restarted the
machine at the end of the last boot: the *watchdog* boot test's (see
*WATCHDOG*). The kernel's flag *test-hang* has it stop responding at
every start instead, as an update that hangs does: the *update-hang*
boot test's.

# STARTING

The kernel starts Spark when the boot loader loaded a boot archive (a
module with the word *bootfs*, see *dukovo-boot*(7)) and no self-test
was asked for. It looks for the program at *init=*_path_ in the archive,
_/system/commands/spark_ by default, so another program can be tried as the
first one without rebuilding anything. Its arguments are its path and
then the words after a lone *--* on the kernel command line, at most 32;
the kernel's own flags end at the *--*.

Spark gets what every program gets (see *radix-startup*(2)) and more:

- the root of the system's file tree, an empty tmpfs, as a directory
  capability with every right in *SLOT_ROOT* (7), the bypass right among
  them, acting for root (*radix-names*(2));
- a memory object of 4 MiB in slot 8, the first of the extra slots, from
  which it makes the memory of the program a boot test names;
- the *services* resource domain in slot 9, below the root domain, in
  which it makes a domain for each service (*radix-resource-domain*(2));
- the power capability in slot 10, which turns the machine off,
  restarts it or halts it (*radix-power*(2)), and which only Spark holds;
- a network capability for every port in slot 11 (below);
- the platform capability in slot 12 (below);
- the names capability in slot 13, the one that gives processes and
  capabilities the names they act for (*radix-names*(2), ADR 0214);
- the clock capability in slot 14, which sets the time of day and the
  real-time clock (*radix-clock*(2), ADR 0194);
- the root device capability in slot 15, which opens the cards the
  kernel left for driver programs (below);
- the firewall capability in slot 16, which gives the packet filter its
  rules (*radix-firewall*(2), ADR 0334);
- the kernel settings capability in slot 17, which lists the kernel's
  few settings and sets them (*radix-kernel-settings*(2), ADR 0476), and
  which Spark gives to the one service whose file asks for it (below);
- the jit capability in slot 18, which lets a program map memory that is
  writable and executable (*radix-jit*(2), ADR 0624), and which Spark
  gives to the services whose file asks for it (below);
- the *people* resource domain in slot 19, below the root domain, in the
  app class, which Spark gives with the read and write rights to the one
  service whose file asks for *people*, authd, in its SLOT_DOMAIN: authd
  makes a domain below it for each person who signs in and runs their
  sessions there (ADR 0630). Spark refuses the permission in any other
  service's file;
- an image placed at a random address, as every position-independent
  program is (see *radix-processes*(7)).

The kernel logs:

```
Init: the boot archive is 86929 KiB with 706 entries; starting /system/commands/spark
Init: /system/commands/spark is process 1
```

# WHAT SPARK v2 DOES

. It checks the boot archive whole.
. It makes the root's nine directories, _/system_, _/applications_,
  _/users_, _/shared_, _/tmp_, _/devices_, _/processes_, _/kernel_ and
  _/volumes_ (see *radix-files*(7) for what each is for).
. It mounts tmpfs on _/tmp_ and on _/volumes_, the second of mode 0755
  and for this boot's volumes, as Linux's _/run/media_ is, and the *dev*,
  *proc* and *sys* trees on _/devices_, _/processes_ and _/kernel_
  (*radix-proc*(5), *radix-sysfs*(5)).
. It extends the TPM's PCR 11, if the computer has a TPM 2.0, by
  *dukovo:root-open*, before it mounts any disk, so that a secret sealed
  to the moment before is out of reach of every program that runs after
  (see *dukovo-start*(5) and *tpm*(8)).
. It looks for disks in _/devices_ and mounts the FAT, exFAT, NTFS,
  Btrfs, ext4, UDF or ISO 9660 filesystem of each partition, or of each
  disk with no partition table, at _/volumes/_*name*, read-write, or
  read-only when
  the device is or when the kernel refuses to write it (*read_only* from
  the disk, or *invalid_argument* for what Radix does not write: an
  NTFS that Windows left dirty, hibernated or with a log to replay, an
  exFAT with two tables, or a Btrfs or ext4 feature). A Btrfs
  named with *--compress* compresses what is written to it. FAT, exFAT
  and NTFS are tried first, in that order, as *mkfs.btrfs* and
  *mkfs.ext4* clear the sectors they start in while *mkfs.fat*,
  *mkfs.exfat* and *mkntfs* may leave an older Btrfs or ext4
  superblock. UDF and ISO 9660, the filesystems of discs and of the
  images written from them to USB sticks, are tried last and always
  mounted read-only (ADR 0245); UDF first, since a DVD's ISO 9660 is
  only a bridge to it. A Btrfs of several disks is mounted
  once, from the first of them found; the kernel refuses the others with
  *in_use*, and they are left alone (ADR 0153). A
  device that holds none of them is left alone, and so is every device
  with *--no-volumes*. So is an EFI system partition, whose
  _/kernel/block/_*name*_/parttype_ is *0xef* in an MBR or
  *c12a7328-f81f-11d2-ba4b-00a0c93ec93b* in a GPT: what boots the
  machine is not one of the user's volumes, as on Windows and macOS and
  with Linux's udisks (ADR 0161). A Dukovo live partition, the install
  stick's DUKOVO_LIVE, whose _parttype_ is
  *5894c662-af90-4b47-baaf-2e3396443b25*, is always mounted read-only and
  is never Dukovo's root, nor compressed (ADR 0308). So is the install
  DVD: a disc in an optical drive, whose _/kernel/block/_*name*_/disc_
  says what is in it, whose ISO 9660 volume is labelled *DUKOVO_LIVE*
  (ADR 0433). A swap partition,
  of _parttype_ *0x82* or *0657fd6d-a4ab-43c4-84e5-0933c84b4f4f*, holds
  no filesystem and is not mounted.
. When the kernel's command line has the flag *live*, as the boot menus
  of the install stick and DVD give it, Spark starts the live system: no
  disk is Dukovo's root, and the only volume it mounts is the stick's
  DUKOVO_LIVE or the DVD, read-only. The machine's own disks stay unmounted, as an installer and
  a rescue shell need them; *mount*(8) mounts one by hand. With
  *rescue=*_uuid_ as well, this is Rescue, as an installed system's boot
  menu starts it from the EFI system partition (ADR 0460): *spark: this
  is Rescue*. *dukovo-rescue*(8) mounts the root it repairs, and Spark
  starts only the log, the firewall, notices, the screen reader and the
  consoles of the services enabled; the rest, networking among them,
  stay off until *service*(8) starts them. With the flag *essentials*,
  as the boot menu's Troubleshooting gives it (ADR 0501), Spark starts
  only the system's own services, those with a file in
  _/system/resources/default-settings/spark/services_, and says *spark:
  essentials: only the system's own services start*; those an app or an
  administrator added stay off until *service*(8) starts them. Outside
  Rescue, before the first service starts, Spark writes
  _/system/state/starts/reached_, which the health check removes as it
  begins the start's record (ADR 0503): Rescue reads it as a start that
  reached its services but not its health check.
. The first Btrfs mounted read-write whose top holds the subvolumes
  _@system.a_, _@state_, _@applications_, _@users_ and _@shared_ is
  Dukovo's root, as *./ob image* makes it on its Dukovo root
  partition. When the kernel's command line names a root,
  *root=UUID=*_uuid_, as an installed system's boot menu does, only the
  Btrfs with that UUID is (ADR 0307): an installed system starts from an
  archive of Spark alone, and the rest of the system is on that root. If
  no disk holds it, Spark says so on the console, starts nothing, and
  restarts the machine 30 seconds later, so that the boot menu starts
  Rescue after three such starts; look there first when an installed
  system stops after Spark. The system is
  the slot the kernel's command line names, *slot=a* or *slot=b*, as an
  installed system's boot menu gives it, _@system.a_ or _@system.b_, and
  slot A without one (*sysupdate*(8), ADR 0451); Spark says which:
  *spark: started slot a, @system.a*. When the kernel's command line names
  the startup image the system started from, *image=*_version_, as the
  boot manager's stub gives it (*dukovo-boot*(7)), and the slot's
  _startup/slot.env_ names another version, the startup files on the EFI
  system partition are not the slot's, as after a partition changed by
  hand, and Spark stops the start before any service runs: *spark: slot*
  _X_ *holds Dukovo* _a_*, but started from the startup image of Dukovo*
  _b_*; the startup files on the EFI system partition do not match the
  slot*. It restarts the machine 30 seconds later, and the start counts
  as not seen through, so that three of them bring Rescue (ADR 0460).
  A start with no *image=*, as GRUB's, or a slot that names no version,
  is not judged. With *fallback=*_slot_, the update
  in _slot_ never proved itself, and before anything reads the settings
  Spark puts back those from before it (ADR 0454): it keeps the failed
  attempt's as _@snapshots/update/settings-failed_ and makes _@settings_
  a snapshot of _@snapshots/update/settings_, a step at a time, so that a
  start cut short carries on at the next, and marks the update's folder
  _restored_. A root with no _@settings_, as such a cut can leave one,
  gets an empty one, which the defaults then fill. When *backup
  restore --machine* staged a whole machine in
  _@snapshots/machine-restore/staged_ (*backup*(8), ADR 0464), Spark
  then puts each subvolume it staged in the place of the one there,
  which it keeps, read-only, in _@snapshots/machine-restore/before-_*time*,
  writes the app registry and grants it carried into _@state_, and
  removes what was staged, each a step at a time as the settings are:
  *spark: the machine is as it was at* _time_. Spark mounts
  the root again to compress if it was not, as the root always does,
  then mounts the slot read-only on _/system_,
  _@settings_ on _/system/settings_, _@state_ on _/system/state_,
  _@applications_ on _/applications_, _@users_ on _/users_ and _@shared_
  on _/shared_, each as a directory of the mount at _/volumes/_*name*
  (the *bind* kind of *radix-files*(7)), tmpfs on _/system/live_, and
  _@snapshots_ read-only on _/snapshots_, the folder it makes for it,
  where *snap*(1) keeps the snapshots (ADR 0461); a root without
  _@snapshots_ starts all the same. _/snapshots_ is on every system,
  empty where nothing is mounted on it, as on the live system: snap's
  view reads it (ADR 0473), and a service is not started while a place
  of its view is missing.
  Then it turns on each swap partition of the disk that holds the root,
  as the installer makes one, the way systemd's gpt-auto-generator
  does; there is no fstab (ADR 0311). One whose first page does not end
  in *SWAPSPACE2*, as when another system's Linux hibernated into it, is
  left off, and Spark says why. Once the root is mounted it writes which
  root this is to _/system/live/spark/root_ (see *WHAT A SERVICE'S VIEW
  HOLDS*), and has the kernel give back the memory of the boot archive,
  from which nothing is read any more (ADR 0978).
  With no such disk, with *--no-volumes* or with *live*, it mounts the boot archive
  read-only on _/system_ and tmpfs on _/system/settings_, _/system/state_
  and _/system/live_, which the next boot starts without. Then it makes
  _/system/state/tmp_, for temporary files that are to outlive a
  restart. If any of this fails, it starts nothing.
. It makes the symbolic links with Unix's names, for Unix programs,
  scripts and people: _/bin_ and _/sbin_ to _system/commands_, _/usr_
  to _system_, _/etc_ to _system/settings_, _/var_ to _system/state_,
  _/run_ to _system/live_, _/dev_ to _devices_, _/proc_ to _processes_,
  _/sys_ to _kernel_, and _/system/state/run_ to _../live_. It writes the names
  of those in the root to _/.hidden_, and _run_ to _/system/state/.hidden_,
  so that listings leave them out (*radix-files*(7)). The boot archive
  holds _/system_'s own links, _bin_, _lib_ and _share_. A directory or
  link that Dukovo's root kept from the boot before is left as it is.
. It copies each default setting in
  _/system/resources/default-settings_ that _/system/settings_ lacks
  into it, with the directories it is in: the
  defaults the system ships, such as nano's _nanorc_ and the service
  files, which an administrator edits in _/system/settings_. A symbolic
  link stays one, as _resolv.conf_'s to *resolved*(8)'s file and
  _ssl/certs/ca-certificates.crt_'s to the root certificates
  (*dukovo-certificates*(7)) do. A file
  already there is not replaced by this. On Dukovo's root the first boot copies them all; with
  _/system/settings_ in memory, every boot does.
. At the first start of a new release from a slot, it brings the settings
  up to date (*SETTINGS AFTER AN UPDATE* below).
. It listens at _/system/live/spark/control_.
. With no program on the command line, as on a normal boot, it starts
  the services that _/system/settings/spark/services_ enables, the lowest
  *order* first. When the kernel's command line has *trial=*_N_, as the
  boot menu gives a try of *changes bisect* (ADR 0475, *changes*(1)),
  Spark first reads _/system/state/bisect/try-_*N*, the names of the
  services to leave out, one to a line, and holds them off as meant: they
  show stopped, with the reason *left out for try* _N_ *of changes
  bisect*, a service that requires one is not started either, and
  neither *service list --failed* nor the health check counts them. It
  says *spark: try* _N_ *of changes bisect: leaving out* _names_, or
  *nothing*. A file that is missing or cannot be read leaves nothing
  out, a name no service has is ignored, and without *trial=* the file is
  never read.
. With a program, it reads it from _/system_ and passes it the arguments
  after it. It starts the program in a process made for Spark, with 2
  MiB of memory from its pool, the capabilities every program gets, the
  root directory with the read, write and control rights in
  *SLOT_ROOT*, and an
  exit notification for itself (radix-rt's *spawn*); waits for it to
  exit and logs the exit code; then reaps it by deleting its
  capabilities, and checks that every page of the memory it gave came
  back to the pool.
. It supervises for good.

Its lines in the kernel log start with *spark:*, after the kernel's
*spark[*_thread_*]:* prefix:

```
spark: Spark v2 is process 1, moved by 0x10ae4974a000
spark: built the hierarchy of 9 directories and mounted 10 filesystems
spark: added 6 default settings to /system/settings
spark: listening at /system/live/spark/control
spark: 4 services in /system/settings/spark/services, 4 enabled
spark: started logd (/system/commands/logd) as process 12
spark: started consoled (/system/commands/consoled) as process 13
spark: started volumed (/system/commands/volumed) as process 14
spark: started diskhealth (/system/commands/diskhealth) as process 15
```

On Dukovo's root, as on a SATA disk written from the image, the
hierarchy line comes after the root's:

```
spark: /system is Dukovo's root on sda5, compressed (zstd)
spark: built the hierarchy of 9 directories and mounted 14 filesystems
```

and in a boot test that names a program:

```
spark: started /system/tests/hello as process 12
spark: process 12 (/system/tests/hello) exited with code 0x0
spark: reaped process 12; all of its memory came back
spark: nothing more to do; waiting
```

# SERVICES

A service is a program Spark starts at boot and keeps running. Each is
described by a file _/system/settings/spark/services/_*name*_.toml_, in
TOML, whose _name_, of 1 to 23 bytes, is the service's and its domain's;
*service.toml*(5) has its settings. The system's own come from
_/system/resources/default-settings/spark/services_; to turn one off,
set *enabled = false* in its file rather than removing it, or the next
boot brings it back. For example, _consoled.toml_:

```
service_version = 1
description = "Virtual consoles"
program = "/system/commands/consoled"
order = 10
restart = "on-failure"

[limits]
cpu_weight = 200
memory = "none"

[permissions]
runs-with-your-access = true
network.outbound = true
network.listen = ["1-65535"]
admin.network = true
admin.hardware = true
```

Spark reads a service's file at boot and again each time it starts the
service, and keeps a copy of each file that read in
_/system/state/spark/last-good_. A file that does not read never takes a
service down: Spark logs which line is wrong and why, once, and runs the
last copy that read; a service whose file never read is not started. A
file added since boot is read when *start* first names its service. An
old file, _name_*.service* with lines of _key_ *=* _value_ (ADR 0101),
is converted to _name_*.toml* with its comments, at boot before the
defaults are copied in, and kept as _name_*.service.old* (ADR 0216):

```
spark: converted /system/settings/spark/services/web.service to web.toml; the old file is web.service.old
spark: /system/settings/spark/services/web.toml: line 6: restart must be always, on-failure or never, not `sometimes`; it runs its last good copy
```

Spark starts each service as a POSIX program (*radix-posix*(7)) in a
domain of its own below *services*, which it makes the first time and
keeps for the restarts, with _/devices/null_ as its standard input, a pipe as
its standard output and error, _/_ as its working directory, and the
environment *PATH=/system/commands*, *HOME=/*, *TERM=dumb*, *LANG=C.UTF-8*
and *EDITOR=nano* with the file's *environment* over it, and
*SECRETS_DIRECTORY*, *CERTIFICATES_DIRECTORY* and *MOUNT_PLACES* when
its file names secrets, certificates or *files.mount*. Its root is a view of
the tree that holds what its file declares and what every service
reads (*service.toml*(5), ADR 0217), built at each start; one whose
file sets *runs-with-your-access* gets Spark's own root instead (see
*WHAT A SERVICE'S VIEW HOLDS*). It
copies what the service writes, line by line, to the kernel log, after the service's
name and a colon unless the line starts with them already, and keeps a
level the line starts with (*<3>* for an error, as systemd's services
write) in front, where the kernel takes it. *logd*(8) keeps these
lines in the system's log as the service's: the kernel marks each line
with the number of the process that wrote it, and only Spark's lines
name services.

A service's file may limit its domain (*[limits]* in *service.toml*(5),
ADR 0476): its CPU weight and memory, its disk I/O weight and rates, and
the threads it may have. Spark gives the domain these when it makes it and
again at each start, with *set_weight*, *set_limit*, *set_io* and
*set_threads* (*radix-resource-domain*(2)), so that an edit to the file
takes effect at the next start. A file that names no limit gets the
defaults: CPU and disk weight 100, no memory or rate limit, 4096 threads.
*open_files* is not the domain's but each process's: Spark sets the soft
and hard limit on the file descriptors of the program before it runs
(*start_limit*, *radix-process*(2)), and its children keep it. A service
that asks for memory past its limit is refused it, and one that tries to
make more threads than it may gets EAGAIN from *fork*; Spark logs a
service that its memory limit ended (see *MESSAGES*).

When a service ends, Spark logs how, and starts it again as its
*restart* says: after 0.1 seconds, and twice as long after each end in a
row that came less than 10 seconds after its start, up to 30 seconds. A
service that the out-of-memory policy stopped is logged as such, and
started again the same way. Processes a service started stay in its
domain; when the service's own process ends and some of them still
run, Spark stops the domain, as systemd ends a unit's control group, and
starts the service again only once the domain is empty:

```
spark: web (process 40) exited with code 0x1
spark: web left 2 threads behind; stopping its domain
spark: starting web again in 0.1 s
```

```
spark: consoled (process 12) was ended by signal 15
spark: starting consoled again in 0.1 s
spark: started consoled (/system/commands/consoled) as process 31
```

A service's file may name the services it requires, wants or starts
after, say when it is ready, give it a health check, and say after how
many failed starts in a row Spark gives up on it (*service.toml*(5),
ADR 0470). Spark wants every service that is turned on at boot, every
one a *start* request names, and those a wanted service requires or
wants, and starts each once those it names are ready or, for those it
only wants or starts after, have stopped; among those that may start at
once, by *order*. One that requires a service that is stopped, failed
or has no file does not start, and one whose requirement stops for good
is stopped; services that wait for each other never start. While a
service gets ready Spark looks every 0.1 s at what its file waits for:
a listening socket in _/processes/net/tcp_ and _tcp6_, a socket file,
its health check, or its end. It runs a running service's health check
as the service runs, and restarts it after so many failures in a row.
Each step is logged, and *service status* says why a service waits or
is not running:

```
spark: started db (/applications/commands/postgres) as process 52
spark: db is ready (listening on 5432) 1.4 s after its start
spark: started web (/applications/commands/nginx) as process 60
spark: web failed its health check (exited with code 0x7: connection refused)
spark: web failed its health check 3 times in a row; restarting it
spark: gave up on web after 5 failed starts in a row (the last: it failed its health check 3 times in a row (exited with code 0x7: connection refused)); `service web start` tries again
```

# SOCKETS SPARK HOLDS

A service file's *[[sockets]]* (*service.toml*(5)) are made by Spark and
not by the service (ADR 0477): TCP and UDP sockets of a port, and Unix
stream sockets in the service's live folder, each made with its
*backlog*. Spark makes them before it starts a service, at boot for every
enabled service before any starts, and holds them while the service is
enabled or started. A socket it cannot make, because the port is
taken, fails that service's start with why; the others go on.

It passes them as *sd_listen_fds*(3) does: the descriptors from 3, in the
file's order, then those of *files.mount*; *LISTEN_FDS* is how many,
*LISTEN_PID* the number of the process, which Spark knows before it
runs the program, and *LISTEN_FDNAMES* their names, separated by *:*.

A service of *start = "on-connection"* is not started at boot. Spark
watches its sockets, and the first connection or datagram starts it, with
that connection waiting in the backlog. Its state is *listening*, which
*service status* says as *waits for a connection on port 8080*. A stop
by request puts it back to waiting; *service disable* closes its sockets.

*restart*, a restart after a failure, and *stop --keep-sockets* keep the
sockets open. While no process accepts, a client waits for the next one
and is not refused. *stop* of a service that does not start on
connection closes them, so the port refuses, as one expects of a stopped
server.

A socket a bundle offers to others, in *provides* (*manifest.json*(5)),
is made in the provider's live folder, owned by root, with mode 0666 for
*"anyone"*, 0600 for *"system"*, and 0660 with the group
_ACCOUNT-socket_ for *"publisher"* and *"approved"*, which *bundled*(8)
gives to the bundles that use the socket. Its folder is open to look in,
0755. A service's *groups* are given to its process.

Spark never starts a second process before the first has ended: a program
that cannot take an inherited socket has a gap, which connections wait
out.

# CONTROL SOCKET

Spark listens at the Unix socket _/system/live/spark/control_. A request is one
line; Spark answers it with text and closes the connection, unless it
asked to wait (*--wait*, below). An answer
that starts with *ok:* or a status table is a success, one that starts
with *error:* a refusal. *shutdown*(8), *reboot*(8), *poweroff*(8),
*halt*(8) and *service*(8) are its clients. Spark logs each request
that changes something as a security event, with the number of the
process that asked, which the kernel gives (*socket_state*); *logd*(8)
keeps these in the audit log (ADR 0211), as it does the power button's
presses.

*poweroff* | *reboot* | *halt* [_seconds_] [*--force*]
	Shut down to that end, in _seconds_ (now by default). A later
	request replaces a pending one. With *--force*, Spark ends the
	machine at once, without stopping the services.

*cancel*
	Cancel a pending shutdown.

*status*
	A line per service, its fields by tabs: its name; *running*,
	*waiting* (to be started again, for the services it names, or to
	get ready, with its process number), *stopping* (it, or what it
	left behind, is ending), *stopped* (stopped, ended, done or given
	up on) or *disabled*; its process number or *-*; how often it was
	started again; the wait status of its last end, or *-*; its
	*restart*; its description. A pending shutdown adds a line *#*,
	*shutdown*, its end and the seconds left. Scripts read it; *show*
	says more.

*show* [_name_]
	A JSON document of every service, or of the one named, and of a
	pending shutdown, which *service*(8), *sysupdate*(8) and
	*bundled*(8) read: *show_version* (1; a client refuses a later
	one), *now_ms* (milliseconds since boot), *services*, *shutdown*
	(*end* and *in_seconds*, or *null*) and *trials*, the settings being
	tried (see *try*): each one's *id*, *files*, *services*, *user* and
	*left_ms*, the time until it is undone; and *undone*, the last eight
	trials undone since boot, each with its *id*, *why*, *at_ms* (on the
	clock *now_ms* reads) and *files*, the files Spark put back.
	Each service has
	its *name*, *description*, *enabled*, *order*, *restart*,
	*give_up_after*, *requires*, *wants*, *after* and *ready_when* from
	its file; its *state*: *stopped*, *disabled*, *pending* (waiting
	for those it names, in *waiting_for*), *starting* (running, not
	yet ready), *listening* (a service that starts on a connection, which
	waits for one with its sockets held), *running*, *done* (a setup step that ended as it
	should), *waiting* (to be started again), *stopping* or *failed*
	(given up on); its *pid* while starting or running; *since_ms*,
	*started_ms* and *ready_ms*; *ready_by_ms* while it is starting,
	the time by which it must be ready or its start has failed, and
	*retry_ms* while it is waiting to be started again, the time Spark
	starts it; *restarts*, and *failures* (failed starts in a row);
	*last_end* in words and *last_status*; *why* it is not running as
	asked, a clause after its name; *off_as_meant*, true when it is
	stopped as it is meant to be, which is no failure (the kernel left
	it none of the cards it drives, or Rescue or essentials leave it
	off, or a try of *changes bisect* leaves it out), and *why* then
	says why; *started_by*
	(*boot*, *a request*, or the service that requires or wants it);
	*health* (*state*: *unknown*, *passing* or *failing*, *failures*,
	*restart_after*, the failed checks in a row after which Spark
	restarts it, *last_failure* and *checked_ms*) when its file has a
	check; *container*, for a service whose file has a *[container]*
	table, an object of *image*, its reference, and *ports*, the ports
	it publishes as *publish* writes them (*"8080:80"*,
	*"127.0.0.1:53:53/udp"*), and *null* for any other service;
	*complaint*, what is wrong with its file while it runs its
	last good copy; *cause*, the service its *why* names, when it names one
	(a requirement that stopped, failed, was given up on, is off or
	has no file); *last_line*, the last line its output wrote, up to
	200 bytes, kept from its end to its next start; *last_request*
	(*verb*, *user* and *process* numbers, *ms*), the last start, stop
	or restart a request asked of it; and *holds*, what its view gives
	it beyond what every service reads: *whole_tree* (it runs with
	Spark's access), *account*, *reads*, *changes*, *mounts*,
*devices* (*disks* or *efi-system*, the one class of _/devices_ it
	holds, and *devices_write* if it may write them),
	*root_subvolumes* (the names at the top of the root it holds),
	*every_process* (its file names _/processes_), *secrets*,
	*listen* (ports and ranges as *"80"* or
	*"8000-8010"*), *outbound*, *admin* (the rights it has, as
	*network*), *names*, *cards* (the PCI addresses it drives),
	*memory_bytes*, *cpu_weight*, *io_weight*, *io_read*, *io_write*,
	*io_read_ops* and *io_write_ops* (the bytes and requests it may read
	or write a second, or *null*), *threads* and *open_files* (or
	*null*). In the answer for one name, and once Spark has made its
	domain, a service also has *usage*, what the domain has used and been
	held to since Spark made it: *memory_bytes* and *memory_peak_bytes*,
	*memory_refused*, the charges its memory limit refused,
	*stopped_at_limit*, true when its last end was a stop at the memory
	limit, *threads*, *read_bytes* and *written_bytes*, and *waited_ms*
	and *held_ms*, the time its requests waited for a disk and the time
	its rates held them (*radix-resource-domain*(2)'s *usage* and *io*).
	A field may be *null* or left out where it does not
	apply, and later versions of Spark may add fields, which clients
	pass over. A name Spark does not know answers *error: no service
	is called* _name_.

*start* | *stop* | *restart* _name_
	Start a service, stop one and keep it stopped until it is started
	again, or stop one and start it again, whatever its *restart*
	says. Stopping sends it the signal of its *[stop]*, SIGTERM unless
	its file says another (ADR 0477); one that has not ended within
	the *[stop]*'s *timeout*, 5 seconds unless its file says another,
	has its domain stopped, as systemd sends SIGKILL after
	TimeoutStopSec. Starting reads its file again, and those of the
	services it requires or wants; *start* of a service whose file was
	added since boot reads it then, and answers with what is wrong with
	it if it does not read. A service that does not run and whose file
	is gone does not start: *start* and *restart* answer *error: no
	service is called* _name_, and a service that requires it does not
	start either. *start* starts those it requires and wants
	first, and answers with what it waits for (*ok: web starts once db
	is ready*) or why it cannot start (*error: could not start web: it
	requires db, which has no service file*); on a service Spark gave
	up on, it starts afresh. *stop* stops those that require it too,
	and names them.

*stop* _name_ *--keep-sockets*
	The same stop, but Spark keeps the service's sockets open (see
	SOCKETS SPARK HOLDS), so connections wait in the backlog and none is
	refused. *bundled*(8) stops a bundle's services so for an update,
	and with a plain *stop* when it removes the bundle. The answer may
	end in *; Spark keeps its sockets open*.

*start* | *stop* | *restart* _name_ *--wait*
	The same, and a watch (ADR 0471): once Spark has answered, the
	connection stays open, and Spark writes to it each of its log
	lines about the service and those the request reaches, as it says
	them (*spark:* and the line, as the log has it), then a last line
	once the service has settled. For *start* and *restart*, the
	reach is the service and every one it requires, wants or starts
	after, at any depth; it has settled when it is ready (*ok:* _name_
	*is ready, as process* _n_), is a setup step that is done, or ran
	and ended well; or when a start of it or of one it waits for failed,
	was refused or was given up on (*error:* and why, with the last
	line the failed program wrote, and when Spark tries again). For
	*stop*, the reach is the service and every one that requires it;
	it has settled when they have all ended (*ok:* _name_ *is
	stopped*). Each of these comes within the ready timeouts and the
	5 s stop wait, so a watch ends; 15 minutes is its limit all the
	same (*ok: still waiting*). Four watches run at once at most, so
	that other requests find room; a fifth request that asks to wait
	is answered as one that does not, with *not watched: 4 watches
	already* at the end of its answer. A watch whose reader has gone,
	or has left 64 KiB unread, is closed; the request goes on.
	*service*(8) asks this way unless told *--no-wait*.

*start* _name_ *--by timer*
	A start that *timerd*(8) asks for at a time of the service's
	*[timer]* (ADR 0478). Spark starts the service as it does for
	*start*, as for one that something wanted "by its timer". A timer
	does not enable a service, and boot leaves a service with a timer
	off: *timerd*(8) starts the ones that are enabled, at their times.

*start* _name_ *--as-at-boot*
	The start that *service enable* asks for: an enabled service that is
	not running is treated as at boot. One of *start = "on-connection"*
	waits for a connection at its sockets, and the first connection
	starts it (ADR 0477); the answer is *ok:* _name_ *waits for a
	connection*. One with a *[timer]* is left off for *timerd*(8) to
	start at its times (ADR 0478); the answer is *ok:* _name_ *is left
	for its timer*. Any other service starts as it does for *start*.

*reopen* _name_
	Have a service open its log files again, as its file's *logs.reopen*
	says (*service.toml*(5)): send it that signal, restart it, or do
	nothing for a service that opens its file for each line. *logturn*(8)
	asks it once it has renamed a service's files. A service that is not
	running is answered *ok*, since it opens its files as it starts; one
	whose file has no *[logs]* is an error. The request is in the audit
	log with the process that asked.

*reload* _name_
	Send a running service SIGHUP, which asks a service that reads
	its settings to read them again (consoled reads its keyboard
	layout's, *consoled*(8)), as systemd's ExecReload does.

*try* _id_ _seconds_ *file=*_path_... [*restart=*_name_...] [*reload=*_name_...]
	Try a change to settings with an undo (ADR 0472). Spark keeps a
	copy of each file named, with its mode, owner and group, before the
	change is written; then, unless *keep* _id_ comes within _seconds_
	(10 to 3600), it puts each copy back over its file, removes each
	file that was not there, restarts each *restart* service that ran
	when the trial began and stops the others, and asks each *reload*
	service to reload. A *restart* or *reload* service that fails to
	start, or fails its health check, with the change undoes it at once.
	So does a start of the machine before it was kept: Spark undoes it
	before it reads any service's file, so a change that hangs the
	machine or cuts it off is undone by a power cut. The files are
	beneath _/system/settings_, at most 16 of them and 1 MiB each, by
	plain paths of letters, digits, *-*, *\_*, *.* and *@*, none
	starting with *.*; a file that is a link, or beneath one, is
	refused. Four trials run at once at most, and a file is in one at
	a time. The copies are in _/system/state/spark/trials/_*id*, which
	only root reads. *service try* begins one as *service.*_name_;
	the web console's network and firewall pages begin their own. Spark
	logs each trial's beginning, keeping and undoing in the audit log.
	Rescue begins none.

*keep* _id_
	Keep the change trial _id_ is trying: Spark drops its copies.

*undo* _id_
	Undo trial _id_ now, as when its time is up; the answer says what
	was put back and restarted.
*certificate* _name_
	Certificate _name_ has changed in *certd*(8)'s keeping: copy it
	again for each running service whose file names it, and send each
	SIGHUP, at most one in 10 seconds (*service.toml*(5),
	CERTIFICATES). Answers *ok:* _name_ *copied for* _N_ *services*, or
	*error:* with the services it could not copy it for, each of which
	keeps the copy it had. *cert*(8) asks it after it adds, replaces or
	remakes one.

*hooks* *before* | *after*
	Run the *before* or *after* backup hook of every running service
	that has one (*service.toml*(5)), one at a time, by *order* (the
	highest first for *after*), each as its service runs and stopped
	at its time limit; then answer with a line for each, *ok:* _name_
	or *failed:* _name_*:* _why_. *backup*(8) asks it around the
	snapshots of a round of backups (ADR 0463). One set of hooks runs
	at a time.

*run* _service_ _program_ [_argument_...]
	Run _program_, an absolute path, once with the _arguments_ as a
	process of _service_'s own, as its health checks run: in its
	resource domain and view, as its account, with its environment and
	_/devices/null_ as its input. Answer once it ends with *ran* _code_,
	the code as a shell gives it, or *stopped* when it ran past 30
	seconds and was killed, then the first 256 KiB of what it wrote. A
	service with no account of its own, or one with *names* or
	*runs-with-your-access*, is refused. The file of a service that does
	not run is read again first, and one whose file is gone is refused.
	One program runs so at a time;
	another request meanwhile is answered *error:* and asks again.
	*website*(8) has nginx check its settings so (ADR 0569), and
	*containers*(1) has Podman read the store of a container service with
	an account (ADR 1156).

# CERTD'S SOCKET

certd does not hold the control socket, which could stop any service or
the machine. Spark listens for it at _/system/live/spark/certd/socket_
too, whose folder certd's view holds read-only (ADR 0512). It answers
*certificate* _name_ alone, as the control socket does, and only from
certd's running process, by the number the kernel gives
(*socket_state*); any other process is answered *error: only certd asks
through this socket*, and the attempt is logged as a security event.
One of its connections is served at a time, beside the control
socket's.

# READ SOCKET

Anyone may ask Spark what it knows, as Linux's *systemctl status*
answers any user. Spark listens at _/system/live/spark/read_ too, mode
0666, as *logd*(8)'s query socket is. It answers *status* and
*show* [_name_] as the control socket does, and any other request with
*error: the read socket answers status and show*; those go to the
control socket, which only root may write to. *service*(8) reads
through it, so that *service list* and *service* _name_ *status* work
for everyone, and so does the web console, whose reads run as the
person signed in (ADR 0515). Four of its connections are served at a
time, apart from the control socket's, so that a user who keeps them
busy keeps no one out of the control socket.

What a service's own output said is root's, as its records in the log
are: for anyone else, *show* leaves out each service's *last_line* and
its health check's *last_failure*.

Spark reads what certd keeps trusting nothing in it: a certificate's
name must be a symbolic link to one of its own generations in certd's
folder, and its two files regular files of 64 KiB or less, none a link.
Anything else keeps the services that name it from starting, with the
reason.

# POWER SOCKET

Spark holds the kernel's *power* capability, so every sleep of the machine
goes through it (ADR 1182), and it says here that the machine is about to
shut down (ADR 1129). It listens at _/system/live/spark/power_, mode
0666. A client writes one request on a line of its own, and some
connections stay open after the answer. *power*(8) and *sessiond*(8) are
its clients. A refusal is a line that begins *error:*.

*sleep* [*for=*_SECONDS_] [*idle*]
	Root's and sessiond's. Spark tells every watcher, waits until each
	is ready, for 5 seconds at the most, puts the machine to sleep and,
	once it is awake, answers *ok: woke* _REASON_ _SECONDS_. _REASON_ is
	*timer*, *power-button*, *lid*, *key*, *battery* or *system*. With
	*for* it wakes by itself after so long. *idle* says that nobody asked
	for it: it is refused while an *awake* is out, or while Spark runs a
	hook or a program for a request. The sleep is called off if the
	connection closes before the machine sleeps.

*watch* [*button*]
	Root's and sessiond's. The connection stays open and hears *sleep*
	before the machine sleeps, and *woke* _REASON_ _SECONDS_ after, or
	*woke* alone if the machine did not sleep. It answers *sleep* with
	*ready*, or with *ready low=*_PERCENT_ to have the machine wake when
	no battery has more than so much left and no charger is plugged in.
	It hears *shut-down* as a shutdown, restart or halt begins, and
	answers *ready* to that as well (*SHUTTING DOWN*). With *button* it hears *button* for each press of the power
	button, and answers *taken* if it deals with it. If it does not
	within 3 seconds, Spark shuts the machine down as it does when
	nobody watches. The last that asked for them hears the presses.

*awake* _WHO_*:* _WHY_
	Anyone's. Answered *ok:*, and as long as the connection is open the
	machine does not go to sleep by itself. _WHO_ is up to 64 bytes and
	_WHY_ up to 200.

*status*
	Anyone's. One line of JSON: who keeps the machine awake, and how it
	last slept (*power*(8), *--json*).

24 connections are served at once. Those that are neither root's nor
sessiond's may take 16 of them, and one user 4, so that nobody keeps the
sign-in out.

Spark logs *spark: awake after* _N_ *s of sleep, woken by* _WHAT_, who keeps
the machine awake and since when no longer, and each sleep that did not
come, with the reason. Who asked for a sleep is in the audit.

# SHUTTING DOWN

When a shutdown is due, Spark first tells the kernel it has begun
(*radix-power*(2)'s *begin_shutdown*), so that the kernel log goes out
from then on on every serial console that carries it, also one where a
sign-in from *serial-console*(8) holds the line, as a server's BMC
console does. It then tells the watchers of its power socket (*POWER
SOCKET*) *shut-down*, and waits for 10 seconds at the most until each is
ready, while every service still runs. *sessiond*(8), which watches, has the
programs of the people at the screens keep their work and signs the people
out. A shutdown that has come this far is not called off.

Spark then stops the services in groups by their
stop rank, the highest first: a service's *order*, raised above the
rank of each service it requires, wants or starts after, so that it
stops before them. It sends each in the group SIGTERM, waits up to 5
seconds for them to end, then stops the domains of those that did not
(*radix-resource-domain*(2)'s *stop*, which ends every process in one)
and waits a second more. Once no service runs, it stops every service's
domain, for whatever they left behind, and calls the power capability.
The kernel writes back every filesystem's changes and gives the screen
back to its log, then powers the machine off through ACPI, restarts it,
or halts its processors (*radix-power*(2)):

```
spark: asked to power off the machine, by process 41
spark: shutting down to power off: stopping 4 services
spark: diskhealth (process 15) was ended by signal 15
spark: volumed (process 14) was ended by signal 15
spark: consoled (process 13) was ended by signal 15
spark: logd (process 12) exited with code 0x0
spark: every service has stopped
Power: `spark` asked to power off the machine; syncing the filesystems
```

A machine the kernel cannot power off, with no ACPI, is halted instead.

Pressing the machine's power button, where the kernel hears it (an ACPI
power button that is a fixed feature; *radix-power*(2)'s
*notify_button*), starts a shutdown to power off at once, as *poweroff*
does; one set for later is moved to now, and a press while shutting down
changes nothing:

```
Power: the power button was pressed
spark: the power button was pressed; powering off the machine
spark: shutting down to power off: stopping 4 services
```

Where the kernel cannot hear it, the firmware keeps the button.

The host of a virtual machine shuts it down by pressing the button for
it (Hyper-V's shutdown service, VMware's Shut Down Guest). VMware's
Restart Guest, which the kernel tells of through another notification
(*radix-power*(2)'s *notify_restart*, *vmware*(4)), starts a shutdown to
restart at once, as *reboot* does, in the same way:

```
Power: the host asks the machine to restart; Spark is asked to restart it
spark: the host asks for a restart; restarting the machine
```

# WATCHDOG

Once it supervises, Spark starts the machine's hardware watchdog, where
the kernel drives one (QEMU's i6300esb, the TCO timer of an Intel
chipset from the ICH9 on, or the watchdog of an AMD FCH;
*radix-power*(2)'s *start_watchdog*), with a timeout of 60
seconds, and pets it every third of that from its loop. If Spark stops
responding, or the kernel stops running it, the watchdog restarts the
machine, as systemd's *RuntimeWatchdogSec* does; the next boot says so:

```
Watchdog: the Intel 6300ESB watchdog restarted the machine: the boot before this one hung
Watchdog: `spark` started the Intel 6300ESB watchdog: the machine restarts unless petted every 60 s
spark: the watchdog restarted the machine: the last boot stopped responding
```

Powering off or restarting gives the watchdog its longest timeout, up to
ten minutes, while the kernel writes the filesystems back, and gives it anew
whenever a disk finishes a request; halting stops it. *watchdog*(8) shows
its state. The kernel itself ends a machine whose power-off, restart or halt
hangs, once nothing has been at work for 90 seconds and it has logged where
each thread waits (*radix-debug*(7)).

# POSIX PROGRAMS

With *--posix* as its first argument, Spark runs the program after it as
a POSIX program (*radix-posix*(7)): it makes a process for it, gives it
the root directory, the random source and the kernel log, and a new
pseudo-terminal from _/devices/ptmx_ as descriptors 0, 1 and 2, then starts
it with *exec* as its own child, with the environment *PATH=/system/commands*,
*HOME=/*, *TERM=dumb*, *LANG=C.UTF-8* and *EDITOR=nano* and _/_ as its
working directory. It copies what the program writes to the terminal to the
kernel log, line by line, waits for the program with *wait*, and logs how
it ended:

```
spark: started /system/tests/posix/run as process 14, on a pseudo-terminal
posix: hello passed
...
posix: 20 of 20 tests passed
spark: process 14 (/system/tests/posix/run) exited with code 0x0
```

The lines the program writes come without Spark's *spark:* prefix.

A POSIX program and its children may *fork* and *exec* freely; Spark
waits only for the one it started. The *posix* boot test (*ob*(1))
boots with *-- --posix /system/tests/posix/run*. A shutdown sends the
program SIGTERM along with the first group of services.

# THE NETWORK

The kernel gives Spark a network capability for all of the network's
65,536 ports, with the rights to connect out, to listen and to set the
interfaces up (*radix-network*(2), ADRs 0183 and 0190). With *--network* before the program,
with or without *--posix*, Spark gives the program it starts that
capability too, in _SLOT_NETWORK_ (*radix-startup*(2)); a program
started without it cannot use the network at all. The *sockets* boot
test (*ob*(1)) boots with *-- --network /system/tests/sockets virtio*.

A service gets only what its file asks for, derived from that
capability: with *network.outbound*, one with the send right for every
port, for each range of *network.listen*, one with the receive and
inbound rights for those ports, so that other machines reach the
service there through the firewall (*firewall*(8), ADR 0334), and with
*admin.network* one with only the control
right, which sets the interfaces' addresses and routers, in the slots
from _SLOT_NETWORK_, in that order. Each keeps the copy and transfer
rights, so the service's children get them through *fork* and *exec*.
A service that asks for none cannot use the network at all; the C
library's calls fail with EACCES (*radix-posix*(7)). *consoled*(8)'s
file asks for all three, so that root's shells may connect, listen and
run *ip*(8), as root may on Linux.

The kernel gives Spark the firewall capability too, with the read and
control rights (*radix-firewall*(2)). A service whose file says
*admin.firewall = true* gets a copy in _SLOT_FIREWALL_, with the copy
and transfer rights: the *firewall* service's does, to load the rules
at boot, and *authd*(8)'s, to hand it to an administrator's command
inside *elevate*(8). With *--firewall* before a POSIX program, Spark
gives the program it starts a copy, as the *network-pair* boot test
needs to run *firewall*(8).

# THE PLATFORM

The kernel gives Spark the platform capability, with the rights to ask
and to change: the fans' duties and curves, the LEDs and the ARGB
header that the machine's embedded controller keeps
(*radix-platform*(2), ADR 0208). A service whose file says
*admin.hardware = true* gets a copy in _SLOT_PLATFORM_
(*radix-startup*(2)), with the copy and transfer rights, so that its
children get it through *fork* and *exec*: *consoled*(8)'s does, so that
root's shells may run *ectool*(8) when the consoles have no sign-in. The
sessions of people who sign in are *authd*(8)'s children, not
consoled's, and do not get it; authd's file asks for it too, and authd
hands it to an administrator's command inside *elevate*(8). A service
that does not ask cannot
change them; the hardware monitor's files under _/kernel/class/hwmon_
still show the fans and sensors to everyone (*radix-sysfs*(5)).

A service whose file says *admin.hardware-read = true* gets the copy
with the right to ask and not the right to change: it reads the
firmware's SMBIOS tables and variables and the fan curves, as
*reportd*(8)'s does. With both settings, *admin.hardware* holds.

# THE KERNEL'S SETTINGS

The kernel gives Spark the kernel settings capability, with the rights to
read the settings and to change them (*radix-kernel-settings*(2), ADR
0476). A service whose file says *admin.tune = true* gets a copy in
_SLOT_SETTINGS_ (*radix-startup*(2)), with the copy and transfer rights.
Only the files of the services *tune* and *tune-battery* ask, to give the
kernel the performance profile an administrator chose, or the one for a low
battery (*tune*(8)); every setting's value is
readable by everyone in _/kernel/settings_ (*radix-sysfs*(5)). A service
that does not ask cannot change them.

# MEMORY FOR JIT COMPILERS

The kernel gives Spark the jit capability (*radix-jit*(2), ADR 0624),
with which a process lets another, one it may control, map private
memory that is writable and executable at once, as JavaScript engines
and other compilers that run as they compile need (*memory.jit*). A
service whose file says *memory.jit = true* gets a copy in _SLOT_JIT_
(*radix-startup*(2)), with the copy and transfer rights; holding it does
not give the service memory.jit itself. Only *authd*(8)'s file asks: it
puts the capability in each sign-in session, where *bundle*(1)'s *run*
gives memory.jit to the apps whose bundle was granted it, and *linux*(1)'s
*run --allow-jit* to the Linux program it starts. With *--jit* before a
POSIX program, Spark gives the program it starts a copy, as the *posix*
boot test needs to check *confine* (*radix-process*(2)).

# DEVICES

The kernel gives Spark the root device capability, which lists the PCI
cards the kernel left for driver programs and opens them, one holder at
a time (*radix-device*(2), ADR 0198): with *e1000=program*
(*dukovo-boot*(7)), the e1000 and e1000e cards that an IOMMU confines.
A service whose file names cards in *devices.pci* (*service.toml*(5))
gets a capability to each card that one names, at most 4, in
_SLOT_DEVICE_ and the slots after it (*radix-startup*(2)), with the
read and control rights only. Spark opens each card for the service and
keeps no copy, so the card is open only while the service holds it:
when the service ends, the kernel stops the card, and Spark's next start
of the service opens it again, the kernel waiting for a card that is
still stopping. A service whose file names cards of which the kernel
left none, as when the kernel drives them itself, is not started:

```
spark: not starting e1000d: the kernel left it none of the cards it drives
```

Under the kernel's lockdown (Secure Boot is on, *dukovo-boot*(7),
*LOCKDOWN*) cards go only to the system's own drivers, since a driver
reaches its card's registers and the card reaches the machine's memory
where the IOMMU allows. Spark reads _/kernel/security/lockdown_
(*radix-sysfs*(5)) when it starts. A service whose file names cards is
given them only if it runs a program under _/system_ and names no
*account* (*service.toml*(5)); any other is not started, however its cards are named, and
Spark says so, and keeps the service off as it does one with no card
to drive:

```
spark: not starting e1000d: Secure Boot is on: only the system's own drivers may drive a card
```

The same line is in the audit log (*logd*(8)), as the other refusals of
Spark's are. A service that names no cards is not affected, and neither is
a machine that started with Secure Boot off.

# WHAT A SERVICE'S VIEW HOLDS

Beyond the places its file names, a view holds what its file asks of
three kinds of thing that the tree keeps whole (ADR 0473):

*Disks.* *files.disks* gives a service every disk and partition at
_/devices_, as they come and go, with the four devices every service
has and nothing else of _/devices_; *files.efi-system*, the EFI system
partitions alone, found by their partition type. Each is read-only or
read-write. A view without them has only the four devices, and the
memory every service shares or makes (_/devices/shm_,
_/devices/memory_).

*Processes.* A service's _/processes_ lists its own processes and those
of the domains below its own, and no other: not Spark, not another
service. It has the same files as any _/processes_ (*radix-proc*(5)). A
file that names _/processes_ with *files.read*, or sets
*runs-with-your-access*, has every process, which a service that finds
another's, as *sysupdate*(8) finds the one that holds the update lock,
needs.

*The root's own names.* *files.root-subvolumes* attaches the top of the
root's Btrfs at _/volumes/_*disk*, read-write, with only the names the
file gives, such as _@snapshots_, and no other: nothing else can be
made, removed or renamed to there (*radix-directory*(2)). A system with
no root on a disk, as the live system and Rescue are, has no such top,
and the view none.

Which disk is the root is in _/system/live/spark/root_, which Spark
writes once the root is mounted, three lines of words:

```
disk sda2
uuid 0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0
partitions sda2 sdb1
```

*disk* is where the root is mounted, _/volumes/_*disk*; *uuid* is its
Btrfs's, as the kernel's command line names it; *partitions* are every
partition, or whole disk, the Btrfs is on, at most 64. The updater and
the services that hold the root's subvolumes read it where they
needed to read a disk raw before, and a service names it with
*files.read* to read it; *show* gives each service's holds
(*holds* above), and *service status* says them in words
(*service*(8)).

# CONTAINER SERVICES

A service file with a *[container]* (*service.toml*(5), ADR 0646) runs a
container. Spark runs the Podman bundle's program,
_/applications/io.podman.podman/bin/podman_, in the foreground, with the
arguments that *service status* shows as the service's *Runs* line
(*service*(8)): the service's process is Podman, and the container's
output is the service's log. The program in the bundle's folder is run,
not the *podman* command, which asks *bundled*(8) and the person first.
On a machine without the Podman bundle installed for everyone, Spark
does not start the service, says so once, and marks it failed until it
is started again:

```
spark: could not start web: install Podman for everyone (bundle install io.podman.podman --for-everyone)
```

Spark makes the service's state folder,
_/system/state/services/_*name*, with a _tmp_ folder in it, and its live
folder, which no other container service shares:
_/system/live/containers/services/_*name*, or, for a service with an
*account*, the folder *name* in the _containers_ folder of the account's
live folder, _/system/live/services/_*account*. Each is the account's, and
its view holds both read-write. A folder is made, and given to the
account, only when it is not there. _/system/state/services_ itself is
root's with mode 0755, which Spark gives it at each start, so that an
account reaches its folder there whoever made it. With an account the view holds the
account's live folder, which holds the service's own and which every
service of the account shares, in place of the service's own. Podman
keeps its images, containers and volumes in _STATE/storage_, writes an
image it pulls or loads to _STATE/tmp_ first (*TMPDIR*, as _/tmp_ is in
memory), and keeps what goes at shutdown in _LIVE/storage_ and
_LIVE/libpod_. Beside them the view holds the Podman bundle's folder,
read-only, and _/devices/fuse_, through which linuxd serves a container's
_/proc_ and _/sys_. It holds no terminal: Hull mounts an empty folder at
a container's _/dev/pts_. A service without an account holds the places
that root's containers share too, read-write: the run folder of root's
networks, _/system/live/containers/networks_, whose database of addresses
keeps two containers from being given one; and _/system/live/lock_, where
Podman takes the networks' lock. Hull keeps root's state in
_/system/state/hull_, the folder of every root container on the machine,
so a service without an account holds its own folder there instead,
_LIVE/hull_, which Spark attaches at _/system/state/hull_: Hull keeps the
service's containers in it, and Podman's cleanup, which passes Hull no
*--root*, finds them. Hull, hull-monitor, linuxd, hull-network and
hull-dns are in _/system/commands_, and _/etc/containers_ is in
_/system/settings_, which every view holds. A place the file names that
is one of these is held once, changeable if either asks to change it;
one within one of these or holding one is refused, by *service check* and
by Spark, with both places and what the container's is for.

The service gets its own domain in _SLOT_DOMAIN_ with the write right,
as a person's session has theirs (*radix-resource-domain*(2), ADR 0630),
which makes domains below it and changes nothing of it: Hull makes each
container's domain there, so a container counts against the service's
limits and ends with it. It gets no network capability its file does
not give: Podman publishes the container's ports with those of
*network.listen*, so other machines reach a published port through the
firewall as they would a port the service listened on (ADR 0334). A
published port may be in any range *network.listen* gives: the kernel
takes a container's rights from all of them.

With an *account*, Podman runs as the account, rootless: Spark sets
*HOME* to the state folder, where Podman keeps its _.config_, which it
must own, and *XDG_RUNTIME_DIR* to the account's live folder, where Podman
keeps the address database of the networks, which all of the account's
Podmans share. Without an account, it acts for root, as any service
without an account does.

*service stop* sends *stop.signal* to Podman, which passes it to the
container. Foreground *podman run* enforces no timeout: *--stop-timeout*,
the same number as *stop.timeout*, applies to *podman stop*, which Spark
does not run. Spark waits *stop.timeout* and 10 seconds more before it
ends the service's domain. The 10 seconds help a container that ends
within *stop.timeout*, which Podman takes off its network and removes,
each a program of its own. A container that ignores its signal is ended
with the service's domain after the whole wait, and the next start's
*--replace* removes what remained; its address in the networks' database
stays taken until then. *service status* says the whole wait.

Podman's database keeps the folders of its first run, and refuses a
later run that names others. To load an image for a service without an
account, as for *pull = "never"*, run *podman* as root with the
options before *run* on its *Runs* line:

```
podman --root /system/state/services/web/storage --runroot /system/live/containers/services/web/storage --tmpdir /system/live/containers/services/web/libpod load -i nginx.tar
```

The same options before *ps* list the service's container, which lives in
its own storage and which a plain *podman ps* does not show.

# NAMES

Spark acts for root, and its root directory has the bypass right, which
passes the owners and modes of files (*radix-names*(2), ADR 0214). The
program it starts from its command line acts for root too, with that
right on the root it gives it. A service acts for root without it, in
its view, unless its file sets *runs-with-your-access*
(*service.toml*(5)). A service whose file sets *names = true* gets a
copy of the names capability, as the descriptor after its mounts, with
*NAMES_DESCRIPTOR* naming it: *authd*(8)'s does, to start the sessions
of the people who sign in, acting for them (ADR 0250); no other
service's should. With *--names* before the
program, a POSIX program gets the names capability as its descriptor 3,
as the *principals* boot test (*ob*(1)) needs to start processes for
other users: *-- --posix --names /system/tests/posix/principals*.

# EXAMPLES

Boot the default image in QEMU, where Spark starts the services and
consoled shows a shell on the screen (*consoled*(8)):

	./ob run

Start the test program with arguments instead, with no other kernel
flags:

	./ob run --cmdline "-- /system/tests/hello one two"

Start it and the services too:

	./ob run --cmdline "-- --services /system/tests/hello"

See what Spark supervises, restart a service, and turn the machine off
in five minutes:

	service --status-all++
service consoled restart++
shutdown +5

The *consoles* boot test boots with no program, types on tty1 and tty2,
restarts consoled with *service*(8) and powers the machine off with
*poweroff*(8).

The *spark* boot test (see *ob*(1)) boots with the command line
*lockdep -- /system/tests/hello one two* under UEFI and checks each of
the lines above.

With disks, Spark logs a line for each volume it mounts. The *storage*
boot test gives QEMU four FAT disks (FAT12, FAT16, FAT32, and one with an
MBR partition), has _/system/tests/storage_ write to each, and checks
everything after a reboot:

```
spark: mounted the FAT filesystem of vda at /volumes/vda
spark: mounted the FAT filesystem of vdb at /volumes/vdb
spark: mounted the FAT filesystem of vdc at /volumes/vdc
spark: mounted the FAT filesystem of vdd1 at /volumes/vdd1
spark: started /system/tests/storage as process 2
```

Boot QEMU with a disk image of your own, formatted with *mkfs.fat*, and
find it at _/volumes/vda_:

	./ob run -- -drive file=disk.img,if=none,id=d0,format=raw -device virtio-blk-pci,drive=d0

# SETTINGS AFTER AN UPDATE

The first start of a release brings the settings that an older one left up
to date with it, before any service starts (ADR 1362):

- A default setting that nobody edited becomes this release's. It is one
  that says what an earlier release shipped, which
  _/system/settings/spark/shipped_ records, and
  _/system/resources/earlier-settings_ for releases of before the record.
- An edited service file (*service.toml*(5)) keeps each change, a right
  taken away included, and says what this release says for the rest. So it
  gets the rights that the release ships for the service, less those that
  were taken away and with those that were added by hand, and no others.
  One that names another program, account or container is left as it is.
  Override files are kept the same way.
- Any other edited setting stays as it is, and so does a link.

Beside an edited file, _name_*.before* is what the file was, and
_name_*.default* is what the release ships. The sign-in screens and an
alert name each such file. The log has a line of how many files changed:

```
spark: brought the settings up to date with this release: 13 changed; edited ones to look at: 1
```

Each file is replaced whole, and a start that was cut short is made up for
at the next.

# FILES

_/boot/bootfs_
	The boot archive in the boot image: a ustar file with
	_/system/commands/spark_ and the programs it starts.

_/system/commands/spark_
	Spark, in the boot archive.

_/system/startup/archive_
	An installed system's startup archive, in its slot: Spark and the
	directories it mounts on, which GRUB loads with the kernel,
	_/system/startup/radix_ (ADR 0307).

_/system/settings/spark/services/_*name*_.service_
	The services (see *SERVICES*); the system's own come from
	_/system/resources/default-settings/spark/services_.

_/system/live/spark/control_
	The control socket (see *CONTROL SOCKET*).

_/system/live/spark/read_
	The read socket (see *READ SOCKET*).

_/system/live/spark/power_
	The power socket (see *POWER SOCKET*).

_/system/live/spark/root_
	Which root this is: its disk, UUID and partitions (see *WHAT A
	SERVICE'S VIEW HOLDS*). Not there on the live system or in Rescue.

_/system/state/spark/trials/_*id*
	A trial's copies of the files it keeps, by number, and its record,
	_trial_ (see *try*).
_/system/live/spark/certd/socket_
	certd's socket (see *CERTD'S SOCKET*).

_/system/live/certificates/_*name*
	Service _name_'s copies of the certificates its file names.

_/system/state/services/_*name*
	Container service _name_'s state: Podman's storage, and the large
	files it writes as it pulls an image (see *CONTAINER SERVICES*).

_/system/state/bisect/try-_*N*
	The services try *N* of *changes bisect* leaves out, one name to a
	line; read only when the kernel's command line says *trial=*_N_.

_/system/tests/hello_
	A test program for the boot tests. It prints its process number,
	its arguments and how far it was moved, fills its heap, and exits
	with 0.

_/system/tests/storage_
	The *storage* boot test's program: *storage write* writes files to
	every volume and checks _/tmp_, _/dev_, _/proc_ and _/sys_;
	*storage check* reads them back after a reboot.

_/system/tests/posix/run_
	The *posix* boot test's runner, which Spark runs with *--posix*: it
	runs the POSIX test programs beside it (*radix-posix*(7)).

_/volumes/_*name*
	Where each disk's FAT filesystem is mounted.

# DIAGNOSTICS

*Init: the boot loader loaded no `bootfs` module, so nothing starts*
	The boot image has no boot archive; the kernel stays at its prompt.

*Init:* _path_ *is not in the boot archive*
	*init=* names a file the archive does not have.

*Init:* _path_ *is packed in the boot archive, which the first program cannot be*
	*init=* names a file of Rescue's archive that only the file system
	can unpack (*radix-processes*(7)).

*Init: the boot archive is damaged:* _reason_
	The archive failed its check; nothing in it is used.

*Spark (process* _n_*) exited with code* _code_
	The panic when Spark ends.

*spark: could not start* _path_*:* _reason_
	Spark could not build the program's process; the reason names the
	step and the kernel's error.

*spark: cannot make /*_name_*:* _error_, *spark: cannot mount* _kind_ *on /*_path_*:* _error_, *spark: cannot link /*_name_ *to /*_target_*:* _error_
	Building the hierarchy failed; Spark starts nothing.

_name_ *holds no FAT, exFAT, NTFS, Btrfs, ext4, UDF or ISO 9660 filesystem; left alone*
	A disk or partition that holds none of them is not mounted.

*spark: cannot mount* _name_*:* _error_
	A FAT, exFAT, NTFS, Btrfs, ext4, UDF or ISO 9660 filesystem that could
	not be mounted:
	*corrupt* when its boot sector, tables, superblock, trees or journal
	are damaged, and
	*invalid_argument* for a Btrfs filesystem Radix cannot read yet (on
	more than one device, or with sectors other than 4 KiB) or an ext4
	one (with clusters of several blocks, *bigalloc*, blocks larger than
	4 KiB or inodes larger than 1 KiB) or an NTFS one (with sectors
	larger than 4 KiB, or smaller than the disk's), and
	*not_supported* for a UDF one with a kind of partition Radix does not
	read, and
	*read_only* for a Btrfs filesystem with a log of fsyncs to replay on
	a disk that cannot be written.

*spark: cannot make a pseudo-terminal:* _reason_, *spark: could not start* _path_*:* _reason_
	Running a POSIX program failed before it started: _/devices/ptmx_ could
	not be opened, or the process, its descriptors or *exec* failed.

*spark: process* _n_ *(*_path_*) was ended by signal* _signal_
	The POSIX program was killed by a signal.

*spark: /*_path_*:* _reason_*; it is not started*
	A service file that could not be read: the line and what is wrong
	with it.

*spark: could not start* _name_*:* _reason_
	A service could not be started: its domain, its process or *exec*
	failed. Spark tries again as after a quick end.

*spark: could not start* _name_*: install Podman for everyone (bundle install io.podman.podman --for-everyone)*
	A container service, on a machine without the Podman bundle
	installed for everyone. Spark does not try again: the service is
	failed until it is started again (see *CONTAINER SERVICES*).

*spark: not starting* _name_*: it requires* _other_*, which* _reason_
	A service's requirement is stopped, failed, left off, left out for
	a try of *changes bisect* or has no file, so it does not start
	(*service.toml*(5)).

*spark: try* _N_ *of changes bisect: leaving out* _names_
	This start is try _N_ of *changes bisect*, and the services in
	its list, or *nothing*, stay off for it (see *WHAT SPARK v2 DOES*).

*spark: stopping* _name_*: it requires* _other_*, which* _reason_
	A service's requirement stopped for good, so Spark stops it too.

_names_ *wait for each other, through requires, wants or after: none of them starts until one of their files is changed*
	A circle in the services' files; Spark logs each once.

*spark:* _name_ *did not get ready in* _n_ *s:* _what_*; stopping it*
	A service was not ready within its *ready.timeout*: its start has
	failed.

*spark:* _name_ *failed its health check (*_how_*)*, *spark:* _name_ *failed its health check* _n_ *times in a row; restarting it*
	A service's health check exited with a status other than 0, or did
	not end in time; at *health.failures* in a row Spark restarts the
	service.

*spark: gave up on* _name_ *after* _n_ *failed starts in a row (the last:* _why_*); `service* _name_ *start` tries again*
	A service failed to start *give_up_after* times in a row; it stays
	failed, and what requires it is stopped.

*spark:* _name_ *did not end in 5 s; stopping its domain*
	A service asked to stop or restart ignored SIGTERM: Spark stops
	every process in its domain.

*spark:* _name_ *left* _n_ *threads behind; stopping its domain*
	The service's process ended, and processes it started still ran:
	Spark stops them, and starts the service again, if it does, once
	they are gone.

_name_ *(process* _n_*) was ended by signal 9 (stopped by the out-of-memory policy)*
	Memory ran out and the kernel stopped the service's domain
	(*radix-resource-domain*(2)).

_name_ *(process* _n_*) was ended by signal 9 (stopped at its memory limit)*
	The service's domain refused it memory because of the limit its
	file names, and then the kernel ended the process; this is not the
	out-of-memory policy, which acts only when the machine's memory
	runs out. *service*(8)'s *status* shows the refused charges.

*spark: cannot hear of children ending; services are not watched*
	The kernel could not make the notification Spark waits on; the
	services start but are not started again.

*spark: the kernel gave no power capability; nothing can be turned off*
	A shutdown found no power capability in slot 10. Spark waits for
	good instead.

*spark: could not* _end_ *the machine:* _error_*; halting it*
	The kernel could not power the machine off (no ACPI) or restart it.

*spark: undid* _id_ *(*_why_*): put back* _paths_*;* _what it restarted_
	A trial was undone (see *try*): _why_ is *it was not kept in time*,
	_name_ *failed with the change*, *asked*, or *the machine started
	again before it was kept*. *cannot put back* _path_ after it means
	that file could not be written; its copy stays, and the next start
	tries again.

*spark: cannot read the record of the trial* _id_ *in* _folder_*; it is left*
	A trial's record is damaged, so nothing of it is undone; its copies
	stay in _folder_ for a person to put back by hand.

# SEE ALSO

*service*(8), *service.toml*(5), *timerd*(8), *logturn*(8), *sysupdate*(8), *changes*(1), *shutdown*(8), *reboot*(8), *consoled*(8), *dukovo-boot*(7),
*radix-files*(7), *radix-processes*(7), *radix-posix*(7), *radix-proc*(5),
*radix-sysfs*(5), *radix-directory*(2), *radix-process*(2),
*radix-resource-domain*(2), *radix-kernel-settings*(2), *tune*(8), *radix-power*(2), *radix-platform*(2),
*radix-names*(2), *radix-device*(2), *radix-startup*(2), *ob*(1), *watchdog*(8),
*ectool*(8), *e1000d*(8), *system-release*(8)
