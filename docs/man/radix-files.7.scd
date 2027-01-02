radix-files(7) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

radix-files - files, directories, filesystems and the directory hierarchy
in the Radix kernel

# DESCRIPTION

A program reaches files only through *directory capabilities*. There is no
global root and no current directory: every path is resolved beneath the
directory capability it is given with, and a program can reach exactly
what lies beneath the directories it holds. Spark, the first program,
holds the root of the system's tree and hands out capabilities to the
parts each program needs. The interfaces are *radix-directory*(2) and
*radix-file*(2); the ring (*radix-ring*(2)) has read, write and sync
operations for files too.

This page describes files as of Phase 9 of the roadmap. The design, with
the arguments that a path never leaves its directory and that a freed
cluster is never written by its old owner, is in _docs/design/storage.md_.

# PATHS

A path is UTF-8 of at most 4,096 bytes (*PATH_MAX*), names separated by
*/*, each at most 255 bytes (*NAME_MAX*), with no NUL. *.* is the
directory itself and *..* its parent, but never above the directory the
path starts from: a path that starts with */*, or whose *..* climbs above
its directory, fails with *outside* (at the root of the whole tree, *..*
is the root, as */..* is */*). This is how WASI's preopened directories
and Capsicum's *openat* work. A walk crosses into whatever is mounted on
a directory it passes through, and *..* crosses back.

A name on a disk or another computer that is not UTF-8 is listed with
U+FFFD in place of what cannot be read, so that whoever lists the
directory hears of the file. No path leads to it.

A *symbolic link* holds a path, its target, which the walk follows in
its place. A relative target goes on from the link's directory; one that
starts with */* goes on from the directory the walk started from, as if
that were the root, so a link never leads out of what a program holds
(Linux's *RESOLVE_IN_ROOT*). A directory capability opened with the
*absolute_links_leave* flag fails such a walk with *outside* instead, as
it does for a *..* above it, and leaves it to the program to follow the
link from a root of its own: the C library goes on from the root it
holds (ADR 0498, *radix-posix*(7)). The root capability Spark and the loader give a
program has no such flag. *..* steps back along the names the walk
took, never along the text of a target. A walk follows at most 40 links
and then fails with *too_many_links*. A link that is a path's last name
is followed too, unless the call is told not to (*no_follow*), or a */*
ends the path; removing or renaming a link works on the link itself, and
creating a file through one creates its target. *make_link*, *read_link*
and *real_path* (the path a walk reaches, every link followed) are in
*radix-directory*(2).

Absolute paths are for people and for POSIX programs: Spark strips the
leading */* from the paths on its command line and resolves them beneath
the root it holds, and the C library does the same with the directory
each POSIX program is given as its root (*radix-posix*(7)).

# RIGHTS

A directory capability's rights say what it can do:

*read*
	look names up, list the directory, open files for reading and
	directories, and *stat*.

*write*
	create, remove and rename, open files for writing, and set times.

*control*
	mount and unmount filesystems on directories beneath it.

*open* makes a capability with the rights it asks for, which must be
among the directory's own: a file can have *read* and *write*, a
directory *read*, *write* and *control*. Both get *copy* and *transfer*,
so they can be passed on (see *radix-capabilities*(7)). A file opened for
writing on a read-only filesystem fails with *read_only*.

A file no one may write by its mode, as a sealed bundle's files are, on
Btrfs or tmpfs, has its pages kept once for every program that maps it,
while no handle may write it (ADR 0658). While they are kept, opening it
to write or to cut fails with *text_busy* (ETXTBSY), before anything is
cut, and works again once the last program that maps it has unmapped it
or ended. A file a handle may write is mapped as a copy for each
program instead.

# OWNER RECORDS

The parts of a container and how they fit are in *radix-containers*(7).

A directory capability given a user map (*radix-user-map*(2)) by
*map_owners* (*radix-directory*(2)) shows a container's owners and modes
from the records its files keep, while every file stays the user's who
made the map (ADR 0632). Through it, and through what is opened or made
through it:

- A file shows the owner, group, mode and kind its record keeps: the
  attribute _user.containers.override_stat_, in containers/storage's
  form _uid:gid:mode:type_, a mode in octal with the set-ID and sticky
  bits, and a type of _file_, _dir_, _symlink_, _pipe_, _socket_,
  _block-MAJ-MIN_ or _char-MAJ-MIN_, which may be left out. A file with
  none shows its real owner and group as the map shows them (the map's
  maker as the inside id the map gives it, anyone else as 65534) and its
  real mode; so does one whose record does not parse, which the kernel
  logs once.
- Each call is checked twice: as through the capability without the map,
  for the user who made it, and then against what the file shows, as
  Linux checks a process in a user namespace, with the caller's
  credentials inside the map. A process in no map acts as the inside ids
  the map gives its real user and group, as Linux has a caller outside a
  user namespace use an idmapped mount: the maker's own, or none for
  anyone else, with no capabilities inside. An id the map gives none,
  which shows as 65534, matches no owner and no group, as Linux's
  unmapped ids match nothing; an inside id of 65534 that the map gives is
  a real owner and group. The capability never has *bypass*.
- *chown* and *chmod* write the record and never the real owner, and
  only of the maker's own files; a new mode sets the real one to 0700
  for a directory and to 0600 for a file, or 0700 if any execute bit is
  asked for, so that the maker can always read and write what a
  container makes. A file, directory, link or node made through it gets
  a record of the caller's inside ids and the mode it asked for, less
  its *umask*, and the forced mode.
- The record's name is hidden: *list_attributes* leaves it out,
  *get_attribute* and *remove_attribute* of it fail with *no_attribute*
  (ENODATA), and *set_attribute* with *not_permitted* (EPERM).
- A file whose record shows a block or character device does not open
  (*denied*, EACCES), as on a _nodev_ mount: a container gets its devices
  bound in from outside. *stat* shows its kind and numbers.

# TIMES

A file keeps when it was made, when its contents last changed and when
it was last read. Reading never changes the last (as with Linux's
*noatime*): it is when the file was made, or what *set_times* set.
*set_times* on a file needs its *write* right, and on a path the
directory's; tmpfs keeps times to the nanosecond, FAT in two-second
steps and the last read to the day. *stat* also says the mount a file is
on, a number unique since boot.

# FILES AND THE PAGE CACHE

A file's data is kept in memory in its *page cache*: a read copies from
the cached pages (fetching them from the disk first), and a write copies
into them and marks them dirty. The disk sees a change when its
filesystem is synced:

- every five seconds, by the kernel's writeback thread;
- when a program calls *sync* on a file or a directory of the filesystem,
  or on the tree's root, which syncs every filesystem, as *sync*(2) does
  on Linux. A program whose root is a view (a session's, an app's) syncs
  the filesystems that the view shows, those of drives mounted within its
  places among them;
- when the filesystem is unmounted.

So a power cut loses at most the last five seconds of changes, as on
Linux. *sync* returns once the disk says it has the data. The disk reads
and writes cached pages directly, so data is copied once between a
program and the disk.

Changes cannot fill memory faster than the disks take them: once the
pages that wait to be written pass a tenth of memory, a write has the
writeback thread write every filesystem back at once, however new its
changes, and once they pass a fifth, the program that wrote waits until
the thread has brought them under, as Linux's *dirty_background_ratio*
and *dirty_ratio* have it. While the disks take nothing, a write waits
30 seconds at most, and the kernel log says so once. Pages of tmpfs
files, which have no disk, are not counted.

When memory runs low, the kernel's reclaim thread drops clean cached
pages, as a program that writes finds it so, and the out-of-memory
policy (*radix-scheduling*(7)) asks it to before it stops anything. Cached pages are counted as *page_cache* in
_/processes/meminfo_, and those that wait to be written as *dirty*.

A file removed while it is open lives on, unnamed, until its last
capability goes, then its space is freed.

# NAMES AND SPECIAL FILES

A file can have more than one name, its *hard links*, which *link* in
*radix-directory*(2) makes, on the same filesystem and not for a
directory. Removing a name leaves the file to its others; the file goes
when its last name and its last capability have. *stat* gives how many
names it has, *links*: on Btrfs at most 65,535, and one more fails with
*too_many_names* (EMLINK). A directory says 1, as Linux's Btrfs does. A
file that a view shows for reading alone gets no other name in it: *link*
fails with *cross_mount* (EXDEV), as between two filesystems.

A *socket's name* is a way to the program that listens there, whatever it may
do with the folder. A directory capability made with *without_sockets*
(*radix-directory*(2)) reaches none: *connect_socket* and *send_datagram* fail
with *denied* (EACCES), through what is opened by it or attached by it to a
view too. No *link* or *rename* takes a socket's name from such a place to one
that reaches sockets, nor a *rename* a directory: *cross_mount* (EXDEV). The
folders that an app is given are so (*bundle*(1), ADR 1482).

*make_node* makes a *named pipe*, a *device node* or a *socket's name*.
Opening one opens what it stands for, on a read-only mount too:

- A named pipe opens an end of the one pipe its opens share while any
  is open. An open only to read waits for a writer, and one only to
  write waits for a reader; with *non_blocking*, a read open succeeds
  at once and a write open with no reader fails with *no_device*
  (ENXIO). An open to read and write waits for nothing.
- A device node opens the device in _/devices_ with Linux's number:
  _null_ 1:3, _zero_ 1:5, _full_ 1:7, _random_ 1:8, _urandom_ 1:9,
  _kmsg_ 1:11, _tty_ 5:0, _ptmx_ 5:2 and _fuse_ 10:229.
  _null_, _zero_, _full_, _random_, _urandom_, _tty_ and _ptmx_ also
  show that number as their own when read with *stat*. Any other fails
  with *no_device*. On a filesystem a program serves (*fuse*, below)
  every device node fails with *denied* (EACCES), as on a Linux mount
  with *nodev*.
- A socket's name is bound with *bind_socket*, connected through with
  *connect_socket* and sent datagrams with *send_datagram*
  (*radix-directory*(2)), and fails with *no_device* when opened. On
  Btrfs it stays on the disk, but what is bound to it lasts only while
  the filesystem is mounted, as on Linux.

*stat*'s *changed* is when the file's names, times or contents last
changed, kept by tmpfs and Btrfs; FAT and exFAT give *modified*.

# FILESYSTEMS

*mount* takes a filesystem kind by name:

*tmpfs*
	Files in memory only. The pages a tmpfs's files hold may take up to
	half of memory, in one a program mounts, and it may hold one file or
	directory for every two pages of it, as on Linux; a hole in a file
	holds no page, so a sparse file may be longer than that. Nothing in
	it survives a reboot. It keeps symbolic links, hard links and the
	special files below.

*fat*
	FAT12, FAT16 or FAT32, read-write, with long names, on the block
	device whose file capability the call names (a disk or a partition,
	from _/dev_). Names compare without regard to case, as FAT requires,
	and may not hold control characters or any of *" \* / : < > ? \\ |*.
	A file is at most 4 GiB less one byte: as on Linux, a write that
	would pass that writes what fits, and one at the limit fails with
	EFBIG. FAT has no symbolic links
	(*make_link* fails with EPERM). It keeps no owners and no modes, nor
	do _exfat_ and _ntfs_: every file is root's with mode 0755, or, of one
	mounted for a user (*mount_owned*, *radix-directory*(2)), that user's
	and their group's with mode 0700, or, of one mounted for everyone,
	root's with mode 0777 (ADR 1223).

*proc*
	The processes and what the kernel holds, as text (*radix-proc*(5)).

*sys*
	The kernel's devices and settings, one value per file, in Linux's
	layout (*radix-sysfs*(5)).

*dev*
	The devices: _null_, _zero_, _full_ (reads zeros; a write to it fails
	with *no_space*, ENOSPC), _random_, _urandom_ (what is written to
	either is mixed into the random numbers, up to 4 KiB a write;
	*dukovo-boot*(7)), _kmsg_ (the kernel
	log, *radix-kernel-log*(2): root's to read, anyone's to write, mode
	0622), a block device per disk and partition,
	the terminals: _ptmx_, _tty_ and _pts/_*N*, each its maker's alone
	(*radix-posix*(7)), and
	from Phase 9 the keyboard: _kbd_, the PS/2 keyboard's key events
	(*radix-input*(2)), which *consoled*(8) uses;
	from Phase 11a _kbd_ has every USB keyboard's keys too, and _mouse_
	has what USB mice and tablets do. From Phase 11g each serial port on
	USB is a terminal: _ttyACM_*N* for a CDC-ACM one (modems, boards
	such as the Arduino), _ttyUSB_*N* for an FTDI chip's, numbered as
	they are plugged in, their lines set by their termios settings, as
	*stty*(1) sets them (ADR 0246), anyone's to open. From Phase 13f _fuse_ makes a
	connection for a program that serves a filesystem (*fuse*, below).
	From Phase 14 the board's first serial port, COM1, is the terminal
	_ttyS0_, at 115200 baud until its settings change it, root's alone
	(mode 0600) or whoever's signed in there, on which
	*serial-console*(8) runs the installer, a shell or the sign-in; the
	kernel log stays off the line while a program has it open, until a
	shutdown begins (ADRs 0318 and 0932). From Phase 14b _audio_ holds the sound outputs, root's alone
	(mode 0600): _virtio_*N* for a virtio sound card, _default_, a link
	to the one in use, and _speech_, which plays on it for the screen
	reader and takes it from any other program. A program plays on one
	by writing signed 16-bit samples, set up with OSS's requests
	(*radix-audio*(2), ADR 0320); one plays at a time, and the others
	are refused with *busy*. *audio*(1) works them. From Phase 14d each
	port of a virtio console is a terminal, _vport_*N*_p_*M* for port *M*
	of console *N*, whose line carries bytes as they are, root's alone
	(mode 0600), and a named
	port is linked from _virtio-ports/_*name*, as on Linux:
	_virtio-ports/org.qemu.guest_agent.0_ is the port QEMU's guest agent
	is reached on (ADR 0327). _crashdump_ is the crash dump the previous
	boot left when it panicked, then that boot's log, root's alone
	(mode 0600) and empty when it left none; writing *panic* and a line
	end to it panics the kernel on purpose (*radix-debug*(7),
	*dumps*(8), ADR 0483). _crashes_ gives the records of the programs
	that crashed, one for each read, to root alone (mode 0400):
	*reportd*(8) reads them (*radix-crashes*(4), ADR 0530). On a server
	whose BMC the kernel reaches, _ipmi0_ takes Linux's IPMI ioctls, to
	root alone (mode 0600): *bmc*(8) and *ipmitool*(1) use it
	(*radix-ipmi*(4), ADR 0661). On a machine whose TPM 2.0 the kernel
	drives, _tpm0_ takes the TPM's commands and gives its answers, to
	root alone (mode 0600) and to one open file at a time
	(*radix-tpm*(4), ADR 0972). Each phone and camera on USB is
	_image_*N*, whose reads and writes are the packets of the protocol
	it speaks, to root alone (mode 0600) and to one program at a time:
	*phone-files*(8) has it (*radix-image*(4), ADR 1232). In _keys_, each
	smart card reader is _card_*N* and each security key _fido_*N*, to
	root alone and one program at a time too (*radix-keys*(4), ADR 0988).
	_display_ holds the display layer's files: _control_, by which a
	program draws on the machine's screens, as *consoled*(8) does, root's
	and the *display* group's (number 13, mode 0660), whose one member is
	*sessiond*(8)'s account (ADR 1120), and _attention_, which the one
	service that shows trusted prompts holds, root's alone (mode 0600)
	(*radix-display*(2), ADR 0700). They took the place of Phase 9's
	_fb0_, the one framebuffer the firmware set up. On a laptop whose
	panel the kernel dims, _backlight/_*name* is that backlight's file,
	root's and the *display* group's (mode 0660), which takes the
	*control* request *BACKLIGHT_SET* to set the level, from root and from
	a service given the file by its service file, as *sessiond*(8) is,
	when it holds the file with the write right (*radix-sysfs*(5), ADR
	1135).

*bootfs*
	The boot archive (*radix-processes*(7)), read-only, with the
	symbolic links the archive holds.

*fuse*
	A filesystem a program serves, in Linux's FUSE protocol (ADR
	0226), which *mount_fuse* mounts, not *mount*: the program opens
	_/devices/fuse_, which makes a connection, and the call names the
	connection's capability, open to read and write, and a source for
	the mounts list. The program reads the kernel's requests from it and
	writes its answers, as a program written for Linux's FUSE does, from
	protocol version 7.12 to 7.31. The owners and modes it gives are
	what the kernel checks, as Linux's *default_permissions*; set-ID bits
	are never shown (*nosuid*) and device nodes never open (*nodev*).
	A call waits for the program's answer: a signal sends the program
	*INTERRUPT* for its request, unless it answered one with ENOSYS,
	and the call fails with EINTR if the program answers so; a thread
	being killed never waits. Once the program's last
	description goes, every call fails with *not_connected* (ENOTCONN)
	until the mount is unmounted; once the mount goes, the program's
	reads fail with *unmounted* (ENODEV). There is no page cache for these files yet:
	each read and write goes to the program.

*bind*
	A directory of a filesystem already mounted, whose capability the
	call names, mounted again at the path: the same files, one
	filesystem. It is read-only if the call asks or the directory's own
	mount is. Spark mounts the subvolumes of Dukovo's root this way
	(*spark*(8)). A directory of a read-only Btrfs subvolume refuses
	every change with EROFS, as on Linux, however it is mounted.

On Btrfs, a directory's *make_subvolume* makes a new, empty subvolume;
*snapshot* makes a snapshot of the subvolume whose top a directory is in
another directory of the same filesystem, read-only if asked; and
*remove_subvolume* removes a subvolume with everything in it, in one
transaction, freeing what no snapshot shares (*subvolume*(8)). *remove*
takes an empty subvolume too, as Linux's *rmdir*(2) does. A subvolume
that is the default, holds another, or has something in it open fails
to go (*in_use*, *not_empty*).

A Btrfs directory's *compare* walks the trees of two read-only
subvolumes, the one whose top it is and a parent's, and gives every item
one has and the other has not, or has with other data, skipping every
block the two share, as Linux's *btrfs send* compares a snapshot with its
parent; it needs the bypass right on both. *mark_received* marks a
subvolume received from another filesystem's, by that one's UUID and
transaction, and makes it read-only. *subvolume*(8)'s *send* and
*receive* are made of them (ADR 0462).

A Btrfs file's *control* takes Linux's *FICLONE* and *FICLONERANGE*
(*ioctl_ficlone*(2)): the file opened for writing shares the blocks of
another, opened for reading on the same filesystem, whole or a range of
whole blocks, until either changes them, so the copy takes no room.
*cp*(1) clones this way unless given *--reflink=never*. Offsets and
lengths not in whole blocks, ranges of one file that overlap, and a file
with checksums cloned to or from one without fail with EINVAL; another
filesystem fails with EXDEV. Other filesystems fail with EOPNOTSUPP.

A Btrfs directory's *scrub* reads every block of its filesystem that
the last commit holds, every copy, checks each against its checksum,
and writes a good copy over a bad one unless asked only to read, as
Linux's *btrfs scrub* does (*scrub*(8)). It needs the directory's read
right, and its write right to mend.

A second mount on a directory stacks on the first. *unmount* syncs the
filesystem first, and fails with *in_use* while anything is mounted on it
or anything holds a capability to a place in it, and with the sync's
error if what the filesystem holds cannot be written; once the disk it
was mounted from is gone, as a USB stick pulled out is, it unmounts all
the same: what it held unwritten is lost (ADR 0163), the place is free for
the next mount, and capabilities to places in it stay good for what memory
still has and fail for the rest (ADR 1263). A rename never moves a
file between filesystems (*cross_mount*), and a mount point cannot be
removed.

# THE DIRECTORY HIERARCHY

The kernel makes only an empty root. Spark (*spark*(8)) builds the tree
on it at every boot. Each folder is named for what it holds:

[[ *Path*
:< *What it is*
|  _/system_
:< the system, read-only: programs and the system's own files; the
   _@system.a_ subvolume of Dukovo's root on a disk, or else the boot
   archive
|  _/system/commands_
:< the programs, where the shell's *PATH* leads
|  _/system/libraries_
:< the libraries (the C library, the C++ runtime _libc++.so.1_), the
   dynamic linker _ld.so_ and the locales
|  _/system/resources_
:< everything else the programs read: manual pages, terminal
   descriptions, completions, the PCI ID database, the licenses, and the
   default settings
|  _/system/settings_
:< the system's settings, which start from the defaults in
   _/system/resources/default-settings_ (*spark*(8)): _@settings_ on
   Dukovo's root, or else a tmpfs
|  _/system/state_
:< the system's changing data, _@state_ on Dukovo's root or else a
   tmpfs, with _/system/state/tmp_ for temporary files that are to
   outlive a restart
|  _/system/live_
:< a tmpfs: the state of running services, such as Spark's control
   socket
|  _/applications_
:< the bundles installed for everyone, each in a folder by its short
   name (the last part of its ID: _notes_ for _org.example.notes_; a
   folder from before keeps the ID until the machine moves it), and
   _commands_, a link by each of their commands, which every session's
   *PATH* names; each person's own are in _applications_ in their home
|  _/users_
:< the users' homes, and in _.app-data/NUMBER_ what the apps of the
   person of that number keep, a folder for each by its name, which the
   app itself finds at _app-data/NAME_ in the home: only that app, those
   the person lets read it and an administrator reach it (*bundled*(8))
|  _/shared_
:< files that users and services share
|  _/snapshots_
:< on Dukovo's root, its _@snapshots_ subvolume, read-only: the
   snapshots *snap*(1) keeps, a folder for each subvolume (ADR 0461);
   an empty folder with no _@snapshots_ to mount, as on the live system
|  _/tmp_
:< a tmpfs: temporary files; a person's sessions see their own,
   _/system/live/authd/tmp/_*number*, in its place (*authd*(8))
|  _/devices_
:< the devices
|  _/processes_
:< the processes (*radix-proc*(5))
|  _/kernel_
:< the kernel's view of the hardware and its settings (*radix-sysfs*(5))
|  _/volumes_
:< a tmpfs: disks, USB sticks and SD cards, one directory each
|  _/network_
:< in a person's sessions, the folders of other computers that they
   connected to (*remote-files*(8)): each person has their own
|  _/phones_
:< in a person's sessions, their phones and cameras that are plugged in
   (*phone-files*(8))

Unix's names for these are symbolic links in the root, for Unix
programs, scripts and people: _/bin_ and _/sbin_ lead to
_system/commands_, _/usr_ to _system_, _/etc_ to _system/settings_,
_/var_ to _system/state_, _/run_ to _system/live_, _/dev_ to _devices_,
_/proc_ to _processes_ and _/sys_ to _kernel_; _/system/state/run_
leads to _../live_, so that _/var/run_ is _/run_. The root's _.hidden_ file lists them, one name a line, and
*ls*(1) and the shell's completion leave the names it lists out, unless
asked for every name (*ls -a*), as the file manager will.

The boot archive has the same for _/system_: _bin_ leads to _commands_,
_lib_ to _libraries_ and _share_ to _resources_, so _/usr/bin/env_,
_/usr/lib/ld.so_ and _/usr/share/man_ are there too, and
_/system/.hidden_ lists them.

Until the root filesystem is on a disk (Btrfs, Phase 10), _/applications_,
_/users_ and _/shared_ are empty directories of the root's tmpfs.

# VOLUMES

At boot the kernel finds each disk, reads its partition table (MBR or
GPT) and names the disk and its partitions as Linux does: _vda_, _vdb_ for
virtio disks, _sda_, _sdb_ for SATA disks and those on virtio SCSI
adapters (ADR 0327), in their controllers' order on PCI, then USB ones
(sticks, card
readers and USB disks, each taking the lowest letter free, at boot in the
order they were found), _nvme0n1_, _nvme0n2_ for the
namespaces of the first NVMe controller and _nvme1n1_ for the second's
(those an Intel VMD keeps, when the firmware's storage is set to RST or
RAID, named as the others are; ADR 0249),
_mmcblk0_, _mmcblk1_ for the slots of SD card readers on PCI, SD host
controllers and Realtek's readers alike, each named at boot, empty or
not, and keeping its name whatever card is in it (ADR 0247, ADR 0437,
ADR 0448), and for an eMMC soldered to the board (ADR 0439),
_vda1_ for a partition, and _nvme0n1p1_ or _mmcblk0p1_ after a name that
ends in a digit.
A USB disk plugged in later appears then, and one unplugged leaves
_/devices_ and _/kernel/block_ with its partitions, its letter free for
the next; a filesystem mounted from it stays mounted, its requests
failing (ADR 0161).
When the machine is powered off or restarted, every disk's write cache is
emptied and each NVMe controller is shut down. Each
appears in _/devices_ and _/kernel/block_. As on Linux, an entry that starts past
the disk's end is skipped, an MBR one that reaches past it is cut to end
there, and an extended partition shows only its first two sectors. Spark
mounts the FAT, exFAT, NTFS, Btrfs, ext4, UDF or ISO 9660 filesystem of
each partition, or of each disk with no partition table, at
_/volumes/_*name*,
read-write, or read-only when the device is, for NTFS when Windows left
it dirty, hibernated or with changes in its log to replay, or when
Radix cannot grow its master file table (ADR 0237; *remount*(8) writes
a hibernated one anyway, ADR 0238), for exFAT when it
has two tables (TexFAT)
or its medium reported a failure, for Btrfs when it uses a feature
Radix does not write yet (named holes, without *no-holes*, or quotas),
and for ext4 (and ext2 and ext3) when it does: no extents, quotas,
inline data, encryption, case folding, MMP, fast commits or a journal on
another device. UDF and ISO 9660 (with Rock Ridge's POSIX names, modes
and links, or Joliet's Unicode names) are only read (ADR 0245). A mount
replays the journal Linux left on ext4, and the log of fsyncs it left on
Btrfs. A device with
none of them is left alone, and so is an EFI system partition, which
boots the machine and is not one of the user's volumes. Spark mounts the
disks found at boot, USB sticks plugged in then among them. Those
plugged in later *volumed*(8) mounts the same way, at _/volumes/_*label*,
their filesystem's label; it unmounts the volumes of a disk pulled out,
and *eject*(1) unmounts one before its disk is pulled out. A FAT, exFAT or
NTFS on USB it mounts for the person at the graphical sign-in's screen, who
alone reads and writes it, and one that was in at boot it mounts again for
the first person who comes there (ADR 1223).

A disk or partition in _/devices_ is read and written raw, at any offset and
length, with nothing cached between, as Linux's are when opened with
*O_DIRECT*; *fsync*(2) empties the disk's write cache, and *ioctl*(2)
takes Linux's requests for its size, sector size and discards, and
Dukovo's for turning on and off the swap area *mkswap*(8) made on it
(*radix-block*(2), *swapon*(8)). While its swap area is on, writes to
the device and mounts of it fail with *in_use* (EBUSY). The whole sectors of a transfer that starts on a
sector's boundary, into or out of memory on a sector's boundary (an
aligned *posix_memalign*(3) or *mmap*(2) buffer), go straight between
the disk and the program's memory; the rest is copied. A write that
covers part of a sector reads the rest of the sector first. A sector is
the disk's own: 512 bytes, or 4096 on a disk of 4 KiB sectors, which
*BLKSSZGET* gives, and which a discard must cover whole. Writing to
a disk that holds a mounted filesystem damages the filesystem, as on
every system.

Once *rdisk*(8) has written a disk's partition table, it asks the kernel
to read the table again (*BLKRRPART*, ADR 0301). A partition the new
table has where it was, of the size it was, stays as it is, open or
mounted; one the table no longer has leaves _/devices_ and
_/kernel/block_, and every request on it fails with *io*; one new to the
table appears. If a partition that would go or change is mounted, swap
that is on, a disk of a mounted Btrfs or an unlocked BitLocker volume,
or the disk itself is, nothing changes and the request fails with
*in_use* (EBUSY). Dukovo's own request says what uses a device, which
*rdisk*(8) and the *mkfs*(8) tools ask before they write.

_/devices/disk_ leads to _/system/live/disk_, where links name each
disk and partition by what it holds, as udev's do on Linux (ADR 0303):
_by-uuid/_ and _by-label/_ by its filesystem's UUID and label,
_by-partuuid/_ and _by-partlabel/_ by its GPT entry's GUID and name. A
space in a name is _\\x20_ and a slash _\\x2f_. *volumed*(8) keeps them,
and the tools that change a disk's table or filesystem renew them.

# DIAGNOSTICS

Errors of files and directories are in the *file* domain (2) of the
status word (*radix-errors*(2)): *not_found*, *exists*, *not_directory*,
*is_directory*, *not_empty*, *read_only*, *no_space*, *name_too_long*,
*bad_name*, *outside*, *cross_mount*, *in_use*, *io*, *corrupt*,
*too_big*, *unknown_filesystem*, *not_block_device*, *no_device*,
*too_many_links* (ELOOP), *not_link* (EINVAL), *too_many_names*
(EMLINK), *quota_exceeded*, *denied*, *no_attribute* and *unmounted*
(ENODEV), each with the POSIX errno it maps to.

The kernel logs each disk, partition and mount:

```
Disk: vda is a virtio block device of 32 MiB at 0000:00:03.0, 512 bytes a block, write cache, discards, MSI-X vector 0x50
Disk: vda has no partition table; it is used whole
Disk: AHCI 1.0 controller at 0000:00:1f.2: 6 ports, 32 command slots, NCQ, MSI vector 0x54
Disk: sda is a SATA disk of 64 MiB on AHCI port 0: QEMU HARDDISK, 512 bytes a block, NCQ depth 32, write cache, TRIM
Disk: sdb is an ATA disk of 32 MiB on the IDE primary channel at 0000:00:03.0, master: QEMU HARDDISK, 512 bytes a block, write cache
Disk: nvme0 is an NVMe 1.4 controller at 0000:00:04.0: QEMU NVMe Ctrl, firmware 8.2.2, 4 I/O queues of 63 commands, an MSI-X vector for each of 4 CPUs, shadow doorbells, scatter gather lists
Disk: nvme0n1 is an NVMe namespace of 64 MiB: QEMU NVMe Ctrl, 512 bytes a block, write cache, deallocates
Disk: the Intel VMD at 0000:00:0e.0 keeps PCI segment 1000, buses 224 to 225: 1 bridge, 1 device, in 1024 KiB of its memory and 0 KiB of its prefetchable memory
Disk: mmcblk0 is an SD card of 64 MiB in the SD card reader at 0000:00:05.0, slot 1: QEMU!, High Speed at 26 MHz on a 4-bit bus, a version 2.00 reader
Files: mounted fat from vda on /volumes/vda, labelled RADIX16
```

An NVMe controller behind a VMD is logged at its place in the VMD's
segment, as _1000:e1:00.0 behind the VMD at 0000:00:0e.0_, and *polled*.

*Files: the owner record of node* _n_ *does not parse; it shows its real owner*
	A file reached through a capability with a user map has a record
	(see *OWNER RECORDS*) that is not in containers/storage's form, and
	shows its real owner, group and mode instead. It is logged once
	each time the file's record is read from its disk. To see the
	record, read the attribute through a capability without the map.

*Disk:* _name_*: a read of* _n_ *sectors from sector* _s_ *failed after* _t_ *tries:* _why_
	A request failed for good, and the program that made it got *io*
	(EIO). It names the request (*a read*, *a write*, *a discard* or
	*a flush*), how many times it went to the disk when more than once,
	and what the disk said: for NVMe, its status (*unrecovered read
	error*, *write fault*, ...), otherwise *an I/O error*. At most 10
	such lines are logged for each disk in 5 seconds.

*Disk:* _name_*: an error stopped its port (status* _bits_*); it runs again (*_n_* errors since boot)*
	A SATA disk reported an error, or the link to it failed, and the
	port was restarted. The commands in flight go again, five times at
	most, and the one the disk names as failed ends in *io* (EIO). The
	status bits are the port's interrupt status (AHCI's PxIS).

*Disk:* _name_*: a request went unanswered for 30 s; the link was reset, and what was in flight goes again*
	A SATA disk stopped answering, and its link was reset.

*Disk: the SATA controller at* _address_ *is in IDE mode, which runs one command at a time on each channel, with no queuing or hot-plug: setting it to AHCI in the firmware's setup lets its disks run faster*
	The firmware set a SATA controller to IDE mode, so that it shows
	itself as an IDE controller, and a disk on it says it is Serial
	ATA. Its disks work, more slowly than on AHCI: one command at a
	time on each channel, and none of TRIM, SMART or hot-plug. Setting
	the controller to AHCI in the firmware's setup needs nothing else
	of Dukovo, which drives both.

*Disk: a request on the IDE controller's* _channel_ *went unanswered for 30 s; the channel was reset, and what was in flight goes again*
	An IDE or SATA disk in IDE mode stopped answering, and its channel
	was reset (a software reset of both its disks).

*Disk: a request to the SD card in the reader at* _place_ *went unanswered for 30 s; the slot was reset, and what was in flight goes again*
	An SD card stopped answering, and its slot's command and data
	lines were reset; the card is stopped (CMD12) before the request
	goes again.

*Disk: could not set up the Intel VMD at* _address_*:* _why_*; the disks behind it are not seen (setting the firmware's storage to AHCI shows them)*
	The firmware keeps the NVMe disks behind a VMD, and the kernel
	could not set up its domain: its devices need more memory than
	the VMD's windows have, more than 32 functions are behind it, or
	its registers say what the kernel does not know. Setting the
	firmware's storage to AHCI (not RST, RAID or Intel Optane) puts
	the disks back on the machine's own PCI buses.

*Disk:* _name_*: a request went unanswered for 30 s; the controller was reset, and what was in flight goes again*
	An NVMe controller stopped answering, or said it failed, and was
	disabled and enabled again, its queues made again. When it does
	not come back, the line ends instead in *its disks are gone, and
	their requests fail*.

	When the disk does not come back, or another one is there after
	the reset, the line ends instead in *the disk is gone, and its
	requests fail*: every request to it fails from then on, until the
	next boot.

*Files: writing back to a disk failed:* _error_*; changes stay in memory*
	A sync by the writeback thread failed; the dirty pages stay in
	memory and are tried again at the next sync.

# LIMITS

- virtio block devices, disks on virtio SCSI adapters (found at boot),
  SATA disks on AHCI controllers, ATA and SATA
  disks on IDE controllers (and SATA controllers in IDE mode), with
  CompactFlash cards in IDE adapters (by PIO; ADR 0446), NVMe
  namespaces, USB disks, over the Bulk-Only Transport or USB Attached
  SCSI (UAS), SD, SDHC, SDXC and MMC cards in SD card readers on PCI,
  put in at boot or later (ADR 0437), and eMMCs (ADR 0439), have
  drivers; a reader without ADMA2, or whose ADMA2 is broken, moves data
  by SDMA (ADR 0445). Realtek's card readers on PCI, the RTS5209,
  RTS5227, RTS5229, RTS522A, RTS5249, RTS525A, RTL8402, RTL8411 and
  RTL8411B, take SD, SDHC and SDXC cards at High Speed at most (ADR
  0448); the RTS5260 and Realtek's newer readers are not driven. Port multipliers, optical drives, disks with
  logical sectors larger than 4096 bytes and NVMe namespaces with
  metadata are not supported. NVMe controllers behind an Intel VMD are
  polled, as the VMD's interrupts are not routed yet, and the AHCI
  controllers some VMDs keep are not used: setting the firmware's
  storage to AHCI has both drive at full speed.
- FAT has no journal: a power cut in the middle of a write can leave lost
  clusters, which *fsck.fat* finds and frees, as on every system.
- There is no name cache, disks other than USB ones are not plugged in
  or out while the machine runs, and FAT files are read a page per
  request (Btrfs reads ahead).

# SEE ALSO

*radix-directory*(2), *radix-file*(2), *radix-block*(2), *radix-ring*(2),
*radix-errors*(2),
*radix-user-map*(2), *radix-proc*(5), *radix-sysfs*(5), *radix-capabilities*(7),
*radix-processes*(7), *radix-containers*(7), *scrub*(8), *spark*(8), *subvolume*(8)
