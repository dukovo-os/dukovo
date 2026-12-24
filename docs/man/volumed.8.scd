volumed(8) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

volumed - mount the volumes plugged in after boot by their labels

# SYNOPSIS

*volumed*

*volumed --list*

# DESCRIPTION

volumed mounts each disk or partition plugged in after boot at
_/volumes/_*label*, its filesystem's label, as udisks does on Linux for a
desktop's removable media (ADR 0163). Spark runs it as the *volumed*
service. A volume whose filesystem has no label is mounted at
_/volumes/_*name*, its name in _/devices_, as Spark mounts the disks
there at boot; one whose label another volume has is mounted at
_/volumes/_*label*-*name*. A label's slashes become underscores.

It mounts FAT, exFAT, NTFS, Btrfs, ext4, UDF and ISO 9660 as Spark does
at boot (*spark*(8)): FAT, exFAT and NTFS are tried first, UDF and ISO
9660 (discs, and the images of them on USB sticks) last, and a
filesystem the
disk or Radix cannot write (such as an NTFS that Windows hibernated
with) is mounted read-only. A disk with partitions has each of them
mounted, and an EFI system partition is left alone, as Windows, macOS
and udisks leave it. An install stick's DUKOVO_LIVE partition, with the
signed release on it, is always mounted read-only (ADR 0308). A volume BitLocker locked is left for *unlock*(8),
and the volume it unlocks, _/devices/_*name*-unlocked, is mounted as
one plugged in (ADR 0240).

volumed does nothing until the kernel says that its devices, or what is
mounted, changed (_/kernel/device_changes_, *radix-sysfs*(5), ADR 0821).
It then waits until they have stayed as they are for half a second, and
for five seconds at most, and looks at _/kernel/block_: the kernel shows
a disk before its partitions, and a look between the two would find a
disk with none.

A partition that appears on a disk that was there already was made by
partitioning it (*rdisk*(8)), not plugged in: volumed leaves it
unmounted, for its maker to put a filesystem on (ADR 0301):

```
volumed: vda3 is new on vda, which was partitioned again; left unmounted
```

When a disk is pulled out, volumed unmounts what is mounted at
_/volumes_ from it and its partitions, including what Spark mounted
there at boot, and removes the directories, also while a program has a file
on it open: the disk finds its place free when it comes back. Unmount a
volume with *eject*(1) before pulling its disk out, so that what it holds
is written first.

A drive whose medium comes and goes, such as a card reader's slot
(_/kernel/block/_*drive*_/removable_ is *1*, ADR 0430), stays when its
medium comes out; Spark leaves it alone at boot when it has none. Its
_media_changes_ count moves each time a medium goes in or comes out, and
when it has, volumed takes the drive's old partitions as gone and its
new ones as plugged in, though a partition of the new medium may have an
old one's name: a card put in is mounted as a stick plugged in, never
taken as partitioned again, and one taken out has its volumes unmounted.
volumed reads the counts before and after it lists _/kernel/block_, and
lists again if they moved between, so that a medium swapped while it
looked is not missed. A disk that is pulled out and plugged in again before
volumed has looked, as one with a loose plug, goes the same way: it has the
name it had and another number (_/kernel/block/_*disk*_/diskseq_).

```
volumed: a medium went in sdc
volumed: mounted the FAT filesystem of sdc1 at /volumes/SDCARD
volumed: sdc1 is gone; unmounted /volumes/SDCARD
volumed: sdc has no medium in it now
```

The old medium's volumes are those mounted when volumed last looked: a
volume mounted since, as *floppy*(1) mounts the disk it formats, is
taken to be of the medium in the drive now, and stays mounted.

```
volumed: a medium went in fd0
volumed: fd0 is mounted at /volumes/LABFMT already
```

A CD, DVD or Blu-ray drive (ADR 0431) is such a drive, named *cd0* and
on, and volumed says what disc went in it from its _disc_ file. A disc
of data has no partitions: the drive itself is mounted, read-only, at
the disc's label. A music CD or blank disc is not read, and only said:

```
volumed: a disc (dvd-rom) went in cd0
volumed: mounted the UDF filesystem of cd0 at /volumes/HOLIDAY_2026, read-only
volumed: cd0 has no disc in it now
volumed: a music CD went in cd0; its tracks are not files, and it is not mounted
volumed: a blank disc (dvd+r) went in cd0; nothing to mount
volumed: a disc went in cd0, but it cannot be read
```

A drive keeps a mounted disc in, and when its eject button is pressed,
the kernel counts the press in its _eject_requests_ file (ADR 0432).
When that count moves, volumed unmounts the disc's volumes and ejects
it, as *eject*(1) does; a volume that cannot be unmounted, being in
use, keeps the disc in:

```
volumed: the eject button of cd0 was pressed; unmounted /volumes/HOLIDAY_2026
volumed: cd0 has no disc in it now
volumed: the eject button of cd0 was pressed, but /volumes/HOLIDAY_2026 cannot be unmounted: Device or resource busy; the disc stays in
```

For Atlas and the desktop volumed keeps the list of the drives in
_/system/live/disk/drives.json_ (ADR 1223): the one Dukovo is on, those
inside the machine that are mounted for people, and what is plugged in, with
what each is, how large, and whose. Of those a person can pull out, USB
disks, memory cards and optical discs, it tells in notifications
(*notifyd*(8)) that go by the name *USB* (ADR 1209). One that comes after volumed
started is announced as _NAME_ *is ready*, with the room free on it and
the buttons *Open* and *Eject*. One that cannot be read is announced
with why. The notification goes when the volume does. Those there at the
start are not announced.

_NAME_ *was pulled out too soon* says that what was being written may be
lost. It comes when a disk goes and the kernel still holds changes to a
volume of it that the disk never saw, whoever made them, which is what
*unwritten* in _/processes/mounts_ says (*radix-proc*(5)).

volumed takes the disks there are when it starts as done: Spark has
mounted them. It looks at _/kernel/block_ (*radix-sysfs*(5)) every
second for disks and partitions that come or go, and writes a line of
each change, which Spark puts in the kernel log:

```
volumed: watching for volumes; 5 disks and partitions now
volumed: sdb is gone; unmounted /volumes/sdb
volumed: mounted the FAT filesystem of sdb at /volumes/DUKOVOUSB
volumed: sdc is a locked BitLocker volume; `unlock sdc` unlocks it
```

volumed also keeps the links in _/devices/disk_ that name each disk and
partition by its filesystem's UUID and label, and its GPT entry's GUID
and name (ADR 0303; *radix-files*(7)): at its start, and whenever disks
and partitions come or go.

Its service file also gives it _/processes_ and _/system/live/notify_,
for the desktop's list and notifications, and the disks, *files.disks = "read-write"*, which
are every disk and partition at _/devices_ as they come and go and
nothing else of it (ADR 0473), _/system/live/disk_, where those links
are, _/system/live/sessiond_ to read, and _/volumes_, and nothing else of
the tree (*service.toml*(5)). Spark hands it _/volumes_ as descriptor 3
as well, as *files.mount* says and *MOUNT_PLACES* names, since nothing
is mounted through a service's view; volumed mounts and unmounts through
it, and through the root when *MOUNT_PLACES* names nothing, as for
*eject*(1).

# WHOSE A DRIVE IS

FAT, exFAT and NTFS keep no owners of their files. On a drive on USB, a
stick, a card in a USB reader or a disk, everything on them belongs to the
person at the screen when it is plugged in (ADR 1223): they read and write
it without an administrator, and no other account reads it, as if every
file and folder had mode 0700. volumed's line says whose the drive is, and
*findmnt*(8) shows *owner=* and the account's number:

```
volumed: mounted the exFAT filesystem of sdc1 at /volumes/PICTURES, for ann
```

The person at the screen is the one whose session is in front at the
graphical sign-in, *sessiond*(8)'s, and not locked. When nobody is, the
drive is root's with mode 0755, which everyone reads and only an
administrator writes, and so it is with a drive that was in when the
machine started, which Spark mounts. It becomes the next person's who signs
in or unlocks at the screen: volumed unmounts it and mounts it again as
theirs. One that Spark mounted by its device's name is at its label from then
on, as if it had been plugged in. One that something has open stays as it is
until the next time somebody comes:

```
volumed: mounted /volumes/sdb again at /volumes/PHOTOS, for ann
volumed: cannot mount /volumes/sdc again for ann: Device or resource busy; left as it was
```

A drive stays its owner's until it is ejected or taken out, though another
person takes the screen. An administrator can make a drive everyone's, in
its properties in Atlas: the drive's number, which *blkid*(8) shows as its
UUID, is then in *drives.everyone* of _/system/settings/files.json_, and
volumed mounts it with *owner=everyone* whoever plugs it in, so that every
account reads and writes it. volumed gives nobody a disk inside the machine, a
drive of a machine without a graphical sign-in, or a drive whose filesystem
keeps owners itself, as Btrfs and ext4 do. A service in a view of its own
acts for root without passing the modes of files (*service.toml*(5)), so it
does not read a person's drive.

volumed reads who is at the screen from _/system/live/sessiond/front_, and
does not wait for sessiond.

# OPTIONS

*--list*
	Print each volume mounted at _/volumes_, with its device, its
	filesystem and whose it is, and exit.

# EXIT STATUS

*volumed --list* exits 0, or 1 if the mounts cannot be read. As a
service, volumed does not exit.

# SEE ALSO

*eject*(1), *label*(1), *mount*(8), *remount*(8), *unlock*(8), *sessiond*(8),
*spark*(8), *findmnt*(8), *blkid*(8), *rdisk*(8), *radix-files*(7), *systools*(1)
