ssh-agent-keyring(1) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

ssh-agent-keyring - the SSH agent of your session, with your keyring's keys

# SYNOPSIS

*ssh-agent-keyring*

# DESCRIPTION

Every session of yours names an SSH agent in *SSH_AUTH_SOCK*.
*authd*(8) makes its socket at your first sign-in and starts
*ssh-agent-keyring* as you when a program first connects; you do not run
it (ADR 0987). It ends with your last session.

It offers the keys of kind *ssh-key* of your keyring (*keyring*(1)),
asked of authd at each list and each signature, so that a locked keyring
offers none. After them it offers the keys of a smart card that is plugged
in (see below). Keys that *ssh-add*(1) gives it stay in its memory until it
ends, or for the time *-t* says. RSA keys sign with SHA-256 or SHA-512.

*ssh-add -d* of a key of the keyring or a card hides it until the agent ends;
the keyring or card keeps it. *ssh-add -D* does so for all. *ssh-add -x* locks the
agent until *ssh-add -X* with the same words.

It serves your own programs alone: not those of another user, of an app
in a sandbox, or of a help session. It serves 64 connections at once. With no connection and no key
in its memory for 10 minutes, and unlocked, it ends, and starts again
at the next use.

It does not ask before a key is used (*ssh-add -c* is refused), loads no
PKCS#11 library (*ssh-add -s* is refused), and answers the extension
_session-bind@openssh.com_ as unsupported.

# SMART CARDS

The keys for signing in of each PIV card that is plugged in are offered with
the comment _PIV slot 9a (card0)_, the one of slot 9a first and then that of
slot 9e: RSA keys, ECDSA keys with P-256 and P-384, and Ed25519 keys. Slot 9c
is for signing documents and wants the PIN each time, and the others are for
decrypting, so they are left out.

A card's keys are offered while it is locked too. They sign once you gave the
card its PIN with *security-key unlock* (*security-key*(1)), until you take
it out, lock it or leave the computer. A signature that a locked card was
asked for fails, and *elevate log keysd* says how to unlock it. If the key wants to be
touched for each signature, it blinks, and the agent waits for 60 seconds.

Only programs at this computer are offered them: not those of a session over
SSH, of a job or of the web console, even if they are yours (ADR 0989).

# SEE ALSO

*keyring*(1), *security-key*(1), *ssh*(1), *ssh-add*(1), *sshd*(8), *authd*(8),
*keysd*(8)
