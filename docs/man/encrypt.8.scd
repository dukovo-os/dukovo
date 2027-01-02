encrypt(8) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

encrypt - encrypt a disk, partition or the system disk, and manage what opens it

# SYNOPSIS

*encrypt format* _device_ [*--label* _label_] [*--passphrase-file* _file_] [*--yes*]

*encrypt status* [_device_] [*--json*]

*encrypt passphrase add*|*change* _device_ [*--passphrase-file* _file_] [*--new-passphrase-file* _file_]

*encrypt passphrase remove* _device_ [*--slot* _n_] [*--passphrase-file* _file_]

*encrypt header save* _device_ _file_

*encrypt header restore* _device_ _file_ [*--yes*]

*encrypt system* [*--tpm*|*--no-tpm*] [*--passphrase-file* _file_] [*--yes*] [*--json*]

*encrypt system --cancel*

*encrypt status system* [*--json*]

*encrypt tpm on* [*--pin*|*--pin-file* _file_]

*encrypt tpm off*

*encrypt recovery-key* [*--passphrase-file* _file_] [*--yes*] [*--json*]

*encrypt key-server add* _url_ [*--thumbprint* _t_] [*--yes*] [*--passphrase-file* _file_]

*encrypt key-server remove* _url_

*encrypt key-server add* _device_ _url_ [*--thumbprint* _t_] [*--yes*] [*--passphrase-file* _file_]

*encrypt key-server remove* _device_ _url_ [*--passphrase-file* _file_]

*encrypt security-key add* [_device_] [*--finger*] [*--passphrase-file* _file_]

*encrypt security-key remove* [_device_] [*--number* _n_] [*--passphrase-file* _file_]

*encrypt passphrase add*|*change*|*remove system* [*--passphrase-file* _file_] [*--new-passphrase-file* _file_]

*encrypt --serve*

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

With *system* in place of a _device_, the commands are about the disks the
running system is on (see *THE SYSTEM DISK*).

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
costs, its tokens, the security keys that open it, and whether a copy of its
header is damaged. A BitLocker volume is named, and no more.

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

# THE SYSTEM DISK

The system disk can be encrypted when Dukovo is installed
(*dukovo-install*(8), *install-answers*(5)), or later, while the computer is
used (ADRs 0978 to 0982). The start then asks for the passphrase, or the
TPM opens the disk (*unlock-root*(8)). The partition is LUKS2 with AES-XTS;
the recovery key is 48 digits that open it when the passphrase is
forgotten or the TPM does not.

## What it protects from, and what not

A disk that is taken out, a computer that is stolen while it is off, and a
disk that is thrown away cannot be read without the passphrase or the
recovery key. It does not protect:

- a computer that is running or sleeping, whose memory holds the key and
  whose files any program with rights can read;
- what was on an SSD before it was encrypted in place: the SSD may keep old
  plain blocks where no program reaches, and somebody with the means to read
  its chips may find them. Encrypt at the install for a disk that never held
  plain data;
- which blocks of the disk are free: discards reach the disk
  (*allow-discards*), so that an SSD lasts, and they show it;
- the key, if the TPM opens the disk without a PIN, from somebody who has
  the computer and tools at the TPM's wires, and reads the key as it passes;
- the EFI system partition, which is plain and holds the boot programs.
  Somebody with the disk can change them to catch the passphrase; Secure
  Boot refuses a changed program, and the TPM gives nothing when what
  started changed, and the start then says so before it asks.

A computer that starts with BIOS cannot have its system disk encrypted: it
needs UEFI and Dukovo's boot manager.

## system

Encrypts the system disk, on a mirror both disks, where it is. It asks for
the passphrase twice, and whether the TPM is to open the disk, unless
*--tpm* or *--no-tpm* says so, and shows the recovery key, whose last six
digits are typed back. Write it down or take a picture of the QR code, and
keep it away from the computer: it is shown only once. It then makes the
root 32 MiB smaller, writes over the swap area, which holds what was in
memory, and writes a header in front of the disk. Nothing else is moved
until the next start:

```
# sync && reboot
```

At the start after it the passphrase or recovery key is asked, and the
disk is encrypted in the background while the computer is used. *encrypt
status system* says how far it is; a start in between goes on where it
stopped, also after a power cut. Free space is encrypted too, as it holds
deleted files. Have a backup first: nothing is lost by encrypting, but a
disk that is about to fail may fail. A partition of less than 1 GiB is not
encrypted.

If the TPM is to open the disk, the first start after the encryption still
asks for the passphrase, and the start after its health check no more.
*encrypt system* takes no PIN: turn it on later with
*encrypt tpm on --pin*.

If the previous version in the other slot cannot start from an encrypted
disk, encrypt system says so, and going on leaves no version to go back to
until the next update.

## system --cancel

Takes an encryption back before the restart that begins it. The disk is as
it was; swap is on again after the next start.

## status system

Says whether the system disk is *not encrypted* (and why it cannot be, if
it cannot), *encrypted from the next start on*, *being encrypted* (with the
percent, what is left and about how long) or *encrypted*, how many
passphrases it has, whether it has a recovery key, whether the TPM opens it
and with a PIN, and why the next start will ask for the passphrase although
the TPM should open it.

## tpm

*on* has the TPM open the disk at each start, from the next one on. With
*--pin* or *--pin-file* it asks for a PIN of at least 6 characters then;
without, it asks nothing. *off* has each start ask for the passphrase
again. The TPM is given a secret for the startup files that the computer
starts now and those of the other slot (*sysupdate*(8)); when an update or
the Secure Boot keys change them, the service *encryption* gives the TPM
new secrets.

## recovery-key

Makes a new recovery key, which takes the place of any older one, and shows
it once. An unattended install makes none.

## passphrase system

*add*, *change* and *remove* do to every disk of the system what they do to
one *device*. The new passphrase is on all of them before the old one is
taken from any. The last passphrase is not removed while there is no
recovery key, and the recovery key is not removed by *remove*.

## key-server

Has a disk open by itself while a key server on the network answers (ADR
0984): another computer with *key-server*(8) on, or a Tang server. A disk or
a computer that is carried away stays locked. The passphrase and the
recovery key still open it. The binding is the token that Clevis keeps in a
LUKS2 header, so that Linux opens such a disk too, and a disk bound by
Clevis opens here.

Without a _device_, *add* binds every disk of the system. The _url_ is
_http://_*host*:*port*, as *key-server status* on the server shows it.
encrypt shows the thumbprints of the server's keys: compare them with what
*key-server status* shows there, or give one with *--thumbprint*, which is
then not asked. *--yes* accepts them unseen, which lets anyone who answers
at that address become the server. The secret is had back from the server
once before it is kept.

The start reaches the server through a wired card over IPv4, with the
address settings and DNS servers that the system has (*unlock-root*(8)). So
*add* refuses a way through a tunnel or a VLAN, a bond with LACP, this
computer itself, a name ending in _.local_, and a name that no DNS server
knows. On a bridge or a bond the first card with a link is used.

With a _device_, *add* binds another LUKS2 disk, after its passphrase.
*unlock*(8) then opens it without asking.

The service *encryption* asks each server of the system's disks after a
start and once a day. When a server has new keys, signed with one it had
(*key-server rotate*), the disks are bound to them, and nothing has to be
done. The disk of a _device_ is not moved on: remove and add its server
before the server forgets the old key. *encrypt status system* lists each
server and when it last answered, and warns when that is a week ago.

```
# encrypt key-server add http://10.0.0.2:7500
The keys of http://10.0.0.2:7500 have these thumbprints:
    NzbLsXh8uDCcd-6MNwXF4W_7noWXFZAfHkxZsRGC9Xs
Compare this with `key-server status` on that computer.
Is it the same? [y/N] y
The system's disk opens by itself while http://10.0.0.2:7500 answers. The passphrase and the recovery key still open it.
```

## security-key

Has a disk open with a security key (FIDO2) and its PIN, or with a
fingerprint on a key that has a reader (ADR 0990). A disk or a computer stays
locked for whoever has not both. The passphrase and the recovery key still
open it, so a key that is lost locks nobody out.

*add* asks for the key's PIN, and then for a touch three times: to make a
credential, to have the secret that opens the disk, and to see that the key
gives the same one again. Nothing is changed before that. A key without a PIN
is refused: *security-key pin* sets one. Leave only the key that you want to
add plugged in.

Without a _device_, *add* is about every disk of the system, which one touch
at the start then opens together. The start asks for the key's PIN when it
finds the key, and for the passphrase without it (*unlock-root*(8)). Rescue
asks for the passphrase or the recovery key. With a _device_, it is about
another LUKS2 disk, after its passphrase; *unlock*(8) then offers the key.

Several keys can be added, one after the other. *encrypt status* numbers them
and says when each was added. *remove* takes one away, by *--number* when
there are several; the key itself need not be there. For another disk it asks
for the passphrase first.

The disk's header keeps the token that Linux's *systemd-cryptenroll*(1)
writes, so that Linux opens the disk with the same key, and a key that was
added on Linux opens it here. One that Linux added without asking for a PIN is
listed and not used, since whoever finds the key could open the disk with it:
remove it, and add it again.

```
# encrypt security-key add
Your security key has to be touched three times: to make a credential, to give its secret, and to show that the secret stays the same. Touch it each time it blinks.
Security key PIN:
Touch your security key when it blinks (1 of 3).
Touch your security key when it blinks (2 of 3).
Touch your security key when it blinks (3 of 3).
From the next start on, this security key and its PIN open the system's disk. The passphrase and the recovery key still open it.
```

## The service

*encrypt --serve* is the service *encryption*, which runs as root while the
system is encrypted. It alone encrypts in the background and gives the TPM
new secrets; *sysupdate*(8), its health check and *secureboot*(8) ask it on
its socket. When the TPM cannot be given a secret, the update goes on, and
the program says that the next start asks for the passphrase.

## When the computer asks although the TPM should open the disk

The start says why (*unlock-root*(8)). Type the passphrase or the recovery
key. The health check of that start gives the TPM new secrets; if the
question stays, *encrypt status system* says why, and *encrypt tpm on* sets
the TPM up again.

# OPTIONS

*--label* _label_
	The volume's label, of at most 47 bytes, which *blkid*(8) shows.

*--passphrase-file* _file_
	Take the passphrase from the first line of _file_ and do not ask:
	for *format* and *system* the new one, else one the volume has. The
	file must be root's and readable by nobody else (mode 0600 or 0400).
	With *-* it is the next line of the standard input, for a program
	that hands it over in a pipe.

*--new-passphrase-file* _file_
	The same for the new passphrase of *add* and *change*.

*--slot* _n_
	The keyslot *remove* takes away.

*--yes*
	Do not ask for the device's name. For *system* and *recovery-key*,
	do not ask to go on nor for the key's last digits; *system* then
	uses the TPM only with *--tpm*.

*--tpm*, *--no-tpm*
	Whether *system* is to have the TPM open the disk, without asking.

*--pin*, *--pin-file* _file_
	Have *tpm on* ask for a PIN: typed twice, or the first line of
	_file_, which is as *--passphrase-file*'s.

*--thumbprint* _t_
	The thumbprint that a signing key of the key server is to have.

*--finger*
	Have the security key's own fingerprint reader check you, not its
	PIN. The PIN still works where the finger does not.

*--number* _n_
	The security key that *remove* takes away, as *status* numbers them.

*--cancel*
	Take back an encryption of the system disk that a restart has not
	begun.

*--json*
	Print *status* as JSON on one line. With *system* and
	*recovery-key*, print the recovery key as
	*{"format":1,"recovery_key":"..."}*.

# JSON

*encrypt status --json* prints an object with *format*, 1, and *volumes*,
a list of objects with *device*, *type* (*LUKS* or *BitLocker*) and
*unlocked*, and for LUKS, *null* otherwise: *version*, *uuid*, *label*
(*null* if it has none), *sector_size*, *data_offset* in bytes,
*header_damaged*, *flags*, *tokens* (their types), *security_keys* and
*keyslots*. A security key has *number*, *added* (in seconds since 1970, or
*null* if Linux added it) and *check* (*pin*, *finger*, or *null* if it asks
for nothing and is not used). A
keyslot has *id*, *priority* (0 only by name, 1, or 2 tried first), *kdf*
(*argon2id*, *argon2i*, *pbkdf2*, or *null* if not known), *time*,
*memory_kib* and *lanes* for Argon2, and *hash* and *iterations* for
PBKDF2. A later version may add members.

*encrypt status system --json* prints *format*, *disks* (the partitions),
*state* (*plain*, *prepared*, *encrypting* or *encrypted*), *refusal* (why
it cannot be encrypted, or *null*), *progress* (*left* and *all* in bytes,
*seconds_left* and *stopped*, or *null*), *passphrases*, *recovery_key*,
*tpm*, *pin*, *tpm_problem* and *key_servers*, a list of objects with *url*,
*answered_seconds_ago* (or *null*) and *silent*, and *security_keys*, as
above.

# EXIT STATUS

0 when done; 1 when it was not: the device is in use or holds no volume,
no keyslot opens with the passphrase, or a mistake in the command line.

# FILES

_/system/state/encryption/machine.key_
	A key of the machine's own, with which updates give the TPM new
	secrets without asking for the passphrase. Root alone reads it, and
	no backup holds it.

_/system/state/encryption/tpm_
	There while the TPM is to open the disk, with the PIN's proof.

_/system/state/encryption/key-servers.json_
	When each key server of the system's disks last answered.

_/system/live/keysd/socket_
	Where *keysd*(8) asks the security keys.

_/system/live/encryption/control_
	The socket of the service *encryption*.

_/system/live/encryption/progress_
	How far an encryption in place is, as JSON.

# SEE ALSO

*key-server*(8), *security-key*(1), *keysd*(8), *unlock-root*(8),
*dukovo-install*(8), *sysupdate*(8), *tpm*(8),
*dukovo-rescue*(8), *unlock*(8), *blkid*(8), *lsblk*(8), *mkfs*(8), *elevate*(8),
*systools*(1)
