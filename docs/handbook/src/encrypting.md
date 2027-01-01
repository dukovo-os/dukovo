<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Encrypting the disk

Dukovo can encrypt the disk it is installed on, so that nobody who takes
the computer, or the disk out of it, can read it without the passphrase.
Encryption is off unless you turn it on, at the install or later. This
chapter says what it protects from, how to turn it on, and what to do at
a start that asks. The full references are encrypt(8) and unlock-root(8).

## What it protects from, and what not

It protects a computer that is turned off: one that is lost, stolen,
sold or thrown away. It does not protect:

- A computer that runs or sleeps. The disk is open then, and what runs on
  it reads the files as ever. [Signing in](signing-in.md) and the screen
  lock are what stand in the way there.
- Old plain blocks on an SSD that was encrypted later. A solid-state disk
  writes a changed block somewhere new, and the old one can stay in its
  chips for a while. Encrypting at the install leaves nothing plain behind.
- Which parts of the disk are empty. Freed sectors are passed on to the
  disk, which keeps an SSD fast and shows how full it is.
- With the TPM and no PIN, a computer in the hands of somebody with tools
  at the TPM's wires, who may read the key as it passes. A PIN closes that.
- The boot programs, which lie on the EFI system partition in the clear. A
  change to them is noticed by [Secure Boot](secure-boot.md), or by the
  TPM, which then gives no key and lets the start ask you.

It needs a computer that starts with UEFI. A computer that starts with
BIOS cannot have its system disk encrypted. To encrypt a USB disk or
another data disk, use `unlock` and `encrypt format` (unlock(8),
encrypt(8)).

## At the install

On the installer's disk step, answer *Encrypt this computer's disk?* with
yes, and type a passphrase twice, of at least 8 characters. If the
computer has a TPM, you can also let it open the disk without asking at
each start, with or without a PIN. If the install also turns Secure Boot
on, the first start asks for the passphrase once. An install from an
[answers file](installing.md#writing-the-answers) says the same in its
`encryption` object.

After the disks are written, the installer shows the **recovery key**: 48
digits that open the disk when the passphrase is forgotten or the TPM
gives no key. Write it down or take a picture of its QR code, keep it away
from the computer, and type its last six digits back. It is shown only
then. An unattended install makes none; make one with
`elevate encrypt recovery-key`.

## On an installed computer

Make a [backup](updates.md#backups) first. Then, as an administrator:

```sh
elevate encrypt system
elevate reboot
```

The command asks for the passphrase twice, shows the recovery key and has
you type its last six digits back. The next start asks for the passphrase,
and then the disk is encrypted while you use the computer.
`encrypt status system` says how far it is. You may turn the computer off
meanwhile; it goes on at the next start. Until the restart,
`elevate encrypt system --cancel` takes it back. There is no way to turn
encryption off afterwards, short of restoring a backup to a plain install.

The web console's *Storage* page links to *Encryption*, which does the
same and shows the progress. Most of this page can be done there too.

## The TPM and a PIN

```sh
elevate encrypt tpm on          # the TPM opens the disk, asking nothing
elevate encrypt tpm on --pin    # or only with a PIN, of at least 6 characters
elevate encrypt tpm off         # each start asks for the passphrase
```

The TPM gives the key only to a computer that starts the way it did when
the TPM was told it. Updates prepare the TPM for the new version before
the restart, so they start as usual. After too many wrong PINs the TPM
takes none for a while; type the passphrase then.

## When the start asks

The start asks on the screen and on every serial console, and takes the
passphrase or the recovery key. The own keyboard layouts in
`/system/settings/keymaps` lie on the encrypted disk, so the start uses
`us` in their place; choose a passphrase you can type with it.

When the TPM should have opened the disk, the question says why it did
not: the Secure Boot settings changed, the startup files changed or the
computer was started with other options (a word typed at the boot menu, or
the password reset of *Startup trouble*), or the TPM was cleared, replaced
or turned off. Type the passphrase or the recovery key. Once the system
has started as it usually does, the TPM is told the new start, and the
next one asks nothing. If it still asks, `encrypt status system` says why.

## Unlock from a key server

A computer in a server room or an office can start without anybody typing,
while a key server on the same wired network answers. Taken out of that
network, the disk asks for the passphrase.

Turn the key server on at the other computer, and see its address and the
thumbprint of its key:

```
# key-server on
# key-server status
```

Then, on the computer with the encrypted disk:

```
# encrypt key-server add http://10.0.0.2:7500
```

Compare the thumbprint shown with the server's before you say yes. The web
console does the same on its Encryption page. The passphrase and the
recovery key go on working, so keep them. `encrypt status system` shows when
each server last answered and warns after a week.

The start uses a wired card and IPv4. A server behind a VPN, on a VLAN or on
the computer itself cannot be used. Encrypt the key server's own disk too:
whoever has its keys and your disk can open it.

Other disks can be bound with `encrypt key-server add DEVICE URL`, and
`unlock` then opens them without asking. A disk bound this way opens on
Linux with Clevis, and one bound by Clevis opens here.

## A security key

A security key (FIDO2), such as a YubiKey, can open the disk in the
passphrase's place. Whoever wants to open it needs the key **and** its PIN.

Set a PIN on the key first if it has none (`security-key pin`). Then plug it
in, and as an administrator:

```sh
elevate encrypt security-key add
```

Type the key's PIN, and touch the key each of the three times it blinks. At
the next start, leave it plugged in: the start asks for the **Security key
PIN**, and then for a touch. You can also plug it in while the start already
asks for the passphrase.

The passphrase and the recovery key go on working: choose *Use the passphrase
instead*, or leave the key out. So keep them, and add a second key if you have
one. If a key is lost, take it off the disk:

```sh
encrypt status system                            # numbers the keys
elevate encrypt security-key remove --number 1
```

The web console lists the keys under *Encryption* as well, and removes them. One
is added only at the computer it is plugged into.

With a fingerprint reader on the key, `add --finger` asks for your finger in
the PIN's place. A wrong PIN costs one of the key's few tries. The start says
how many are left, and before the last one it warns you: one more wrong PIN
blocks the key for good, and then only the passphrase opens the disk.

A TPM that opens the disk comes first. The start then asks for the security
key only when the TPM gives no key. To be asked for it each time, turn that
off with `elevate encrypt tpm off`.

Another disk gets a key with `elevate encrypt security-key add DEVICE`. Linux
opens these disks with the same key, and a key that `systemd-cryptenroll`
added on Linux opens them here, if it asks for a PIN.

## Passphrases and recovery keys

```sh
elevate encrypt passphrase change system   # or add, remove
elevate encrypt recovery-key               # a new one; the old stops working
```

Keep at least one passphrase or recovery key you can find. Without either,
and without a TPM that still gives the key, nobody can read the disk.

## A key server for other computers

A computer with an encrypted disk asks for its passphrase at each start.
For a server that nobody sits at, another computer on the same network can
answer instead: the **key server**. While it answers, the disk opens by
itself; carried away, it stays locked.

At home, one key server is enough, on a computer that is always on. At
work, set up two, and bind each computer to both, so that one being off
stops nobody. On the computer that is to be the server:

```sh
sudo key-server on
sudo key-server status
```

`status` shows the address to give the other computers and the
**thumbprint** of the server's key. Compare it with what the other computer
shows when you set it up there. The web console's *Networking* page links
to *Key server*, which does the same. `sudo key-server rotate` makes new
keys (key-server(8)).

A key server does not protect against somebody who takes a computer **and**
sits on your network. Encrypt the server's own disk too, with a passphrase
or the TPM: its keys are what opens the others. Linux computers with Clevis
can use it, as it speaks Tang's protocol.

## Rescue

[Rescue](updates.md#rescue) uses neither the TPM nor a security key. It asks
for the passphrase or the recovery key, opens the disk and goes on as usual. If
Rescue writes the startup files again, the next start asks for the
passphrase once.

## Secrets on this computer

Services keep secrets, such as database passwords, and backups keep keys.
Only root can read these files, but somebody who takes the disk can read
them too, unless the disk is encrypted.

If the disk is not encrypted and the computer has a TPM, you can have the
TPM seal them:

```
elevate tpm secrets on
```

The web console has the same on its Encryption page, under "Secrets on
this disk". A disk that was taken out, sold or thrown away then does not
hold the secrets. Somebody who starts another system on this computer can
still open them, so use disk encryption if that matters. Plain copies from
before you sealed them stay on the disk, in its snapshots and its free space:
change the secrets that matter most afterwards.

Clearing or changing the TPM, or moving the disk to another computer,
loses the secrets. Set them again then (`elevate tpm secrets off
--forget`, then `service secret set` and `backup add`). Keep the recovery
key of each backup: it still reads the backups. `tpm secrets status` shows
whether they are sealed. The full reference is tpm(8).

## Moving the disk to another computer

The other computer's TPM has no key for the disk, so its first start asks
for the passphrase or the recovery key. Once the system has started, that
TPM is told the key, if the disk was set up for a TPM.

A security key opens the disk on the other computer too.

Linux opens the disk with `cryptsetup`, with the passphrase or the
recovery key typed with its hyphens (unlock-root(8)). A disk that is still
being encrypted is refused there; let it finish on Dukovo first.
