unlock(8) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

unlock - unlock an encrypted volume, and lock it again

# SYNOPSIS

*unlock* [*-r*] _device_

*unlock --lock* _device_

# DESCRIPTION

unlock unlocks an encrypted volume, as Linux's *cryptsetup open* does:
a LUKS volume of Linux's or one *encrypt*(8) made (LUKS2 or LUKS1, ADR
0975), or one that Windows encrypted with BitLocker, or a USB stick it
encrypted with BitLocker To Go (ADR 0240). The _device_ is a disk or
partition in _/devices_, named as there (*sdb*, *nvme0n1p3*) or by its
path.

The running system's own encrypted disks are opened at each start by
*unlock-root*(8), and unlock refuses to open or lock them; *encrypt*(8)
changes what opens them.

For a LUKS volume it asks for a passphrase, and tries every keyslot with
it. A volume of AES-XTS is opened; one of another cipher, with integrity
protection, or that Linux's cryptsetup is in the middle of re-encrypting
is refused by name. A slot's key derivation takes at most the memory
that is free. Discards go to the disk only if the volume's header has the
*allow-discards* flag, since they show which sectors are free.

For a BitLocker volume it asks for the volume's password or its recovery key, the 48 digits
Windows has one save, with or without their dashes, and shows neither as
it is typed. At a terminal it asks up to three times; from a pipe, once.
A volume whose BitLocker is suspended unlocks without asking. So does a
LUKS2 volume bound to a key server, by *encrypt*(8) or by Linux's Clevis,
while the server answers; when it does not, unlock says why and asks for
the passphrase.

A LUKS2 volume that was given a security key, by *encrypt*(8) or by Linux,
opens with that as well: press Enter at the question for the passphrase, then
type the key's PIN and touch the key when it blinks. When the volume has
several keys that Linux added, the key asks for a second touch.

The volume unlocked is a device of its own, _/devices/_*device*-unlocked,
which *volumed*(8) mounts at _/volumes/_*label*, as it mounts a stick
plugged in. It goes when its disk does, or with *--lock*. The password and the keys it
opens stay in unlock, and are wiped once used: the kernel is given the
volume's key only.

```
# unlock sdb
unlock: sdb is a BitLocker volume: DESKTOP-1 E: 31/10/2026
Password or recovery key for sdb:
unlock: sdb is unlocked as /devices/sdb-unlocked
# ls /volumes
SECRET  sda5
```

Spark at boot and *volumed*(8) say which volumes are locked. A volume
Windows is still encrypting or decrypting is unlocked only to read, so
that Windows goes on where it stopped. A volume only the TPM or a
startup key protects is not unlocked: give it a recovery key in Windows
first (*manage-bde -protectors -add C: -RecoveryPassword*), and that
unlocks it. Windows' own device encryption gives every drive one, and
keeps it in its user's Microsoft account.

Unlocking needs the administrator: run unlock with *elevate*(8). The person at
the screen needs none. In a terminal there, as from Atlas, *authd*(8) unlocks
the drive for them: it asks for the password or the recovery key on the trusted
prompt, not in the terminal, and may keep it in their keyring. The _device_ can
be the drive's name then too.

# OPTIONS

*--lock*
	Lock the volume again: its _-unlocked_ device goes and its key is
	wiped. _device_ is the volume's or the unlocked one. Unmount or
	eject it first; a device in use is not locked.

*-r*, *--read-only*
	Unlock it only to read, which needs the administrator. A device that
	refuses writes is unlocked only to read anyway.

# EXIT STATUS

0 when the volume is unlocked or locked; 1 when it is no encrypted
volume, its header or metadata is damaged, it is of Windows Vista, which unlock does not read,
no password or recovery key typed opens it, it is unlocked already, or
for a mistake in the command line.

# SEE ALSO

*encrypt*(8), *unlock-root*(8), *volumed*(8), *authd*(8), *eject*(1), *blkid*(8), *elevate*(8),
*radix-block*(2),
*systools*(1)
