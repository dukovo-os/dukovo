web-picture(8) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

web-picture - fetch one picture from the web for an app

# SYNOPSIS

*web-picture*

# DESCRIPTION

An app that shows a picture from the web does not fetch it itself: DukUI, in
the app, starts web-picture for each one, six at once at most, so that no app
holds the code for secure connections or reads what a server sends beside the
picture. It is not started by hand.

It runs in the app's own sandbox, so it may connect only where the app's
*network.outbound* permission lets the app. It takes no arguments, reads no
environment and opens no file of the person's. Before it reads the address it
reads the system's trusted certificates, _/etc/hosts_ and _/etc/resolv.conf_,
and then it lets go of every right but that to send to the internet: it can
open no file, start no other program and reach no machine on the network this
computer is on. A name that is not in _/etc/hosts_ is asked of *resolved*(8).

One line with an address comes on standard input. It is fetched only over
*https*, from addresses on the internet alone: not from this computer, the
network it is on or a provider's own. A name one of whose addresses is such is
refused, and each redirect is checked as the first address was, five at most.
No cookie and no referrer is sent, and the only name is the system's. All of
it ends a minute after it began, and the file may have 8 MiB.

The answer on standard output is one line:

*ok* _length_
	So many bytes follow.

*address*
	The address, or one it redirects to, is not an *https* address that
	can be fetched.

*local*
	The address leads to this computer or the network it is on.

*unreachable*
	No connection, or the server gave no picture.

*too-large*
	The file has more than 8 MiB.

On a developer's computer there is no web-picture: *dukovo preview* does the
same itself.

# EXIT STATUS

0 once the answer is written, whatever it says. 1 when it could not be read or
written, with the reason on standard error.

# SEE ALSO

*file-worker*(8), *resolved*(8)
