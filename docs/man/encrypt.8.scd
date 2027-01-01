encrypt(8) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

encrypt - encrypt a disk or partition, and manage its passphrases

# SYNOPSIS

*encrypt format* _device_ [*--label* _label_] [*--passphrase-file* _file_]
[*--yes*]

*encrypt status* [_device_] [*--json*]

*encrypt passphrase add*|*change* _device_ [*--passphrase-file* _file_]
[*--new-passphrase-file* _file_]

*encrypt passphrase remove* _device_ [*--slot* _n_]
[*--passphrase-file* _file_]

*encrypt header save* _device_ _file_

*encrypt header restore* _device_ _file_ [*--yes*]

# DESCRIPTION

encrypt makes a disk or partition an encrypted volume and looks after it
(ADRs 0975 and 0977). The volume is LUKS2, the format of Linux's
*cryptsetup*(8), which opens it too, as Dukovo opens the volumes
cryptsetup makes. *unlock*(8) opens a volume; encrypt only makes and
changes what opens it.

A _device_ is a disk or partition in _/devices_, named as there (*sdb1*)
or by its path, or an image file. encrypt is for root: run it with
*elevate*(8).

A volume's data is encrypted with its volume key, which nobody types. A
_keyslot_ holds that key, itself encrypted under a passphrase, and a
volume has room for 32. The key of a passphrase's slot is derived with
Argon2id, made to take two seconds on this machine, in at most 1 GiB and
half of the free memory, so that guessing is slow.

*There is no way to recover a volume without one of its passphrases.*

## format

Makes _device_ an encrypted volume. *All that is on it is lost.* encrypt
shows what it holds now, and wants its name typed. It asks for the
passphrase twice. A device that is mounted, swapped to, unlocked or part
of a mounted filesystem is refused, as is a disk with a partition in use.

Only the first 16 MiB of _device_ are written over. The rest of what was
there can still be read from the bare device until the new filesystem has
written over it, so a disk that held secrets is wiped first.

The volume has a header of 16 MiB, AES-XTS with a key of 512 bits, and
sectors of 4096 bytes when the device's size allows it. It has no
filesystem yet: unlock it, then make one on
_/devices/_*device*-unlocked with *mkfs-btrfs*(8) or another mkfs.

```
# encrypt format sdb1 --label backup
sdb1 holds now:
  58G, vfat "USB"
Type sdb1 to encrypt it; what it holds is lost: sdb1
New passphrase for sdb1:
The same again:
sdb1 is encrypted. `unlock sdb1` opens it, and mkfs-btrfs or another mkfs makes a filesystem on /devices/sdb1-unlocked.
# unlock sdb1
Passphrase for sdb1:
unlock: sdb1 is unlocked as /devices/sdb1-unlocked
# mkfs-btrfs -L BACKUP /devices/sdb1-unlocked
```

## status

Says what encrypted volumes there are, or what _device_ is: LUKS's
version, UUID and label, whether it is unlocked, its keyslots and their
costs, its tokens, and whether a copy of its header is damaged. A
BitLocker volume is named, and no more.

## passphrase

*add* asks for a passphrase that opens the volume and then for a new one.
*change* does the same and then takes the old one away; the new one is
written first, so that a power cut leaves one of the two. *remove* takes
away the keyslot that the passphrase typed opens, or, with *--slot*, the
one named, after a passphrase that opens the volume. The last passphrase
is not removed. These change the header only, and work on an unlocked
volume too. A BitLocker volume's passwords are changed in Windows.

## header

*save* copies the header and the keyslots to _file_, which must not be
there yet, readable by root alone. *restore* writes such a copy back over
a volume whose header is damaged, after showing what the device holds and
asking for its name. A copy opens the volume with the passphrases it had
when it was saved, also ones removed since: keep it as safe as the data.

# OPTIONS

*--label* _label_
	The volume's label, of at most 47 bytes, which *blkid*(8) shows.

*--passphrase-file* _file_
	Take the passphrase from the first line of _file_ and do not ask:
	for *format* the new one, else one the volume has. The file must be
	root's and readable by nobody else (mode 0600 or 0400).

*--new-passphrase-file* _file_
	The same for the new passphrase of *add* and *change*.

*--slot* _n_
	The keyslot *remove* takes away.

*--yes*
	Do not ask for the device's name.

*--json*
	Print *status* as JSON on one line.

# JSON

*encrypt status --json* prints an object with *format*, 1, and *volumes*,
a list of objects with *device*, *type* (*LUKS* or *BitLocker*) and
*unlocked*, and for LUKS, *null* otherwise: *version*, *uuid*, *label*
(*null* if it has none), *sector_size*, *data_offset* in bytes,
*header_damaged*, *flags*, *tokens* (their types) and *keyslots*. A
keyslot has *id*, *priority* (0 only by name, 1, or 2 tried first), *kdf*
(*argon2id*, *argon2i*, *pbkdf2*, or *null* if not known), *time*,
*memory_kib* and *lanes* for Argon2, and *hash* and *iterations* for
PBKDF2. A later version may add members.

# EXIT STATUS

0 when done; 1 when it was not: the device is in use or holds no volume,
no keyslot opens with the passphrase, or a mistake in the command line.

# SEE ALSO

*unlock*(8), *blkid*(8), *lsblk*(8), *mkfs*(8), *elevate*(8),
*systools*(1)
