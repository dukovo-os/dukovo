label(1) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

label - print what a volume is called, or call it something else

# SYNOPSIS

*label* _volume_ [_name_]

# DESCRIPTION

label prints the name of a volume, which its filesystem keeps as its
label, and with a _name_ changes it, on the volume itself: it has that
name on every machine (ADR 1223). The _volume_ is its label or name under
_/volumes_, its path, or a disk or partition by its name or its path in
_/devices_.

```
$ elevate label sdb1
HOLIDAY
$ elevate label HOLIDAY SUMMER
label: mounted the exFAT filesystem of sdb1 at /volumes/SUMMER, for ann
```

A volume at _/volumes_ is unmounted for it, and mounted again at the place
of its new name, as the account's whose it was. One that something has open
stays as it is, with its old name. A volume mounted elsewhere has to be
unmounted first.

The person at the screen gives a drive of theirs another name without
*elevate*(8), in a terminal there or with *Rename the drive* in Atlas:
*authd*(8) does it for them.

What a name can have is up to the volume's format, and label refuses what
does not fit before it changes anything:

[- *Format*
:- *Room*
:- *Characters*
|  FAT
:  11 characters
:  of ASCII, in upper case, without *" \* + , . / : ; < = > ? [ \\ ] |*
|  exFAT
:  11 characters
:  all but *" \* / : < > ? \\ |*
|  NTFS
:  32 characters
:  all
|  Btrfs
:  255 bytes of UTF-8
:  all
|  ext2, ext3, ext4
:  16 bytes of UTF-8
:  all

No format has a control character in a name. A character outside Unicode's
first 65,536, such as an emoji, takes the room of two on exFAT and NTFS.

FAT has its name twice, in its top folder and in its boot sector. label
changes both, and prints the first, which is the one that Windows changes.
A Btrfs on several disks, a volume that Windows left asleep, and an ext4
whose journal is not written back keep their names.

# EXIT STATUS

0 when the name is printed or changed, and 1 when it is not, as when the
volume is in use, its format has no room for the name, or it is damaged,
and for a mistake in the command line.

# SEE ALSO

*blkid*(8), *eject*(1), *lsblk*(8), *mount*(8), *volumed*(8), *systools*(1)
