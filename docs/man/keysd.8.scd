keysd(8) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

keysd - speak to security keys and smart cards

# SYNOPSIS

*keysd*

# DESCRIPTION

keysd is the one program that opens the security keys and card readers that
are plugged in (_/devices/keys_, *radix-keys*(4)). The others ask it for what
they need: a proof that a person is there, a signature, a new PIN. None sends
a device commands of its own (ADR 0989). Spark runs keysd as the *keysd*
service. People use it through *security-key*(1) and the SSH agent
(*ssh-agent-keyring*(1)).

It speaks CTAP 2 to security keys, and to cards PIV (NIST SP 800-73) through
CCID readers, with keys of RSA with 2048 to 4096 bits, ECDSA with P-256 and
P-384, and Ed25519. A security key from before FIDO2 (U2F alone) is listed
and not used.

A security key is opened for each request and closed after it. A card gets
power when somebody first asks for its keys, and keeps it until it is taken
out. Between requests keysd waits and does not run.

# WHO MAY ASK

Everyone may ask what is plugged in.

The keys of cards, the unlocking of a card and the PINs are for the person
at this computer: whose session has the screen, as *sessiond*(8) says, or who
is signed in at a console, and for root. It is the session of the program
that asks that counts. One that came over SSH, from a job, from the web
console or from a help session is refused, whoever it belongs to.

Registering a security key and the proofs with which the system opens
something are root's to ask.

A card that a person unlocked works for that person's programs alone, until
it is taken out or locked, or the person is no longer at the computer. Then
keysd takes its power away, and the card forgets the PIN. Until then it
answers everybody else that the card is in use.

# PINS

keysd keeps no PIN and writes none to the log. It has one in memory for the
request that it came with.

If a wrong PIN would be the last, the first request that could spend that try
is refused and says so. The next one from the same person is carried out.

To prove that a person knows the PIN of a card that is unlocked already, the
card is asked for the PIN anew. If it is wrong, the card is locked.

# LIMITS

It serves 64 connections at once, 8 for each person and 48 for all but root.
A request waits up to 10 seconds for a device that is busy with another, up
to 30 seconds for a security key to be plugged in, and as long for a touch.
When the program that asked ends or hangs up, the request ends with it.

With more than one security key plugged in, none is registered, and with more
than one locked card, none is unlocked: the PIN could go to the wrong one.

# LOG

Each request but the lists leaves a line in the log that says who asked, for
what, on which device, and how it ended:

```
keysd: user 1000, process 412: unlock on card0: done
keysd: user 1000, process 430: sign on card0: pin-needed: The card is locked. Unlock it with: security-key unlock
```

*elevate log keysd* shows them. Besides, it says when it locks a card because its
person left, and what is wrong with a device that it cannot use.

# FILES

_/devices/keys_
	The security keys and card readers, root's alone.

_/system/live/keysd/socket_
	The socket keysd answers on, for the system's own programs.

_/system/settings/spark/services/keysd.toml_
	The service.

# SEE ALSO

*security-key*(1), *ssh-agent-keyring*(1), *radix-keys*(4), *authd*(8),
*sessiond*(8), *spark*(8), *service*(8)
