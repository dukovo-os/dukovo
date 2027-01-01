<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Files, the directory hierarchy and /volumes

This chapter describes files in Dukovo: the layout and the rules that
the shell and every program see. The full reference is radix-files(7);
`/processes` and `/kernel` are in radix-proc(5) and radix-sysfs(5).

## The directory hierarchy

Every boot, Spark, the first program, builds the same tree. Each folder
is named for what it holds:

| Path | What it holds |
| --- | --- |
| `/system` | The operating system: programs and the system's own files, read-only |
| `/system/commands` | The programs, where the shell finds commands |
| `/system/libraries` | The libraries, the dynamic linker and the locales |
| `/system/resources` | What else the programs read: manual pages, terminal descriptions, the PCI ID database, the licenses, the default settings |
| `/system/settings` | The system's settings |
| `/system/state` | The system's changing data: logs, caches |
| `/system/live` | The state of running services: sockets, locks, process IDs, in memory |
| `/applications` | Applications |
| `/users` | Each user's home |
| `/shared` | Files that users and services share |
| `/tmp` | Temporary files, in memory, gone at the next boot; each person has their own |
| `/devices` | Devices: `null`, `zero`, `random`, `urandom`, one per disk and partition, the terminals (`ptmx`, `tty`, `pts/`), `shm/`, the memory programs share, and `crashdump`, the kernel's dump of the previous boot's panic, which only root reads |
| `/processes` | The processes, the mounts, memory and uptime, as text |
| `/kernel` | The kernel's view of the hardware and its settings, one value per file |
| `/volumes` | Disks, USB sticks and SD cards, one directory each |

## The Unix names

Unix programs and scripts look for `/bin/sh`, `/usr/bin/env`,
`/dev/null`, `/proc`, `/etc` and `/var/log`, and so do people who know
Unix. Each of those names is a symbolic link in the root to the folder
that holds what it stands for:

| Unix name | Leads to |
| --- | --- |
| `/bin`, `/sbin` | `/system/commands` |
| `/usr` | `/system` |
| `/system/bin`, `/system/lib`, `/system/share` | `/system/commands`, `/system/libraries`, `/system/resources` |
| `/etc` | `/system/settings` |
| `/var` | `/system/state` (and `/var/run` to `/system/live`) |
| `/run` | `/system/live` |
| `/dev` | `/devices` |
| `/proc` | `/processes` |
| `/sys` | `/kernel` |

`realpath` shows where a name leads:

```console test
# realpath /bin /etc /var/run
/system/commands
/system/settings
/system/live
```

Everything is still kept in one place, so `/etc/nanorc` and
`/system/settings/nanorc` are the same file. The links are hidden: the
root's `.hidden` file lists them (and `/system/.hidden` those in
`/system`), and `ls /` and the shell's Tab completion leave them out,
as the file manager will. `ls -a /` shows them, and Tab completes one
once its whole name is typed.

The system ships its default settings in
`/system/resources/default-settings`, and Spark copies each one that
`/system/settings` lacks into it at boot, so `/system/settings/nanorc`
is there to edit. An update adds new settings, renews those you never
edited, and [keeps your edits](updates.md#your-settings-after-an-update).

One of those settings is a link: `/etc/os-release`, which scripts read to
tell which system they run on, leads to `/usr/lib/os-release`, the file
each release carries. It says `ID=dukovo` and the version that runs, so
it changes with each update.

## Dukovo's root on a disk

An installed system's disk, which the installer makes and
`./ob image --installed` makes for a virtual machine, has a Dukovo root
partition, its third, holding Btrfs with data compressed with zstd. Each part
of the tree that changes is a subvolume of its own:

| Subvolume | Mounted at |
| --- | --- |
| `@system.a` | `/system`, read-only |
| `@settings` | `/system/settings` |
| `@state` | `/system/state` |
| `@applications` | `/applications` |
| `@users` | `/users` |
| `@shared` | `/shared` |
| `@snapshots` | `/snapshots`, read-only |

When Dukovo boots from a disk it can see that holds one, a SATA, NVMe,
virtio or USB disk, Spark mounts these from it, and settings, files and everything else
written there are kept from one boot to the next. `/processes/mounts`
shows each with its disk:

```text
sda5 /system btrfs ro label=dukovo-root
sda5 /system/settings btrfs rw label=dukovo-root
```

Booted from the install stick (`./ob image`) or a CD
(`./ob image --iso`), which run the live system, or from a disk with no
Dukovo root partition, `/system` is the system the boot loader loaded
and the rest is in memory: each boot starts afresh from the default
settings, and `/applications`, `/users` and `/shared` start empty. The
live system takes no disk's root and mounts none of the machine's
disks; the stick's own DUKOVO_LIVE partition, with the signed release
the installer installs, is mounted read-only.

The partition's top, with every subvolume in it, is mounted in
`/volumes` too, under the partition's name. `subvolume`(8) makes,
snapshots and removes subvolumes there, as Linux's `btrfs subvolume`
does. A snapshot holds what its subvolume held when it was made, and
shares the disk's blocks with it until either changes them, so it takes
room only for what changes since. A read-only snapshot of `/users`:

```sh
subvolume snapshot -r /users /volumes/sda5/@snapshots/users/monday
```

`snap`(1) does this for you: every day it makes a read-only snapshot of
`/users`, `/shared` and `/system/settings`, which `/snapshots` shows,
keeps those of the last 7 days and 4 weeks, and brings back a file
from them with `snap restore` (ADR 0461). `ls -l` marks a snapshot
`[snapshot, read-only]`, and `subvolume show` tells what it is a
snapshot of. The chapter on updates and snapshots says more.

A copy within Btrfs is a clone too: `cp` makes the copy share the
original's blocks, as `cp --reflink=auto` does on Linux, so a copy of a
large file takes no room and no time until one of the two changes.
`cp --reflink=never` copies the bytes, and `--reflink=always` fails
where a clone cannot be made, such as onto another filesystem.

`scrub`(8) reads every block of the root, both copies of its metadata,
checks each against its checksum and mends a bad copy from the good
one, as Linux's `btrfs scrub start -B` does:

```sh
scrub start /
```

To try it, boot the image as a SATA disk. QEMU keeps what is written
only until it stops:

```sh
./ob run --media disk
```

## Programs see only what they are given

Dukovo has no global root that every program can reach. A program gets
*directory capabilities*, handles to directories, and can reach only
what lies beneath them: a path that starts with `/`, or whose `..`
climbs above the directory it started from, is refused. A symbolic link
cannot lead out either: one whose target starts with `/` is followed
from the directory the program started from, as if that were the root.
Spark holds the root and decides what each program gets. This is how a
bundled application that asked for `documents: read-write` gets your
documents folder and nothing else.

## Shared memory

`/dev/shm` (`/devices/shm`) is memory that programs share, as on Linux:
a file there lives in memory until it is removed or the system stops,
and every program that maps it shares the same memory. Databases and
web servers keep their shared buffers and locks there, and so do
Python's `multiprocessing` and named semaphores. It holds files only,
up to half the machine's memory in all; `df /dev/shm` shows how much is
used. The same filesystem keeps the System V shared memory segments and
semaphores that programs such as PostgreSQL use, so a program whose
view has no `/devices/shm` has none.

A bundled application's sandbox is such a view: an app does not find
other programs' shared memory by name. What every program has instead
is `/devices/memory/new`, which makes a piece of shared memory with no
name each time it is opened. Only the program that opened it holds it,
and the programs it hands it to, which is how an app shares the picture
of its window with the desktop. That memory counts against the app's
own memory limit.

## /volumes

At boot the kernel finds each disk and reads its partition table, MBR or
GPT. Disks and partitions get the names Linux gives them: `vda`, `vdb` for
virtual disks, `sda`, `sdb` for SATA disks and the disks of a virtio SCSI
adapter or of Hyper-V's synthetic SCSI controller, as cloud machines
have, `nvme0n1`, `nvme1n1` for NVMe
drives, `vda1` for the first partition of `vda` and `nvme0n1p1` for the
first of `nvme0n1`. Spark then mounts
the FAT filesystem (FAT12, FAT16 or FAT32) or exFAT filesystem of each
partition, or of each disk with no partition table, at
`/volumes/<name>`, read-write, or its
Btrfs filesystem: Dukovo reads and writes Btrfs disks Linux made, and
checks every block and every sector of data against its checksum. It
reads files compressed with zlib, LZO or zstd and writes them
uncompressed; a Btrfs that uses a feature Dukovo does not write yet
(such as quotas, or one made without `no-holes`) is mounted read-only. Its
ext4 filesystem mounts too, read-write, and so do ext2 and ext3: Dukovo
replays the journal Linux left, checks every checksum, and gives a file
of an ext3 block map extents when it changes it. An ext4 that uses a
feature Dukovo does not write yet (such as quotas, inline data or
encryption) is mounted read-only. NTFS, which Windows formats its disks
with, mounts read-write too: compressed and sparse files, hard links,
and Windows' and WSL's links and junctions read as Windows wrote them,
names are found whatever their case, and a file that is encrypted or
kept in the cloud fails to read rather than reading as zeros. Dukovo
writes files, directories, renames and hard links as ntfs-3g does, with
names Windows can open, and compressed and sparse files as Windows
does. A symbolic link Dukovo makes is a Windows link when Windows can
follow it (a relative path of names Windows takes), and a WSL link
otherwise. A file so fragmented that where its clusters are overflows
its record goes on in more records, as Windows spreads it. A file's
alternate data streams, where Windows keeps where a download came from,
are its `user.` extended attributes, as ntfs-3g shows them:
`user.Zone.Identifier` is the stream `Zone.Identifier`. Encrypted
files, and files of so many names that Windows moved them out of their
record, are not written yet. An NTFS that Windows hibernated with
(Fast Startup), left dirty or with changes in its journal to replay is
mounted read-only, since writing it would lose Windows' changes: shut
Windows down fully (hold Shift as you choose Shut down) and Dukovo
writes it. When Windows cannot be started any more, `remount -w
--discard-hibernation /volumes/`*name* writes a hibernated NTFS anyway,
after a warning: what Windows left open is lost, and Windows checks the
disk at its next start. A disk or stick Windows encrypted with BitLocker
is unlocked with its password or its recovery key by `unlock` (unlock(8)),
and then mounted as a stick plugged in:

```
# unlock sdb
Password or recovery key for sdb:
unlock: sdb is unlocked as /devices/sdb-unlocked
```

Without a terminal, open the drive in Atlas: Dukovo asks for the password or the
recovery key, and no administrator is needed.

A disk or stick encrypted by Linux (LUKS) is unlocked the same way, with its
passphrase. `encrypt format sdb1` makes one (encrypt(8)): it is LUKS2, which
Linux opens too, and `unlock --lock sdb1` locks it again. Without one of its
passphrases its files are lost for good. If one does not open, `encrypt
status sdb1` says what its header holds and whether a copy of it is damaged.

A disc image written to a USB stick or kept on a
disk, ISO 9660 (with Rock Ridge's or Joliet's long names) or UDF (DVDs,
Blu-ray discs and Windows' installation media), mounts read-only, as a
disc is. Anything else is left alone.

Changes reach a FAT, exFAT or ext4 disk within five seconds, and a Btrfs
disk within 30 seconds, as on Linux, or at once when a program asks for
it, so a power cut loses at most the last five, or 30, seconds of
writes. A Btrfs disk is whole after a power cut at any moment: it holds
either a commit or the one before. So is an ext4 disk with a journal, as
`mkfs.ext4` makes them: Dukovo writes each commit to the journal first,
and the next mount, on Dukovo or Linux, replays it.

Virtual disks, SATA disks and NVMe drives have drivers: on the Dell, its
two SSDs are `sda` and `sdb`; on the Framework Desktop, its two
NVMe drives are `nvme0n1` and `nvme1n1`. On laptops whose firmware sets
the storage to RST or RAID, which hides the NVMe drives behind Intel's
Volume Management Device, they are found and named the same way, but
run more slowly: setting it to AHCI in the firmware's setup is better,
and changes nothing else for Dukovo. USB sticks, card readers and
USB disks are disks too, named after the SATA ones (`sdc` and on, on the
Dell), whether they speak the Bulk-Only Transport or, as USB 3 disks do,
USB Attached SCSI. A card in a laptop's own SD card reader is
`mmcblk0`, its partitions `mmcblk0p1` and on, as on Linux. Those plugged
in at boot are mounted as the others are. One plugged in later is mounted
by its filesystem's label, at `/volumes/<label>`, by volumed(8), which also
unmounts the volumes of a stick pulled out. A FAT, exFAT or NTFS stick that
was in at boot is at its label too once somebody signs in at the screen,
whose it is from then on. Before pulling one out, eject it, so that what it
holds is written first:

```
# ls /volumes
DUKOVOUSB  sda5
# eject DUKOVOUSB
```

A stick, a card or a disk you plug in at a USB port while you are signed in
at the screen is yours: you read and write it as you do your own folders,
without `elevate`, and no other account on the machine can read it. That
goes for FAT, exFAT and NTFS, which keep no owners of their own; a stick
with Btrfs or ext4 keeps the owners it holds. `findmnt` shows the number of
the account it belongs to:

```
$ findmnt -o TARGET,OPTIONS /volumes/PICTURES
TARGET            OPTIONS
/volumes/PICTURES rw,owner=1000
```

It stays yours until you eject it, also when another person signs in or you
lock the screen. A stick that was in when the machine started, or that went
in while nobody was signed in or the screen was locked, is everyone's to
read and only an administrator's to write, and becomes yours when you sign
in or unlock, unless a program has something on it open. Disks inside the
machine, and every disk of a machine without the graphical sign-in, are
always so. To have such a disk as your own, eject it and mount it for
yourself on a folder of yours (mount(8)):

```sh
elevate eject sdb1
mkdir ~/disk
elevate mount -o owner=ann sdb1 ~/disk
```

A drive that the whole family uses can be for everyone who has an account
on this machine: each of them then reads and writes it, whoever is at the
screen. An administrator puts the number its filesystem was made with,
which `blkid` prints as its `UUID`, into `drives.everyone` of
`/system/settings/files.json`, and the drive is everyone's each time it is
mounted here. `findmnt` shows it with `owner=everyone`:

```
$ elevate blkid sdb1
/devices/sdb1: LABEL="FAMILY" UUID="2612-2301" BLOCK_SIZE="512" TYPE="vfat"
$ cat /system/settings/files.json
{ "drives": { "everyone": ["2612-2301"] } }
```

`label` prints what a drive is called, and calls it something else, on the
drive itself, so that it has that name on every machine:

```
$ elevate label sdb1
FAMILY
$ elevate label FAMILY "SUMMER 26"
label: mounted the FAT filesystem of sdb1 at /volumes/SUMMER 26, for everyone here
```

A USB card reader, or a stick that says its medium is removable, is a
drive: it keeps its name with no card in it, at a size of 0, and
`lsblk -o NAME,SIZE,RM` shows `1` under `RM` (ADR 0430). The kernel looks
at it every two seconds. A card put in is mounted at its label as a
stick plugged in is, and one taken out has its volumes unmounted. While
a card's volume is mounted, the drive is told to lock it in, so that a
reader that can hold its card does; `eject` unmounts every volume on the
card and then has the drive eject it, and the drive stays, empty, for
the next card:

```
# eject SDCARD
# cat /kernel/block/sdc/size
0
```

A laptop's own SD card reader is such a drive too, a slot at a time:
each slot is named `mmcblk0` and on at boot, with a card in it or not,
and keeps its name whatever card is put in (ADR 0437). The kernel looks
at each slot every two seconds, and at once when a reader that
interrupts says a card went in or came out; a card put in is mounted at
its label, and one taken out has its volumes unmounted. An SD card cannot be pushed out, so
`eject` unmounts the card and has the reader let it go and turn its power
off: the slot is then empty, the card still in it, until it is taken out
and put in again. A card whose write-protect switch is set is mounted
read-only.

A card runs at the fastest bus speed both it and the reader have: High
Speed, up to 50 MHz, and with a reader of version 3.00 or later and a
UHS-I card, up to SDR104's 208 MHz at 1.8 V (ADR 0438). The kernel's log
names it, as in `High Speed at 50 MHz on a 4-bit bus`.

A laptop or board that boots from an eMMC, a MultiMediaCard soldered to
the board, has it as `mmcblk0` too, set up at boot, on an eight-bit bus
and at HS200's 200 MHz where both it and the controller can (ADR 0439).

Some readers need more than the specification says, such as Ricoh's
R5C822, R5U822 and R5U823 and JMicron's JMB38x, and the kernel drives
them as they need (ADR 0445); a reader without ADMA2 moves data by
SDMA. The kernel's log names such a reader, and what it does for it.

Many laptops' readers are Realtek's own, on PCI: the RTS5209, RTS5227,
RTS5229, RTS522A, RTS5249 and RTS525A, and those beside the RTL8402,
RTL8411 and RTL8411B network chips. Their slot is `mmcblk0` too, and
works as any other's, but a card runs at High Speed at most, 50 MHz,
and only SD cards are read: not MultiMediaCards or Memory Sticks (ADR
0448). The kernel's log names the chip, as in `a Realtek RTS5227
reader`. The RTS5260 and Realtek's newer readers are not driven yet.

A CompactFlash card in an IDE adapter is a disk named `sda` and on, as
the disks beside it are, and is read and written by PIO, a few megabytes
a second (ADR 0446). A CompactFlash card in a USB card reader is a USB
disk, a CFast card a SATA disk, and a CFexpress card an NVMe disk.

A CD, DVD or Blu-ray drive, on SATA, IDE or USB, is such a drive too,
named `cd0` and on, a `rom` under lsblk's `TYPE` (ADR 0431, ADR 0432).
A disc of data, ISO 9660 or UDF, is mounted read-only: at `/volumes/cd0`
when it is in the drive at boot, and at its label when put in later. A
disc written in several sessions is read from its last, which holds all
of it. While it is mounted, the drive keeps it in; `eject`, or the
drive's own eject button, unmounts it and opens the tray, unless a
program is using it. `/kernel/block/cd0/disc` says what is in the drive,
and a music CD or a blank disc is said, not mounted:

```
# cat /kernel/block/cd0/disc
dvd-rom data
# eject cd0
# dmesg | tail -2
Disk: cd0: its disc was ejected
volumed: cd0 has no disc in it now
```

A music CD's tracks are not files: `audiocd` lists them, with their
titles from the disc's CD-Text, plays them through the sound output,
and rips them to FLAC files, lossless and tagged with the titles, or to
WAV files with `--wav` (ADR 0447):

```
# audiocd
cd0: Lab Sessions, by Dukovo Lab
 1   0:05  First Light
 2   0:02  Static
2 tracks, 0:07
# audiocd rip --to /home/sam/Music
 1   0:05  /home/sam/Music/01 First Light.flac
 2   0:02  /home/sam/Music/02 Static.flac
# audiocd play 2
 2   0:02  Static
```

A drive that writes discs burns them with `burn`: a folder, made into an
ISO 9660 image with Rock Ridge and Joliet as it is written (and UDF with
`--udf`), an image, or with `--audio` WAV and FLAC files as a CD of
music, a track each (ADR 0449). It writes CD-Rs and CD-RWs, DVD±Rs and
DVD±RWs, DVD-RAMs, and BD-Rs and BD-REs, each its own way, and the disc
burned is mounted at its label as any disc put in is. `burn info` says
what is in the drive, `burn blank` erases a rewritable disc, and `mkiso`
makes an image of a folder without burning it:

```
# burn info
cd0: CD-R, blank, 737MB free
# burn --label 'Holiday 2026' /home/sam/Pictures/holiday
burn: cd0: writing 412MB to the CD-R
burn: cd0: 10% written
...
cd0: burned 201172 sectors on the CD-R
# ls /volumes
Holiday 2026
# burn --audio '01 First Light.flac' '02 Static.wav'
```

With a disc mounted again, the drive's button does the same:

```
# dmesg | tail -4
Disk: cd0: its eject button was pressed
Disk: cd0: its disc was ejected
volumed: the eject button of cd0 was pressed; unmounted /volumes/HOLIDAY_2026
volumed: cd0 has no disc in it now
```

A floppy drive on the PC's floppy disk controller is such a drive too,
named `fd0` or `fd1` after its number on the controller (ADR 0435). A
1.44 MB or 720 KB disk is read and written whole, with no partition
table, and mounted at `/volumes/fd0` when it is in the drive at boot,
and at its label otherwise; a write-protected disk is mounted read-only.
A USB floppy drive is one too, named `fd` with the first number the
PC's drives leave free (ADR 0436). A floppy drive cannot say that a
disk went in, so it is never polled: after putting a disk in, have the
drive looked at with `floppy look`, or `rdisk --reread`. A disk taken
out is found gone at the next read or look. `eject` lets the disk go,
since a PC floppy drive has no motor to push it out; take it out by
hand.

```
# floppy look fd0
fd0: a 1.44M disk
# dmesg | tail -3
Disk: fd0: a 1.44 MB disk went in
volumed: a medium went in fd0
volumed: mounted the FAT filesystem of fd0 at /volumes/DRIVERS
# eject DRIVERS
```

`floppy` lists the floppy drives, the sizes of disk each formats and
what is in it. `floppy format` formats the disk in a drive, reads it
back, makes a FAT filesystem on it and mounts it, as DOS's `format`
does; `-s 720K` formats a double-density disk, and `-n` gives the
filesystem a label.

```
# floppy format -n BACKUP fd0
floppy: formatting the disk in fd0 as a 1.44M disk
floppy: reading the disk back
floppy: making a FAT filesystem on it
floppy: mounted the FAT filesystem of fd0 at /volumes/BACKUP
```

`mkfs-fat` on a whole floppy disk writes a floppy's geometry in its
boot sector, as DOS's `format` does, so that other systems read it too.

When the machine is turned off or restarted, every disk's cache is
written out first, and each NVMe drive is told to shut down, as Linux
does, so that it does not count an unsafe shutdown. A read or write a
disk fails shows in the kernel's log (dmesg(1)), with what the disk said.

Disk tools read and write the devices themselves, such as `/devices/sda`, at
any offset, with nothing cached between, and ask their size, sector size
and the rest with Linux's `ioctl` requests (radix-block(2)). A device
written by mistake loses what was on it, as on any system, so write to
one only with a tool made for it.

A disk or partition can also be swap, as on Linux: `mkswap /devices/vdb`
makes a swap area of it (one Linux made works too), `swapon
/devices/vdb` turns it on, and `swapoff` turns it off again, reading
back what was swapped out first. While it is on, programs' memory moves
out to it when memory runs short, and `free` and `swapon --show` show
how much is there; the disk itself cannot be written or mounted then. An
installed system turns its swap partition on at every start (ADR 0311).

## Partitioning and formatting disks

`rdisk` partitions a disk, GPT or MBR, with fdisk's commands: `p`
prints the table, `n` adds a partition, `t` sets its type (`efi`,
`swap`, `linux`, `dukovo-root`, `windows-data` and the rest `l` lists),
`d` deletes one, and nothing is written until `w`. A disk with no table
starts with a GPT. `rdisk -l` lists every disk's table, and `rdisk
--script layout.json /devices/vdb` applies a layout file
(rdisk-layout(5)), with `--dry-run` to see what it would write first:

```
# rdisk /devices/vdb
Welcome to rdisk. Nothing is written to /devices/vdb until you write it with w.
/devices/vdb has no partition table; rdisk starts a new GPT (o starts an MBR instead).

Command (m for help): n
Partition number (1-128, default 1):
First sector (34-209715166, default 2048):
Last sector, +/-sectors or +/-size{K,M,G,T,P} (2048-209715166, default 209715166): +512M
Partition 1 is added: 'Linux filesystem', 512 MiB.
Command (m for help): t
Selected partition 1
Partition type or alias (l lists them): efi
Partition 1's type is now 'EFI System' (was 'Linux filesystem').
Command (m for help): w
The partition table is written.
The kernel has read it; its partitions are in /devices.
```

rdisk refuses to change a partition that is mounted or swap that is on,
or a disk in use as a whole; it adds partitions beside mounted ones,
and the new ones appear in `/devices` at once. Then `mkfs -t fat`,
`mkfs.fat` or `mkfs-fat` makes a FAT filesystem (FAT32 for an EFI
system partition, `-F 32`), `mkfs.exfat` an exFAT one for a stick, and
`mkswap` a swap area; `fsck.fat` checks a FAT volume and `fsck.fat -a`
mends it. Each disk and partition is also named by what it holds, as
on Linux: `/devices/disk/by-label/EFI`, `/devices/disk/by-uuid/…`,
`by-partlabel` and `by-partuuid` (and `/dev/disk/…`, the same).

### Growing a partition onto a larger disk

A disk can grow under its table: a virtual machine's disk made larger, or
an image copied to a larger disk, as a cloud machine's is. `rdisk --grow`
grows the last partition, or the one named by its number, into the free
space after it, even while it is mounted, and moves a GPT's backup to the
disk's new end; `device resize max` then grows the Btrfs on it, while it
is in use, named by a folder it holds, such as `/system/settings` for
the root's (ADR 0327):

```
# rdisk --grow /devices/vda
/devices/vda3 grows from 3.9 GiB to 49.9 GiB.
The partition table is written.
The kernel has read it; its partitions are in /devices.
# device resize max /system/settings
Resized device id 1 of '/system/settings' to 49.9 GiB
```

A partition that already reaches the free space's end is left as it is,
which is not a failure.

## Trying it in QEMU

Make a FAT disk image with a file on it, on Linux Mint or Ubuntu:

```sh
sudo apt install dosfstools mtools
mkfs.fat -C -n MYDISK disk.img 32768
echo "Hello from the host" > hello.txt
mcopy -i disk.img hello.txt ::/hello.txt
```

Boot Dukovo with it as a virtio disk:

```sh
./ob run -- -drive file=disk.img,if=none,id=d0,format=raw -device virtio-blk-pci,drive=d0
```

or as an NVMe drive, `/volumes/nvme0n1`:

```sh
./ob run -- -drive file=disk.img,if=none,id=d0,format=raw -device nvme,serial=test,drive=d0
```

The boot log shows the disk and the mount, and the shell on the screen
finds the file there (`ls /volumes/vda`, `cat /volumes/vda/hello.txt`):

```text
Disk: vda is a virtio block device of 32 MiB at 0000:00:03.0, 512 bytes a block, write cache, discards, MSI-X vector 0x50
Disk: vda has no partition table; it is used whole
Files: mounted fat from vda on /volumes/vda, labelled MYDISK
spark: mounted the FAT filesystem of vda at /volumes/vda
```

After QEMU stops, check what Dukovo wrote with the host's tools:

```sh
fsck.fat -n disk.img
mdir -i disk.img ::/
```

The `storage` boot test (`./ob test --case storage`) does all of this
with four disks: it writes files from a Dukovo program, checks them with
`fsck.fat` and mtools, writes one more from the host, reboots, and checks
that every byte reads back.

A Btrfs disk works the same way:

```sh
sudo apt install btrfs-progs
mkdir files && echo "Hello from the host" > files/hello.txt
truncate -s 128M btrfs.img
mkfs.btrfs -L MYBTRFS --rootdir files btrfs.img
./ob run -- -drive file=btrfs.img,if=none,id=d0,format=raw -device virtio-blk-pci,drive=d0
```

```text
Files: mounted btrfs from vda on /volumes/vda, labelled MYBTRFS
spark: mounted the Btrfs filesystem of vda at /volumes/vda
```

An exFAT disk, as SD cards and large USB sticks come formatted, works
the same way too. No tool on Linux copies a file onto one without
mounting it, so make it on the host with `sudo mount`, or let Dukovo
write it:

```sh
sudo apt install exfatprogs
truncate -s 64M exfat.img
mkfs.exfat -L MYEXFAT exfat.img
./ob run -- -drive file=exfat.img,if=none,id=d0,format=raw -device virtio-blk-pci,drive=d0
```

```text
Files: mounted exfat from vda on /volumes/vda, labelled MYEXFAT
spark: mounted the exFAT filesystem of vda at /volumes/vda
```

After QEMU stops, `fsck.exfat -n exfat.img` checks what Dukovo wrote.
The `exfat-write` boot test writes two such disks, checks them with
`fsck.exfat`, reads them back on the host with The Sleuth Kit and after a
reboot. A volume with two tables (TexFAT) mounts read-only.

The `btrfs` boot test (`./ob test --case btrfs`) reads every file of two
such disks and checks each byte on the host; `btrfs-write` writes two
such disks, then checks them with Linux's `btrfs check` and reads them
back on the host and after a reboot, `btrfs-power-cut` cuts the
power while a disk is being written, `btrfs-log` mounts a disk Linux
left with changes in its log of fsyncs alone, which the mount replays as
Linux does, and `btrfs-raid` writes a RAID1 of two disks, then pulls one
out, reads everything back from the other, and puts a third disk in its
place with `replace`; `btrfs-raid-pull` fails a disk at a random write
while it is written, then brings it back and scrubs; and `btrfs-stress`,
the long stress run, has four workers make random changes to two disks at
once for two minutes, then checks the disks with `btrfs check` and every
file after a reboot. Dukovo writes the log of
fsyncs too: an `fsync` of a file writes only what changed of it, as
Linux does, and Linux replays Dukovo's log after a power cut.

A Btrfs of several disks mounts from any of them, once, at
`/volumes/<first disk>`. With a disk missing it still mounts if the
others hold a copy of all of it, and the kernel log warns:

```text
Btrfs: vda: 1 of its 2 disks missing; mounted from the copies on the others. Replace the missing (device ID 2), or a disk more lost may lose data
```

It goes on saving files for as long as the disks left have room, and `df`
shows that room. What it saves meanwhile has a copy fewer, on a mirror of
two disks only one, until the missing disk is replaced or comes back.

A disk that fails while the filesystem is mounted is left out, and the
log says so within seconds. When it comes back, the mount warns that it
missed changes; it is read only after the others until `scrub start
/volumes/vda` catches it up.

`replace`(8) puts a new disk in the place of a missing one, or of one
that is failing, and rebuilds onto it from the copies on the others, as
Linux's `btrfs replace start -B` does. A missing disk is named by its
device ID, which the warning gives, 2 here for the second disk:

```sh
replace start 2 /devices/vdc /volumes/vda
```

`device`(8) adds a disk to the filesystem or takes one out, and
`balance`(8) moves its chunks, as Linux's `btrfs device` and `btrfs
balance` do. A filesystem of one disk becomes a RAID1 of two with:

```sh
device add /devices/vdb /volumes/vda
balance start -dconvert=raid1 -mconvert=raid1 /volumes/vda
```

A disk is taken out, its chunks moved to the others first, with
`device remove 2 /volumes/vda`. Unlike Linux, a balance gives each
snapshot its own copy of the blocks it moves (ADR 0159).

`quota`(8) keeps Btrfs's simple quotas, as Linux's `btrfs quota enable
--simple` does (ADR 0170): each subvolume's quota group counts what it
wrote, and a limit stops writes past it with `EDQUOT`:

```sh
quota enable /volumes/vda
quota limit 10g 0/256 /volumes/vda
quota show -r /volumes/vda
```

An ext4 disk, the kind most Linux machines use, is made the same way:

```sh
sudo apt install e2fsprogs
mkdir files && echo "Hello from the host" > files/hello.txt
truncate -s 64M ext4.img
mkfs.ext4 -L MYEXT4 -d files ext4.img
./ob run -- -drive file=ext4.img,if=none,id=d0,format=raw -device virtio-blk-pci,drive=d0
```

```text
Files: mounted ext4 from vda on /volumes/vda, labelled MYEXT4
spark: mounted the ext4 filesystem of vda at /volumes/vda
```

After QEMU stops, `e2fsck -fn ext4.img` checks what Dukovo wrote, and
`debugfs -R "ls -l /" ext4.img` lists it. The `ext4-write` boot test
writes two such disks, checks them with `e2fsck`, reads them back on the
host with `debugfs` and after a reboot, and `ext4-power-cut` cuts the
power while a disk is being written, then checks that `e2fsck`'s replay
of the journal leaves a whole volume.

An NTFS disk is made with ntfs-3g's tools, which copy files in without
mounting it:

```sh
sudo apt install ntfs-3g
truncate -s 64M ntfs.img
mkntfs -q -F -Q -L MYNTFS ntfs.img
echo "Hello from the host" > hello.txt && ntfscp ntfs.img hello.txt /hello.txt
./ob run -- -drive file=ntfs.img,if=none,id=d0,format=raw -device virtio-blk-pci,drive=d0
```

```text
Files: mounted ntfs from vda on /volumes/vda, labelled MYNTFS
spark: mounted the NTFS filesystem of vda at /volumes/vda
```

The `ntfs` boot test reads two such disks back, one of them filled
through ntfs-3g with links, junctions, hard links and compressed and
sparse files. `ntfs-write` writes two, and checks them on the host with
ntfs-3g's `ntfsresize --info` and `ntfsfix -n` and reads them back with
The Sleuth Kit and after a reboot. `ntfs-power-cut` cuts the power while
the storage test writes one: what was synced before must be there, and
the disk marked to be checked, or, cut just after a sync, clean and
sound. In CI, Windows' own `chkdsk` checks every volume the NTFS host
tests write, those power cuts left included. The `bitlocker` boot test
unlocks a stick BitLocker To Go encrypted at the console, writes it, and
has dislocker decrypt it on the host.
