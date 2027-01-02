device(8) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

device - add disks to a Btrfs filesystem, remove them and grow them

# SYNOPSIS

*device add* [*-f*] [*-K*] _disk_... _path_

*device remove* _disk_|_devid_... _path_

*device resize* [_devid_:]*max*|_size_ _path_

# DESCRIPTION

device adds disks to the Btrfs filesystem that holds _path_, or takes
them out of it, as Linux's *btrfs device add* and *btrfs device remove*
do (ADR 0159). The filesystem stays in use meanwhile.

*add* wipes the superblocks a _disk_ held, gives it the next device ID
and a UUID of its own, and makes it one of the filesystem's: the commit
writes it a superblock, and the next mount finds it with the others. It
holds nothing at first. New chunks go on the disks with the most room,
so they go to it from then on; *balance*(8) moves what the others hold
now, and with *convert* spreads copies onto it.

When _path_ is on the root of a system whose disk is encrypted
(*encrypt*(8)), a _disk_ that joins it is encrypted first, with the same
passphrase, recovery key and TPM secret as the others, and what is added is
its _-unlocked_ device, so that nothing of the root is written to it in the
clear and the next start opens both. Restart first if the system's disk was
just encrypted and the machine's own key is not yet there.

*remove* moves every chunk with a stripe on the disk to new chunks on
the other disks, as *balance*(8) moves them, then takes the disk out:
its device item goes, and its superblocks, if it is there, are wiped. A
disk is named by its device ID, _devid_, which a missing disk can only
be named by, or by its device. The disks left must be enough for every
profile the filesystem uses: two for RAID1, three for RAID1C3, four
for RAID1C4.

*resize* makes the disk of device ID _devid_, 1 if none is given, _size_
bytes large, or with *max* as large as its device, as Linux's *btrfs
filesystem resize* does (ADR 0327): the disk's device item and each
superblock say the new size. Larger is for a disk whose partition has
grown, as *rdisk --grow* grows it (*rdisk*(8)); new chunks may go in the
room. A smaller _size_ moves the chunks at the disk's end first, which
takes longer the more is there; make the partition smaller only after
that. If what is on the filesystem does not fit, the disk stays as it
was. A size may end in K, M, G or T, for powers of 1024. A disk that is
already that size is left as it is.

Adding, removing or resizing a disk needs the control right on _path_'s directory
(*radix-directory*(2)), which device takes from the program's root, as
*replace*(8) does.

# OPTIONS

*-f*, *--force*
	Add a _disk_ even if it holds a Btrfs filesystem.

*-K*, *--nodiscard*
	Do not discard the new disk first. device never does, so this is
	what it does without it too.

# DIFFERENCES FROM LINUX

- *usage*, *scan*, *ready* and *stats* are not there.
- *remove missing* is not there: name a missing disk by its device ID.
- *resize* is *btrfs filesystem resize*. It takes the size a disk is to
  have, not by how much: _+size_, _-size_ and *cancel* are not taken.
- A disk removed has its chunks moved as *balance*(8) moves them, which
  copies what snapshots share once for each of them.
- At most 16 disks can be the filesystem's between two mounts, those
  removed counted.
- Only a Btrfs filesystem on _disk_ needs *-f*.

# EXIT STATUS

0 when every disk was added, removed or resized; 1 when one could not
be, or for a mistake in the command line.

# SEE ALSO

*encrypt*(8), *balance*(8), *radix-directory*(2), *rdisk*(8), *replace*(8), *scrub*(8),
*systools*(1)
