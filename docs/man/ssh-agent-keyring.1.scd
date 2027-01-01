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
offers none. Keys that *ssh-add*(1) gives it stay in its memory until it
ends, or for the time *-t* says. RSA keys sign with SHA-256 or SHA-512.

*ssh-add -d* of a key of the keyring hides it until the agent ends; the
keyring keeps it. *ssh-add -D* does so for all. *ssh-add -x* locks the
agent until *ssh-add -X* with the same words.

It serves your own programs alone: not those of another user, of an app
in a sandbox, or of a help session. It serves 64 connections at once. With no connection and no key
in its memory for 10 minutes, and unlocked, it ends, and starts again
at the next use.

It does not ask before a key is used (*ssh-add -c* is refused), does not
use smart cards, and answers the extension
_session-bind@openssh.com_ as unsupported.

# SEE ALSO

*keyring*(1), *ssh*(1), *ssh-add*(1), *sshd*(8), *authd*(8)
