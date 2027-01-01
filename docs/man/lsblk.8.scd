lsblk(8) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

lsblk - the disks and their partitions

# SYNOPSIS

*lsblk* [*-bdflnp*] [*-o* [*+*]_column_,...] [_device_...]

# DESCRIPTION

lsblk lists each disk the kernel has (_/kernel/block_,
*radix-sysfs*(5)) with its partitions beneath it, as util-linux's lsblk
does: by default its name, size, whether it is read-only, its type and
where it is mounted (_/processes/mounts_, *radix-proc*(5)), or *[SWAP]*
for a swap area in use. A _device_ named, as _sda_ or _/devices/sda_,
shows a disk with its partitions, or a partition alone. Radix gives
disks no device numbers, so there is no *MAJ:MIN* column. *RM*, *1* for
a drive whose medium comes and goes, such as a card reader, and for its
partitions (ADR 0430), shows only when asked for with *-o*, so that the
default columns stay as they were. *TYPE* is *disk*, *part* for a
partition, or *rom* for a CD, DVD or Blu-ray drive (ADR 0431), as on
Linux.

```
$ lsblk
NAME    SIZE RO TYPE MOUNTPOINTS
vda     256M  0 disk
├─vda1   64M  0 part /system/boot
└─vda2  191M  0 part /
```

The filesystem columns come from what *blkid*(8) finds on each device,
and the space from *statvfs*(3) on where it is mounted. An encrypted
volume's *FSTYPE* is *crypto_LUKS*, with the LUKS version as *FSVER*, or
*BitLocker*; unlocked, it has a device of its own, _-unlocked_
(*unlock*(8)).

# OPTIONS

*-f*, *--fs*
	Show the filesystems: *NAME*, *FSTYPE*, *FSVER*, *LABEL*, *UUID*,
	*FSAVAIL*, *FSUSE%* and *MOUNTPOINTS*.

*-o*, *--output* _column_,...
	Show these columns, or, after a *+*, these as well: *NAME*, *KNAME*,
	*PATH*, *PKNAME* (a partition's disk), *RM*, *SIZE*, *RO*, *TYPE*,
	*MOUNTPOINT*, *MOUNTPOINTS*, *FSTYPE*, *FSVER*, *LABEL*, *UUID*,
	*FSAVAIL*, *FSSIZE*, *FSUSED*, *FSUSE%*, *PTUUID*, *PTTYPE*,
	*PARTUUID*, *PARTLABEL*, *PARTN*, *START*, *MODEL*, *SERIAL*, *REV*,
	*ROTA*, *LOG-SEC*, *PHY-SEC*, *MIN-IO*, *OPT-IO*, *DISC-GRAN* and
	*DISC-MAX*.

*-b*, *--bytes*
	Sizes in bytes.

*-d*, *--nodeps*
	Disks only, without their partitions.

*-l*, *--list*
	A list, not a tree.

*-n*, *--noheadings*
	No line of headings.

*-p*, *--paths*
	Names as paths in _/devices_.

*-a*, *--all*
	Taken, as every disk is shown already.

# EXIT STATUS

0; 1 if no device was shown or for a mistake in the command line; 32 if
a _device_ named is no disk or partition, as util-linux's lsblk.

# SEE ALSO

*blkid*(8), *findmnt*(8), *df*(1), *radix-sysfs*(5), *systools*(1)
