session(1) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

session - the graphical session: show its state, lock it, switch people, sign out

# SYNOPSIS

*session*

*session lock*

*session switch*

*session sign-out*

*session list* [*--json*]

*session end* _N_

*session guest* *on*|*off* [*--now*]

*session settings* [*--json*]

*session settings* [*--show-people* *on*|*off*] [*--power-at-sign-in* *anyone*|*administrators*] [*--auto-sign-in* *off*|_NAME_] [*--lock-after-most* *off*|_SECONDS_]

# DESCRIPTION

*session* asks *sessiond*(8) about the graphical sessions on the screens
(ADR 1125). It sends one request to _/system/live/sessiond/socket_ and
prints the answer. *session guest* asks *authd*(8) instead, at
_/system/live/authd/socket_, which keeps the guest's account.

# COMMANDS

*session*
	Says whether the session the command runs in is on the screens and
	what it is doing: *screen* _N_ *front*, *screen* _N_ *locked* or
	*screen* _N_ *behind*, or *not a screen session*. Anyone may ask.

*session lock*
	Locks the session the command runs in, as Super+L does. Only a
	program in that screen session may.

*session switch*
	Locks the session and shows the people who may sign in, as Switch
	user does. Only a program in that screen session may.

*session sign-out*
	Signs the person out as Sign out on the secure screen does. Only a
	program in that screen session may.

*session list*
	Root only. Prints a line for each session: the number, the
	account's name, *front*, *locked* or *behind*, and the Unix time it
	opened, or *-* where it is not known. With *--json* it prints them as JSON.

*session end* _N_
	Root only. Ends session _N_ and what it runs, as *user end* does for
	an account. What was not saved is lost.

*session guest on*
	Root only. Turns the guest on (ADR 1126): the sign-in screen offers
	Guest, which anyone signs in to without a password, one session at
	a time, and everything it leaves is erased at its sign-out
	(*authd*(8), GUEST). Refused with SES-105 when an account or a group
	named *guest* is there already. The guest is off at first.

*session guest off* [*--now*]
	Root only. Turns the guest off: its account and home go once its
	last session is erased. Refused while a guest session runs, unless
	*--now* ends that session first; what the guest did not save is lost
	either way.

*session settings* [*--json*]
	Says what _/system/settings/session.toml_ gives for *show-people*,
	*power-at-sign-in*, *auto-sign-in* and *lock-after-most*
	(*session.toml*(5)); with *--json*, as one JSON object.

*session settings* _options_
	Root only. Sets the keys given and writes nothing else: the file's
	other keys and its comments stay. *--auto-sign-in off* and
	*--lock-after-most off* take the key away. A time is 1 to 86400
	seconds. The change takes effect when *sessiond* starts again,
	which locks every session, and the command does not restart it.
	The web console's Accounts page does the same.

# EXIT STATUS

0 when *sessiond*, or *authd* for *guest*, answered *ok*. Otherwise
not 0, with its words, or that it is not running, on the standard
error.

# FILES

_/system/live/sessiond/socket_
	*sessiond*'s socket.

_/system/live/authd/socket_
	*authd*'s socket, for *guest*.

# SEE ALSO

*sessiond*(8), *authd*(8), *session.toml*(5), *desktop*(1), *user*(1), *who*(1)
