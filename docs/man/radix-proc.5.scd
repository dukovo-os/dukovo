radix-proc(5) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

radix-proc - the processes and what the kernel holds, as text in
/processes

# DESCRIPTION

A *proc* filesystem, which Spark mounts at _/processes_ (*spark*(8)),
with _/proc_, Linux's name for it, a link to it (*radix-files*(7)), shows
the processes the kernel holds and some of its state as plain text. It
is read-only. Every file is written when it is opened, so a program that
reads it in pieces sees one snapshot; a file opened again shows the state
of that moment. Sizes in *stat* are 0 until a file is opened, as on
Linux, so read a file to its end rather than by its size.

Most files are lines of *key*: _value_, one per line, in a fixed order.
Keys are lower case, with *\_* between words. The files with a line per
thing (a thread, a capability, a CPU) write it as fields of
*key*=_value_ separated by spaces, with a name or path, which may hold
spaces, last. New keys may be added in later versions, never in the
middle of the existing ones, so a reader should look keys up by name.
Times are in nanoseconds, and memory in KiB where the key does not say
otherwise. A newline or a backslash in a name or a path is written as
Linux writes it, a backslash and three octal digits (*\\012*, *\\134*),
so that it cannot end its line early.

Linux keeps its own _/proc_ formats, which programs read: Dukovo's own
tools read these instead (*ps*(1), *top*(1), *free*(1), *lsof*(8) and the
others of *systools*(1)), and the C library's *getloadavg*(3) reads
_/processes/loadavg_ for programs ported from Linux. The files of
_/processes/net_ are the exception: they are in Linux's formats, which
*ss*(8) and ported programs read.

This page describes _/processes_ as of Phase 13 of the roadmap.

Each process's directory belongs to the user and group it acts for,
with mode 0555. Its *status* and *hostname* are 0444, its *net* folder 0555
with files of 0400, and its other files 0400, so another user sees a process's number, name, state and
host name but not its arguments, files, memory or threads, unless the
capability they look through has the bypass right (*radix-names*(2), ADR
0214).

A service's _/processes_ is scoped (ADR 0473): Spark attaches in its view
the one its resource domain gives (*radix-resource-domain*(2)), which has
the same files but lists, and finds by a lookup, only the processes of
that domain and the domains below it. A process of another service, or
Spark, is not in it, and a number that went to a process outside it reads
as no such process. The files about the machine, _meminfo_ and the rest,
are the whole machine's. A service whose file names _/processes_, and
one with the whole tree, has every process (*service.toml*(5)).

# FILES

_/processes/_*n*_/status_
	One directory per process, named by its number: a POSIX process
	from its *fork* until its parent waits for it, as Linux's _/proc_
	has it, while the kernel finishes its end too (ADR 0927); and any
	process while a capability names it, until its last capability is
	deleted (see *radix-processes*(7)). Its keys:

	*number*
		The process's number, as *radix-process*(2)'s *info* gives it:
		its machine number, which is not the number a Linux program in
		a number space has for it (*radix-processes*(7),
		*radix-containers*(7)).

	*name*
		The name its builder gave it: the program's file name.

	*state*
		*created*, *running*, *ending* or *exited*.

	*code*
		Only once it has *exited*: its exit code, in hexadecimal.

	*threads*
		Its threads.

	*anonymous_memory*
		The pages of memory it holds that no file backs, followed by
		*pages*.

	*page_tables*
		The pages of memory that the tables that map its memory take,
		followed by *pages*. They count toward its domain's memory
		limit, as its *anonymous_memory* does.

	*domain*
		The path below the root of the resource domain it is charged
		to: *services/sshd* for a service's, *people/alice* for alice's
		sessions, *people/alice/app-7* and *people/alice/linux-7* for a
		run of an app (*bundle*(1)) and of *linux*(1), and *system* for
		the root domain itself (ADR 0630).

	*domain_id*
		What tells that domain from every other, for a program that
		keeps it: two domains may have one path, one after the other
		or side by side, and no two have one ID, also not one of
		another boot, but for the root domain's. It is one word, to be
		compared whole.

	*kernel_memory*
		The kernel memory charged for it, in bytes, followed by
		*bytes*. It counts up to 2 KiB more for each of its
		threads, which keep a stock of it for the files they
		open, given back when they end.

	*user*, *user_group*
		The user and group it acts for (*radix-names*(2)).

	*linux_users*, *linux_groups*, *linux_other_groups*
		Only for a process in a user map (*radix-user-map*(2)): its
		Linux users and groups inside the map, real, effective, saved
		and file system, and its other groups, as *credentials*(7)
		has them.

	*linux_inheritable*, *linux_permitted*, *linux_effective*, *linux_bounding*, *linux_ambient*
		Only for a process in a user map: its capability sets, in
		hexadecimal, as Linux's *CapInh*, *CapPrm*, *CapEff*, *CapBnd*
		and *CapAmb* show them (*capabilities*(7)).

	*parent*, *group*, *session*
		For a POSIX process: the number of its parent, of its process
		group and of its session (*radix-posix*(7)).

	*terminal*
		*pts/*_n_ for the pseudo-terminal that is its session's
		controlling terminal, or *none*.

	*terminal_group*
		Only with a terminal: the number of its foreground process
		group, 0 for none, which *ps*(1) shows as TPGID and with a
		*+* in STAT for the processes in it.

	*run*
		What it is doing: *running* (a thread of it runs or is ready
		to, or its last thread has gone and the kernel is finishing
		its end), *disk* (a thread waits for a disk), *sleeping*,
		*stopped* (by a signal) or *zombie* (it has ended: a POSIX
		process once its parent can wait for it, and until it does,
		as on Linux; another once it has *exited*).

	*started_ns*
		When it was made, in nanoseconds since the kernel started.
		With its number it tells the process from every other, also from
		those of another boot, which have the same numbers.

	*cpu_ns*, *user_ns*, *system_ns*
		The CPU time its threads have used, in all, in user mode and
		in the kernel, with the time of its threads that have ended.

	*policy*, *priority*, *nice*
		The scheduling of its first thread (*radix-scheduling*(7)):
		*other*, *fifo*, *round_robin*, *batch* or *idle*; the
		real-time priority (0 for the other policies); and the nice
		level.

	*io_class*, *io_level*
		Its I/O priority (*ionice*(1)): *none*, *realtime*,
		*best_effort* or *idle*, and the level in the class, 0 first.
		A process with none is served as best effort at level 4.

	*virtual_memory*, *resident_memory*
		The memory mapped in its address space, and the part of it in
		memory, in KiB.

	*minor_faults*, *major_faults*
		Page faults met without reading a disk, and those that read one.

	*read_bytes*, *written_bytes*
		The bytes its threads have read and written, from files, pipes,
		sockets and terminals alike: Linux's *rchar* and *wchar*, not
		only what went to a disk.

	*disk_read_bytes*, *disk_written_bytes*
		The bytes its threads have read from disks, as the devices
		finished them, and written: those their writes left dirty in the
		page cache, counted as they did, and those written to a disk
		directly, as Linux's _/proc/PID/io_ counts *read_bytes* and
		*write_bytes* (ADR 0476). Writing a dirty page back to the disk
		is the kernel's, and pages changed through a shared mapping of
		a file are not counted.

	*voluntary_switches*, *involuntary_switches*
		Times its threads gave up the CPU to wait, and times another
		thread was given it.

	*traced*
		*yes* while a tracer reads its system calls (*radix-trace*(2)),
		else *no*.

	*jit*
		*yes* if it was given memory.jit (*radix-jit*(2)), which lets it
		make its private memory writable and executable at once;
		*refused* if it asked for such memory without it and was
		refused; else *no*. (Since Phase 18.)

	*confined*
		*no*, or how it confined itself for good (*radix-process*(2),
		*confine*, ADR 1400): *yes*, or what it kept, *keep-code* if it
		may still make memory executable and *keep-sockets* if it may
		still make sockets. (Since Phase 28.)

	*login*
		Its login session (ADR 1121): the session's number, which is
		the number of the session's first process and is not used
		again while the computer runs, and its kind, *screen*,
		*console*, *ssh*, *web*, *job*, *share* or *help*, or *none*
		with the number 0 for a service's process and the kernel's.
		A child has its parent's, and no process changes its own
		(*radix-process*(2), *new_login*). *who*(1) lists a *screen*
		session by it. (Since Phase 22.)

	*program*
		The path of the program it runs (its interpreter, for a
		script), from the root, as *exec* was given it. Left out when
		the kernel does not know it, as for a program started from a
		descriptor. (Since Phase 18.)

	*directory*
		Its working directory, last, as it named it: the C library
		tells the kernel at each *exec* and *chdir*, and a child
		has its parent's. Left out for a process that never said,
		such as Spark.

_/processes/_*n*_/cmdline_
	The arguments its program started with, each followed by a NUL, as
	on Linux. Empty for a process that was not started from a program
	file with arguments.

_/processes/_*n*_/hostname_
	The host name the process holds in *SLOT_HOST* (*radix-host-name*(2),
	ADR 0634), as the lines *name* and *domain*; empty for a process
	that holds none. Mode 0444, as *status*. (Since Phase 18.)

_/processes/_*n*_/net_
	A folder of the files *dev*, *route*, *tcp*, *udp*, *tcp6*, *udp6*,
	*if_inet6* and *ipv6_route*, each in the format, and with the
	meaning, of the file of the same name in _/processes/net_ (below),
	for the network the process is in. A process in no network space
	has the machine's. One in a network space of its own
	(*radix-network-space*(2), ADR 0638) has the space's *lo* and *eth0*,
	with its place on a segment, its routes, and its own sockets, those
	on its addresses, and nothing of the machine's. The text is made when
	a file is opened, for the space the process is in then, and a process
	that has gone has empty files. *linuxd*(8) gives a Linux program
	these as its _/proc/_*n*_/net_. Mode 0555, its files 0400. (Since
	Phase 18.)

_/processes/_*n*_/threads_
	A line per thread, of the fields *number*, *run* (*running*,
	*sleeping*, *disk*, *new* or *dead*), *cpu* (the CPU it last ran
	on), *user_ns*, *system_ns*, *voluntary_switches*,
	*involuntary_switches*, *policy*, *priority* and *nice*, then
	*waits* (what it is blocked on, with _\__ for spaces) if it is
	blocked, *seccomp* (*off*, *strict*, or *filter:*_n_ with the _n_
	filters along a Linux thread's chain, *radix-linux*(7)) and
	*no_new_privs* (*yes* or *no*), and *name* last. A thread of a
	resource domain that is frozen (*radix-resource-domain*(2),
	*set_frozen*, which *hull pause* calls) or whose CPU quota is spent
	waits on its way back to user mode: its *run* is *sleeping* and its
	*waits* is *held*, until the domain thaws or its period ends. A
	thread blocked in a call when its domain freezes keeps the reason of
	its call. (*seccomp* and *no_new_privs* since Phase 18.)

_/processes/_*n*_/files_
	A line per capability the process holds, by slot: *fd*=_n_ for a
	slot of the file descriptors (slot 64 + _n_, *radix-posix*(7)), else
	*slot*=_n_. For a file or directory the fields that follow are
	*kind* (*file*, *directory*, *block*, *char*, *pipe*, *socket* or
	*link*), *access* (*r*, *w*, *rw* or *-*), *id* (its node number),
	*size* (for a filesystem a program serves, what the program last
	said, as the list never waits for the program, which may be the one
	reading it), *fs* (the filesystem's kind), *mount* (the mount's number),
	*rights*, *offset* (unless a read or write holds it), *cut=yes* if
	the path was too long to keep whole, and *path*: the path it was
	opened by, made absolute, or a pipe's or socket's name. Beneath a
	view, such as a service's root, it is the path the view shows. For any
	other capability they are *kind* (*thread*, *address_space*,
	*process*, *endpoint*, *random*, *kernel_log* and so on) and
	*rights*. Rights are names joined by *+*, as *radix-capabilities*(7)
	lists them, or *none*.

_/processes/_*n*_/maps_
	A line per region of its memory, lowest first, in the format of
	Linux's _/proc/_*n*_/maps_ (*proc*(5)), which ported programs and
	linuxd's _/proc_ read: the range as two hexadecimal addresses joined
	by *-*; the access, *r*, *w* and *x* or *-* each, then *s* for memory
	other address spaces may map too or *p* for private; the offset in
	the file it maps, in hexadecimal; the device, always *00:00*; the
	file's node number, or 0; and its name, padded to the 74th column as
	Linux pads it: the file's path where the mapping keeps it, *[heap]*
	for a Linux program's break, *[stack]* for its first thread's stack,
	*[vdso]* and *[vvar]* for the vDSO and its clock page
	(*radix-vdso*(7)). A region with no name ends after its node number
	and a space. A newline in a path is written *\\012*.

_/processes/_*n*_/memory_
	The pages it holds, by who else holds them, in KiB, a line each:

	*private_memory*
		Pages no other process holds, which its end would free: its
		heap and stacks, and its own copies of files' pages. The
		nearest of Linux's numbers is *Private_Dirty* of
		_/proc/_*n*_/smaps_rollup_, which leaves out copies of a file
		that were never written.

	*program_memory*
		Pages of programs' files that cannot change, which are in
		memory once for every process that maps them
		(*radix-files*(7), ADR 0563), whether or not another does now.

	*shared_memory*
		Every other page: those it shares with a child or parent since
		a *fork*(2) until one of them writes them, and those of shared
		mappings, memory files and rings. The buffers of an app's
		windows are here.

	*swapped_memory*
		Pages swapped out (*swapon*(8)), which hold no memory.

	The first three make up *resident_memory*. Reading it walks every
	page the process maps, so a program that watches all processes reads
	_status_ instead.

_/processes/mounts_
	One line per mount, in the order they were made, of four fields
	separated by spaces, and one more when the filesystem has a label,
	and when it was mounted for a user:
	where it was mounted from (a device name such as _vda1_, or the
	filesystem's kind), where it is, its kind (*tmpfs*, *fat*, *exfat*,
	*btrfs*, *ext4*, *ntfs*, *udf*, *iso9660*, *proc*, *sys*, *dev* or
	*bootfs*), *rw* or
	*ro*,
	*label=*_label_, and
	*owner=* with the number of the user whose alone all on it is, which
	the filesystem itself does not say (ADR 1223). A line ends with
	*unwritten* once the disk it was mounted from is gone and never saw
	changes that the filesystem still holds: they are lost. The
	first four fields are those of Linux's _/proc/mounts_, and as there,
	a space, tab, newline or backslash in a field is written *\\040*,
	*\\011*, *\\012* or *\\134*.

_/processes/meminfo_
	Memory in KiB, each value followed by *KiB*: *total*, the memory the
	kernel manages; *free*; and what each owner holds: *kernel*,
	*page_tables*, *heap_slabs*, *large_heap_blocks*, *mapped_areas*,
	*per_cpu_caches*, *memory_objects* and *page_cache*.
	*large_heap_blocks* is the kernel heap's requests over 8 KiB, each
	served by a block of memory of its own or, when no block that large
	is free, by single pages the heap maps one after another;
	*mapped_areas* is the kernel's stacks and the other memory it maps
	with guard pages. The page cache is the files' data in memory
	(*radix-files*(7)), which the kernel gives back when memory runs low.
	Then *dirty*, the page cache's data that waits to be written to a
	disk (Linux's *Dirty*): a write that leaves it over a tenth of memory
	has it written at once, and one that leaves it over a fifth waits
	until it is under (*radix-files*(7)). Then *swap_total* and *swap_free*, the room of the swap areas on and
	how much of it is free (*swapon*(8)), and *hardware_corrupted*, the
	memory a machine check said went bad, which is out of use for good or
	leaves use when freed (Linux's *HardwareCorrupted*; *dukovo-boot*(7)).
	Last, for each memory node _N_ of the machine, *node*_N_*_total* and
	*node*_N_*_free*: the memory of that node the kernel manages and what
	of it is free, in KiB, as Linux's
	_/sys/devices/system/node/node_N_/meminfo_ shows them. They show where
	the pages of a resource domain that names memory nodes
	(*radix-resource-domain*(2), *set_cpus*) are taken from and moved to.
	(Since Phase 18.)

_/processes/stat_
	A line per online CPU, *cpu*_n_*:* then the fields *user_ns*,
	*system_ns* and *idle_ns* (the time it spent running programs, in
	the kernel, and idle) and *switches* (the threads it switched
	between). Then their sums, one key a line: *cpus*, *user_ns*,
	*system_ns*, *idle_ns* and *switches*; *running*, the threads ready
	to run; *disk_waiting*, the threads waiting for a disk;
	*disk_reads*, *disk_read_sectors*, *disk_writes* and
	*disk_written_sectors*, what the disks have done since boot, in
	512-byte sectors; *timer_writes*, *ipis*, *halts* and *polls*, the
	events that cost an exit to the host under a hypervisor (writes of
	the timer hardware, interrupts sent to other CPUs, idle periods that
	halted and idle periods a wake-up ended while the CPU polled), and
	*poll_ns*, the nanoseconds idle CPUs polled before they halted or
	were woken;
	*preemptions*, *migrations* and *faults*, what leaves a thread's
	memory out of a CPU's caches and TLB (switches away from a thread
	that could have gone on, moves of a thread to another CPU than the
	one it ran on last, and page faults resolved), since boot;
	*moves_up*, the moves of a thread running alone on a slower core to
	a faster idle one, on a processor whose cores differ in speed
	(*dukovo-boot*(7)'s *hybrid*), since boot;
	*kept* and *let_go*, the threads that stayed on the CPU of the
	thread that woke them while another CPU sat idle, because that
	thread had handed its work on and was to wait, and those of them
	that went to an idle CPU after all because it went on, since boot;
	*mutex_contended*, *mutex_waits*, *mutex_handoffs* and *mutex_wakes*,
	the times a thread found a kernel mutex taken, the times it slept
	waiting for one, the times a mutex was handed to a sleeping waiter,
	and the times one was let go with a sleeping waiter woken to try
	again; *cap_cache_flushes*, how often a capability the CPUs' caches
	held left its slot, which takes from the caches what they kept of
	the slots that share its version word; *cap_cache_fills*, how often
	a system call's lookup found nothing in its CPU's cache and asked
	the store;
	*swap_ins* and *swap_outs*, the pages read back from swap and
	written to it since boot; and *boot_time_ns*, when the kernel
	started, in nanoseconds since 1970.

_/processes/swaps_
	The swap areas on, as Linux's _/proc/swaps_ lists them: a line of
	headings, then a line per area with its device
	(_/devices/_*name*), *partition*, its size and what is in use, in
	KiB, and its priority.

_/processes/loadavg_
	*load_1*, *load_5* and *load_15*: the load averages over 1, 5 and
	15 minutes, with two decimals, as Linux computes them: the threads
	running, ready to run or waiting for a disk, sampled every five
	seconds.

_/processes/uptime_
	*uptime_ns*: nanoseconds since the kernel started.

_/processes/net/dev_
	What each interface received and sent, as Linux's _/proc/net/dev_
	writes it: two lines of headings, then a line per interface (*lo*,
	*net0*...) with its bytes, packets, errors and drops each way, and
	Linux's other columns, which are 0 (ADR 0190).

_/processes/net/route_
	The cards' routes, as Linux's _/proc/net/route_ lists its main
	table: a line of headings, then for each card the network of each
	address but a /32, and its default route, if it has a router.
	Addresses are in hexadecimal, as Linux writes them: an address's
	four bytes, in network order, read as a little-endian number
	(10.0.2.0 is *0002000A*). Each line is padded with spaces to 127
	characters. *lo*'s routes, in Linux's local table, are not listed.

_/processes/net/tcp_, _/processes/net/udp_
	The TCP and UDP sockets, as Linux's _/proc/net/tcp_ and _udp_ list
	them: a line of headings, then a line per socket with its two ends
	and Linux's number for its state, as hexadecimal (*0A* listening,
	*01* connected; *07* for every UDP socket), and the bytes queued to
	send and received. A socket that listens on every interface is
	listed once. The user is root's, and the timers, inode and other
	fields are 0.

_/processes/net/tcp6_, _/processes/net/udp6_
	The IPv6 sockets, likewise, as Linux's _tcp6_ and _udp6_ list them
	(ADR 0332): an address is four such numbers, each four of its bytes
	read as a little-endian number (::1 is
	*00000000000000000000000001000000*).

_/processes/net/if_inet6_
	Each interface's IPv6 addresses, as Linux's _/proc/net/if_inet6_
	lists them: the address's 16 bytes in hexadecimal, in order, then
	the interface's number, the prefix length, the scope and the flags
	(*80* for a permanent one, *01* for a temporary one, *20* for one no
	longer preferred, *40* while it is tested) in hexadecimal, and its
	name.

_/processes/net/ipv6_route_
	The IPv6 routes, as Linux's _/proc/net/ipv6_route_ lists them: each
	interface's networks and default routes, with the router, the
	metric and the interface's name.

_/processes/acpi/button/lid/_*name*_/state_
	For each lid of the firmware's (_PNP0C0D_, through uACPI), by its
	name in the ACPI namespace, as *LID0*, Linux's line: *state:* and six
	spaces, then *open* or *closed*. Without a lid, _/processes/acpi_ is
	not there.

# EXAMPLES

A process's status:

```
number: 9
name: nukesh
state: running
threads: 1
anonymous_memory: 212 pages
page_tables: 11 pages
domain: system
domain_id: 0-41870226
kernel_memory: 40960 bytes
user: 0
user_group: 0
parent: 1
group: 9
session: 9
terminal: pts/0
terminal_group: 9
run: sleeping
started_ns: 1832004113
cpu_ns: 41202770
user_ns: 30419008
system_ns: 10783762
policy: other
priority: 0
nice: 0
io_class: none
io_level: 4
virtual_memory: 9416 KiB
resident_memory: 3104 KiB
minor_faults: 811
major_faults: 37
read_bytes: 1402880
written_bytes: 2210
disk_read_bytes: 1048576
disk_written_bytes: 0
voluntary_switches: 64
involuntary_switches: 3
traced: no
jit: no
confined: no
login: 9 console
program: /system/commands/nukesh
directory: /home
```

Its files:

```
slot=1 kind=thread rights=read+control+copy+transfer
slot=4 kind=random rights=read+copy+transfer
fd=0 kind=char access=rw id=30 size=0 fs=dev mount=7 rights=read+write+copy+transfer offset=0 path=/devices/pts/0
fd=3 kind=file access=r id=1201 size=5120 fs=tmpfs mount=3 rights=read+copy+transfer offset=4096 path=/system/settings/profile
```

The mounts after Spark has built the hierarchy on a machine with one
disk:

```
tmpfs / tmpfs rw
bootfs /system bootfs ro
tmpfs /system/settings tmpfs rw
tmpfs /system/state tmpfs rw
tmpfs /system/live tmpfs rw
tmpfs /tmp tmpfs rw
dev /devices dev rw
shm /devices/shm shm rw
proc /processes proc ro
sys /kernel sys ro
vda /volumes/vda fat rw label=RADIX16
```

# SEE ALSO

*systools*(1), *ps*(1), *top*(1), *lsof*(8), *ss*(8), *radix-sysfs*(5),
*radix-files*(7), *radix-processes*(7), *radix-scheduling*(7), *spark*(8),
*service.toml*(5), *radix-resource-domain*(2), *radix-network-space*(2),
*linuxd*(8)
