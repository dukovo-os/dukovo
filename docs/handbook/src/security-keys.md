<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Security keys and smart cards

A security key is a small device on USB that proves that you are at the
computer. It wants its PIN and a touch, and what it holds cannot be copied
off it. Dukovo takes keys with FIDO2, such as a YubiKey 5, a Nitrokey 3 or a
SoloKey.

A smart card holds keys that sign and decrypt, and wants a PIN as well.
Dukovo takes PIV cards, as many companies and governments give out, in any
USB card reader. Many security keys are a smart card too.

With either you can:

- [sign in, unlock the screen and elevate](users.md#signing-in-with-a-security-key)
  in place of your password;
- with a security key, [open an encrypted disk](encrypting.md#a-security-key);
- with a smart card, [sign in over SSH](#ssh-with-a-smart-card) to other
  computers.

The full references are security-key(1), ssh-agent-keyring(1) and keysd(8).

## What is plugged in

Plug the key or card in and look:

```
$ security-key
Security key (fido0): PIN set
Smart card (card0): locked. Unlock it with: security-key unlock
```

Use a USB 3 or USB-C port: older computers' USB 2 controllers do not carry
security keys and card readers yet.

Keys and cards work only for the person at this computer, signed in at its
screen or at a console. Over SSH you see the list, and nothing else: the
computer that the key is plugged into is the one that uses it.

## The PIN of a security key

A new security key has no PIN. Give it one before you use it:

```
$ security-key pin
Choose a PIN for the security key (fido0). If you forget it, the key has to be reset, which erases it.
New PIN, 4 characters or more:
The new PIN again:
The PIN of the security key (fido0) is set.
```

The same command changes a PIN later. It may have letters.

The PIN stays in the key: no computer keeps it, and it is the same on each
computer you use the key with. After 8 wrong ones in a row the key is blocked
and has to be reset with its maker's program, which erases it. So have a
second key, or keep your password: nothing here is opened by a security key
alone.

## The PIN of a smart card

A card comes with a PIN. If it is the maker's, such as `123456` on a new
YubiKey, change it first:

```
$ security-key pin card0
PIN of the smart card (card0) until now:
New PIN, 6 to 8 digits:
The new PIN again:
The PIN of the smart card (card0) is changed.
```

A device that is both has two PINs, one as a security key and one as a card,
so the command wants the name from the list.

After 3 wrong PINs a card is blocked. Its PUK, a second code that came with
it, opens it again, in its maker's program on another computer.

## Unlocking a smart card

```
$ security-key unlock
PIN of the smart card (card0):
The smart card (card0) is unlocked for you.
It locks when you take it out, when you sign out, and with: security-key lock
```

While a card is unlocked, the programs you run at this computer use its keys
without asking, as they do the keys of your SSH agent. Take the card out when
you leave, or run `security-key lock`. Nobody else can use it meanwhile.

## SSH with a smart card

Your SSH agent offers a card's keys after those of your keyring. Give the
server the public line, with the card plugged in:

```
$ ssh-add -L
ecdsa-sha2-nistp256 AAAA... PIV slot 9a (card0)
```

Put that line into `~/.ssh/authorized_keys` on the server, or have
`ssh-copy-id` do it. Then unlock the card and sign in:

```
$ security-key unlock
$ ssh server.example.org
```

The key stays in the card, so nobody can take it from this computer. If the
card was set up to want a touch for each signature, it blinks: touch it.

The card needs a key for it first, in slot 9a, with its certificate. Your
company's card has one. On a YubiKey of your own, make one on another computer
with Yubico's program: `ykman piv keys generate` and `ykman piv certificates
generate`.

Keys of a card are only for programs at the computer it is plugged into. In a
session over SSH to this computer, `ssh-add -L` leaves them out.

## Other programs

Programs that support PKCS #11 can use a smart card's keys through
`/system/libraries/pkcs11/dukovo-cards.so`, while you are at the computer. The
card's private keys never leave it. See dukovo-pkcs11(7).

## Troubleshooting

- **"No security key or smart card is plugged in"**, though one is: look at
  `elevate log` right after you plug it in. If its line says that the
  controller does not carry it, use another port.
- **"its card cannot be used here"**: the card is not a PIV card, as most bank
  and health cards are not, or it is put in the wrong way round.
- **ssh says "agent refused operation"**: the card is locked. Run
  `security-key unlock`.
- **"Somebody else has this card unlocked"**: take the card out and put it
  back. That locks it, and you can unlock it with its PIN.
- **"It is busy with another request"**: another program waits for a touch.
  Touch the key, or end that program.
- `elevate log keysd` shows who asked what of a key or card, and how it ended.
