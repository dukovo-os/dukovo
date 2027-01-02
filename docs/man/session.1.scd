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

*session start* _NAME_ [*--* _COMMAND_...]

*session auto* _NAME_|*off*

*session follow*

*session reader* [*on*|*off*]

*session guest* *on*|*off* [*--now*]

*session settings* [*--json*]

*session settings* [*--show-people* *on*|*off*] [*--power-at-sign-in* *anyone*|*administrators*] [*--auto-sign-in* *off*|_NAME_] [*--lock-after-most* *off*|_SECONDS_] [*--screen-off* *off*|_SECONDS_] [*--screen-off-on-battery* *off*|_SECONDS_] [*--sleep* *off*|_SECONDS_] [*--sleep-on-battery* *off*|_SECONDS_] [*--lid-close* *sleep*|*lock*|*nothing*] [*--lid-close-on-battery* *sleep*|*lock*|*nothing*] [*--power-button* *shut-down*|*sleep*|*nothing*] [*--battery-critical* *off*|_PERCENT_] [*--battery-critical-does* *shut-down*|*sleep*]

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
	A machine whose graphical sign-in is turned off, as a Server
	install's is (_sessiond.toml_ off), has none: without *sessiond* it
	prints only the heading, or *[]*.

*session end* _N_
	Root only. Ends session _N_ and what it runs. Its programs are told
	first and have a few seconds to keep what is unsaved, and nobody can
	hold it (*sessiond*(8)).

*session start* _NAME_ [*--* _COMMAND_...]
	Root only. Opens _NAME_'s session on the screens with no password,
	for tests and an administrator's own use, and prints *screen
	session* _N_. The account must be one that may sign in at the screen
	now: a person's, not the guest's, not disabled or ended, inside its
	hours, and not one that has to choose a new password. With a
	command, it replaces the account's first program in the session;
	the session ends when the command does. sessiond reads the request
	as one line of at most 255 bytes, and the words of the command may
	hold no control character, so a longer one is refused by the
	command. The start is written to the audit log. Its keyring stays
	closed until the first unlock with the password (*authd*(8)).

*session auto* _NAME_|*off*
	Root only. Sets, or with *off* takes away, the account whose session
	opens by itself at the boot; it is *session settings --auto-sign-in*
	(*session.toml*(5), *auto-sign-in*). Refused for an administrator's
	account, the guest and an account that is not a person's (SES-104).

*session follow*
	Root only. Prints a line for each session as it stands, *unlocked*
	_N_ or *locked* _N_, then *front* _N_ for the one in front, and
	then a line for each change as it happens: *front* _N_, *locked*
	_N_, *unlocked* _N_ and *ended* _N_. It runs until *sessiond* ends
	the connection, which it does for a follower that does not keep up,
	and then exits with a failure. At most 8 follow at once. System
	services that mute or hold the sessions behind use the same lines
	(ADR 1130).

*session reader* [*on*|*off*]
	Says whether the screen reader is on, or turns it on or off for who
	is at the screen, without a password: it starts or stops speaking
	and stays so, also at the sign-in and lock screens, whose
	accessibility menu has the same switch (*sessiond*(8)). Only root and
	a program in the session in front may. *reader*(1) sets whether it
	starts with the computer, its voice and its rate.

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
	*power-at-sign-in*, *auto-sign-in* and *lock-after-most*, and for
	what the machine does with its power: *screen-off*,
	*screen-off-on-battery*, *sleep*, *sleep-on-battery*,
	*lid-close*, *lid-close-on-battery*, *power-button*,
	*battery-critical* and *battery-critical-does* (*session.toml*(5));
	with *--json*, as one JSON object, whose names have a *\_* for each
	*-* and whose _graphical_sign_in_ says whether the graphical sign-in,
	which alone heeds them, is turned on.

*session settings* _options_
	Root only. Sets the keys given and writes nothing else: the file's
	other keys and its comments stay. *--auto-sign-in* is refused for an
	administrator's account (SES-104). *--auto-sign-in off* and
	*--lock-after-most off* take the key away. A time is 1 to 86400
	seconds, and a percent 1 to 20. *sessiond* is told, and the change
	counts at once, but for *--show-people*, which waits for the next
	start of *sessiond*, and *--auto-sign-in*, which waits for the next
	restart of the machine. The command restarts neither. The web
	console's Accounts and Hardware pages and the desktop's Settings do
	the same.

The volume, the power mode and the eject of a volume have no command of
*session*'s, as brightness has none: a program asks them on sessiond's
socket (*volume*, *power-mode*, *eject*; *sessiond*(8), THE SOCKET).

# EXIT STATUS

0 when *sessiond*, or *authd* for *guest*, answered *ok*, and for
*list* when *sessiond* is turned off and not running. Otherwise not 0,
with its words, or that it is not running, on the standard error.

# FILES

_/system/live/sessiond/socket_
	*sessiond*'s socket.

_/system/live/authd/socket_
	*authd*'s socket, for *guest*.

# SEE ALSO

*sessiond*(8), *authd*(8), *session.toml*(5), *desktop*(1), *user*(1), *who*(1), SES-104
