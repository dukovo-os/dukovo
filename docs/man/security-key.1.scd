security-key(1) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

security-key - show security keys and smart cards, set their PINs, unlock a card

# SYNOPSIS

*security-key* [*list* [*--json*]]

*security-key pin* [_name_]

*security-key unlock*

*security-key lock*

# DESCRIPTION

A security key is a small device on USB that proves that you are there: it
wants its PIN and a touch. A smart card holds keys that sign and decrypt, in
a card reader or in a security key that is both (PIV). *security-key* shows
those that are plugged in and looks after their PINs. *keysd*(8) speaks to
them (ADR 0989).

They work only for the person at this computer, signed in at its screen or
at a console. Over SSH only the list is shown.

## list

One line for each device, which is also what *security-key* alone shows:

```
$ security-key
Security key (fido0): PIN set
Smart card (card0): locked. Unlock it with: security-key unlock
```

The name in parentheses is the device's, for as long as it is plugged in. A
device that is both a security key and a smart card has a line for each.

## pin

Sets the PIN of a security key that has none, or changes the PIN of a
security key or a smart card. It asks for the PIN until now, if there is one,
and twice for the new one. _name_ says which, if there is more than one.

A security key's PIN has 4 characters or more, which may be letters, and a
smart card's 6 to 8 digits. The two PINs of a device that is both are not
the same one.

Each PIN has a few tries: a security key 8, a smart card 3 unless it was set
up otherwise. After a wrong PIN the command says how many are left and ends.
When one is left you are told so first, and that try is not spent before you
type the PIN again. With none left, a smart card is opened with its PUK, by
its maker's program on another computer. A security key has to be reset,
which erases it.

## unlock

Asks for the smart card's PIN. From then on your programs at this computer
use the card's keys without asking: *ssh*(1) finds them in your SSH agent
(*ssh-agent-keyring*(1)). The card stays unlocked until you take it out, run
*security-key lock*, or sign out or leave the screen to somebody else.

While it is unlocked for you, no one else uses the card or tries a PIN on it.

A card's key for signing documents (slot 9c) wants the PIN right before each
signature. Unlocking the card is enough for one.

## lock

Ends that. The card forgets the PIN.

# OPTIONS

*--json*
	Prints the list as one line of JSON, for a script. *security_keys*
	holds for each its *name*; *pin*, which is *set*, *unset*, *blocked*
	after too many wrong ones, or *unusable* if the key is too old or does
	not answer; and *fingerprint*, whether it knows a finger.
	*card_readers* holds for each its *name*, and *card*, which is *none*,
	*locked*, *unlocked* for you, or *unusable* if the card is no PIV card
	or does not answer.

*--help*
	Prints a short help text.

# EXIT STATUS

0 if it was done, and 1 if not. Why not is said on standard error.

# EXAMPLES

Give a new security key its PIN:

```
$ security-key pin
Choose a PIN for the security key (fido0). If you forget it, the key has to be reset, which erases it.
New PIN, 4 characters or more:
The new PIN again:
The PIN of the security key (fido0) is set.
```

Sign in to a server with the key on a smart card:

```
$ security-key unlock
PIN of the smart card (card0):
The smart card (card0) is unlocked for you.
It locks when you take it out, when you sign out, and with: security-key lock
$ ssh server.example.org
```

# SEE ALSO

*ssh-agent-keyring*(1), *ssh*(1), *keyring*(1), *keysd*(8), *radix-keys*(4)

The handbook's chapter _Security keys and smart cards_ shows how to set one
up.
