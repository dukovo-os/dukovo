unlock-root(8) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

unlock-root - open an encrypted system disk while the computer starts

# SYNOPSIS

*unlock-root*

# DESCRIPTION

A computer whose system disk is encrypted runs unlock-root at each start
(ADR 0978). *spark*(8) runs it, from the startup files, before it mounts
any disk, when a disk or partition holds LUKS2. It finds the volumes that
hold the root the boot menu names, opens them, and ends; the start then
goes on from the opened devices, _/devices/_*partition*-unlocked. On a
system that is not encrypted it finds none and ends at once, so running it
there changes nothing. It takes no options.

It opens the disk in this order:

. With the TPM, if the disk was set up for it and the computer starts as it
  did when the TPM was given the secret. With a PIN, it asks for the PIN.
. With the passphrase or the recovery key, which it asks for on the screen
  and on every serial console that the kernel's command line names, at
  once. The first right answer counts, and the others are told where it
  was typed.

A disk that is bound to a key server (*encrypt*(8)) is asked of that
server at the same time as a person: unlock-root gives one wired card the
address that the disk's header says, fixed or from DHCP, and asks each
server every 5 seconds for as long as the disk stays locked. The question
says which server is asked. A server that does not answer, or answers
wrongly, costs nothing and is not counted as a wrong answer; the log says
why once. The card's address is taken away again before the start goes on.

With a security key that the disk was given (*encrypt*(8)), the question is
for the *Security key PIN* in the passphrase's place, for as long as the key is
plugged in, and then to touch the key when it blinks. A key whose fingerprint
reader is to be used is waited for at once. unlock-root asks the keys itself,
without a touch, which of them made one of the disk's credentials, and looks
again whenever something is plugged in or out, so that a key may be plugged in
at any time. What was typed by then is kept until it is sent or taken back.
One touch opens every disk of a mirror, unless Linux gave each disk a
credential of its own. The key's own tries limit wrong PINs: the question says
how many are left, and the last one is not used before it has said so. When the
key is unplugged, the passphrase is asked for again. A wrong passphrase costs
the key nothing, and a passphrase is never sent to it.

It waits for an answer as long as it takes, and from the third wrong one on
each answer waits longer, up to 30 seconds. A start that waits for a person
is not counted against an update that is being tried, nor toward Rescue
(*sysupdate*(8)). The power button turns the computer off.

# THE QUESTION

On the screen it is a window titled *Unlock this computer*, with the field,
a button that shows what is typed, the name of the keyboard layout and a
switch between it and *us*, and text size, contrast and speech as the
system has them. A button offers the other way: *Use the passphrase instead*
for a PIN and for a touch, and *Use a security key* for the passphrase. With
no keyboard, it asks for one and waits until one is connected.

On a serial console it is the same question in plain text, ending
*Passphrase or recovery key:*, *PIN:* or *Security key PIN:*. A star is shown for each
character. Backspace takes one back, Ctrl-U or Ctrl-C the whole line,
Ctrl-O asks for the other way, as the button does, and Enter sends it.

The keyboard layouts of _/system/settings/keymaps_, which people add on the
installed system, are on the encrypted disk and so not there yet: the
start uses a layout it has, which is *us* when the system's is one of
those. Choose a passphrase that the layout at the start can type.

# WHEN IT ASKS ALTHOUGH THE TPM SHOULD OPEN THE DISK

The TPM gives its secret only when the computer starts the way it did when
it got it. The question then says what differs:

- The Secure Boot settings changed: keys or the revocation list were
  changed in the firmware or by another system.
- The startup files changed, or the computer was started with other options,
  such as a kernel option typed at the boot menu, or the password reset of
  *Startup trouble*.
- The disk was set up with another computer's TPM, or this TPM was cleared
  or replaced, or it is turned off in the firmware.
- The TPM takes no PIN for now, after too many wrong ones.

Type the passphrase or the recovery key. Once the system has started as it
usually does and the health check has passed, the TPM is given a secret for
what starts the computer now, and the next start asks nothing. If it still
asks, say *encrypt status system* (*encrypt*(8)), which says why.

# WHEN THE SECURITY KEY DOES NOT OPEN THE DISK

- *This security key does not open this disk.* The disk was not given this key,
  or the key was reset since. Plug in another, or type the passphrase, and add
  the key again with *encrypt security-key add*.
- *Too many wrong PINs.* The key takes none until it was unplugged and plugged
  in again.
- *The PIN of this security key is blocked for good.* Only a reset of the key
  makes it work again, which loses what it opens. Type the passphrase.
- The question stays the passphrase's with the key plugged in. The log says on
  lines that start with *unlock-root: the security key* what the key answered.
  A key that Linux added without a PIN is not used.

# OPENING THE DISK ELSEWHERE

The disk is LUKS2, which Linux's *cryptsetup*(8) opens too, with the same
passphrase or the recovery key typed with its hyphens:

```
# cryptsetup open /dev/sdb3 dukovo
# mount /dev/mapper/dukovo /mnt
```

With a security key, type its PIN and touch it:

```
# systemd-cryptsetup attach dukovo /dev/sdb3 - fido2-device=auto
```

A disk that is still being encrypted in place is refused by cryptsetup,
as it would misread it; finish the encryption on Dukovo first.

# EXIT STATUS

0 when the root's disks are open, and when no encrypted disk holds the
root; 1 when nobody could be asked or the kernel refused; 3 when the power
button was pressed, on which Spark turns the computer off. Each step is said
in the log, on lines that start with *unlock-root:*.

# FILES

_/tmp/unlock-root/machine.key_
	A new key of the machine's own, which Spark puts on the root at
	_/system/state/encryption_ and removes here (*encrypt*(8)).

# SEE ALSO

*encrypt*(8), *spark*(8), *dukovo-start*(5), *dukovo-rescue*(8), *tpm*(8),
*unlock*(8)
