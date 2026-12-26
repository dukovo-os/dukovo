<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1223. A drive a person plugs in is theirs to write

- Status: Accepted
- Date: 2026-12-23

## Context

FAT, exFAT and NTFS keep no owners of their files that Dukovo knows. The
kernel shows every file on them as root's, with mode 0755 (ADR 0213). So a
person who plugs in a stick reads it, as does everyone else with an
account, and cannot save a file to it without `elevate`. ADR 0163 left it
at that until Dukovo had users, and said that volumed would then give a
volume to the user signed in at the console.

On Linux a mount of such a filesystem takes `uid=`, `gid=` and `umask=`,
and udisks gives them for the person whose session is at the screen, with
mode 0700. Dukovo's screens are sessiond's (ADR 1120), which alone knows
whose session is in front and whether it is locked.

## Decision

- **A mount of FAT, exFAT or NTFS takes an owner.** Every file and folder
  of it is that user's and of the group of the same number, their own, with
  mode 0700: no other account reads the drive, root's right to pass the
  modes aside. Without an owner they are root's with mode 0755, as before.
  The disk holds nothing of it: what is made through the mount is byte for
  byte what a mount without an owner makes, on NTFS with the security
  descriptor of the folder it is made in, so Windows reads it and another
  Dukovo machine gives it to whoever plugs it in there. The filesystems
  that keep owners, and those a program serves, refuse the option.
- **The owner is an argument of a call of its own**, `mount_owned` beside
  `mount` in radix-directory(2). A new last argument of `mount` would take
  its value, in programs already built, from whatever a register held; a
  flag in `mount`'s flags with the number beside it has the same trouble
  when the flag is set by mistake. The programs that mount keep the call
  they have.
- **`mount -o owner=NAME|UID`** gives it by hand, and `/processes/mounts`,
  `mount` and `findmnt` say `owner=UID`, so a program can say whose a drive
  is.
- **volumed gives a drive on USB to the person at the screen** when it is
  plugged in. Sticks, cards in a USB reader and USB disks are what people
  carry; a disk inside the machine, a card in a slot of the board and a
  floppy disk stay as they were, whoever is there, so that a service reads
  tomorrow what it reads today. So does every drive of
  a machine without a graphical sign-in.
- **With nobody there, it is mounted as before, and becomes the next
  person's who comes**: volumed unmounts it and mounts it again as theirs.
  This is what happens to a stick that was in at boot. Spark mounted that
  by its device's name; it is at its label from then on, where it would be
  if it had been plugged in. A copy that a power cut ended, a favorite and
  a script find it in one place, whether or not it was in when the machine
  started.
  The kernel refuses to unmount a filesystem on which anything is open, so
  a drive in use stays as it is, volumed says so, and the next person who
  comes to the screen is given it.
- **A drive stays its owner's** until it is taken out or ejected: neither
  another person at the screen nor `remount` changes whose it is.
- **A drive can be everyone's.** A family's disk is for all of its members,
  and a service may have to read one. An administrator says so in the
  drive's properties: its number, the UUID that its format gives it, goes
  into `drives.everyone` of `/system/settings/files.json`, and volumed
  mounts it for everyone from then on, whoever plugs it in and whoever is
  at the screen. The mount's owner is `0xffffffff` then, which is no user's
  number: every file is root's with mode 0777. A mode of its own is not an
  option of the mount, since these two are all that a person chooses from.
- **A drive's name is changed on the drive**, by authd for the person whose
  drive it is: it is unmounted, its label written, and mounted again at the
  place of its new name, so that it has that name on every machine. What a
  format cannot keep in a label is refused before anything is unmounted.
  `disk` writes one directory entry of FAT and exFAT, one record of NTFS and
  one superblock of Btrfs and ext4, so a drive pulled out meanwhile has its
  old name or its new one. FAT has two labels, in its top folder and in its
  boot sector; Windows changes the first alone, which is why that one
  counts where the two differ, here and in blkid(8).
- **sessiond says who is at the screen in a file**, `front` in its live
  folder: the number of the account whose session is the one worked in and
  is not locked, or nothing. It writes the file beside itself and renames
  it into place when that changes, and empties it as it starts and as it is
  asked to end. volumed watches the folder in the wait it has for the
  devices, and reads the file when either changes. Neither ever waits for
  the other: a sessiond that is gone leaves its last word, or none, and
  volumed is at rest between changes. volumed takes only the number of a
  person's account from it.
- **A lock means that nobody is there.** Whoever plugs a stick into a locked
  machine need not be its person; the stick becomes theirs when they unlock
  it. A dark screen, the secure screen, a prompt and a text console do not
  change who is there.
- **Spark gives a service with an account its own live folder even if
  another service's view had it made**, as volumed's has sessiond's on a
  machine where sessiond is turned on later, and lets root's group read it,
  so that volumed's view, which acts for root without passing the modes,
  can be made before sessiond opens the folder to all.

These three filesystems never show a set-user-ID or set-group-ID bit or a
device: they have files, folders and, on NTFS, links, a mode is made up from
the mount and the read-only attribute, and making a device on them is
refused. So there is nothing for a `nosuid` or `nodev` to turn off.

## Alternatives

- **volumed asks sessiond over its socket.** Each would have to handle the
  other's being slow or gone, at the moment a stick goes in.
- **The owner changed on the mount that is there**, without unmounting it.
  What was opened under the old modes would stay open to whoever opened it,
  and the other person's program would read on in a drive that is now
  private.
- **An access list or mode 0755 with the owner's right to write**, so that
  all still read it. What is on a stick is a person's own; the drive for a
  family is a choice of its own, below.

## Consequences

- An administrator's shell reads a person's stick only through `elevate`,
  and a service that acts for root in a view of its own does not read it at
  all. `backup` and the updater pass the modes, and work as they did.
- volumed mounts a drive again when somebody signs in, which writes out
  and forgets what the kernel had cached of it.
- A person who signs in at the screen of a machine with a USB disk that a
  service reads only now and then takes it from the service, unless the
  disk was made everyone's.
- Every file of a drive that is everyone's can be changed or deleted by any
  account, as on a stick handed round.
- Btrfs and ext4 on a stick keep the owners they hold, as on Linux.
