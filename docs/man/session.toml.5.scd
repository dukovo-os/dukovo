session.toml(5) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

session.toml - what the sign-in screen shows, who may shut down, and when screens turn off and the machine sleeps

# SYNOPSIS

_/system/settings/session.toml_

# DESCRIPTION

*sessiond*(8) reads this file when it starts. It is an administrator's
to write, and it need not exist. A key it does not have is as built.

*session settings* (*session*(1)) and the web console change the file and
have *sessiond* read it again: *show-people* counts from the next start of
*sessiond*, *auto-sign-in* from the next restart of the machine, and every
other key at once. After a change with an editor, start *sessiond* again:

```
elevate service sessiond restart
```

This locks every session, which is the safe state, and a person unlocks
theirs with their password.

# KEYS

*show-people =* _true_ | _false_
	Whether the sign-in screen shows a tile for each person. With
	*false* it asks for a name and a password and says nothing about
	whether the name exists. *true* as built.

*power-at-sign-in =* *"anyone"* | *"administrators"*
	Who may shut down or restart from the sign-in screen, the lock
	screen and the tiles. With *"administrators"* the screen asks for
	an administrator's name and password first. *"anyone"* as built.
	Where a person is signed in, the rules of *sessiond*(8), *THE POWER
	BUTTON*, still apply.

*power-mode =* *"anyone"* | *"administrators"*
	Who may change the power mode from the desktop: whoever is in front,
	or an administrator alone (*sessiond*(8), *power-mode*). *"anyone"*
	as built.

*lock-after-most =* _seconds_
	The longest a session may stay without input before it locks,
	whatever the person set in *session.lock_after* (*windowd.json*(5)).
	A window that holds idle off does not delay it. Not set as built:
	only the person's own time applies.

*screen-off =* _seconds_
	How long without input before the screens turn off with a session
	in front. 600 as built. 0 never.

*screen-off-on-battery =* _seconds_
	The same on battery. 300 as built. 0 never.

*sign-in-screen-off =* _seconds_
	How long without input before the screens turn off at the sign-in
	screen. 60 as built. 0 never.

*auto-sign-in =* _name_
	The account whose session opens by itself, with no password, at
	*sessiond*'s first start after each boot. *sessiond* marks that start
	with _/system/live/sessiond/booted_, which a new boot makes anew, so
	a restart of *sessiond* opens nothing: the person may have signed out
	since. The session's keyring stays closed until its first unlock
	with the password. The account must be a person's that signs in at
	the screen and no administrator's (SES-104); the guest is refused.
	*session auto* and *session settings --auto-sign-in* (*session*(1))
	write it and check this; *authd*(8) checks again at the boot, since
	an account may have become an administrator after, and a managed
	account outside its hours, one that is disabled or ended and one
	that must choose a new password are refused too. The sign-in screen
	shows as usual then, and the log says why. Not set as built.

The keys below are what the machine does with its power (ADR 1183). A
machine that is plugged in never sleeps by itself as built, since others
may be using it over the network.

*sleep =* _seconds_
	How long without input before the machine sleeps while it is
	plugged in. 0, as built, never. A program that keeps the screen on,
	as a player does, and *power awake* (*power*(8)) keep it awake too.

*sleep-on-battery =* _seconds_
	The same on battery. 900 as built. 0 never.

*lid-close =* *"sleep"* | *"lock"* | *"nothing"*
	What closing the lid does while the machine is plugged in. *"sleep"*,
	as built, locks the session as *"lock"* does and puts the machine to
	sleep, unless another screen shows. *"lock"* locks the session, if its
	person has it so (*session.lock_on_lid*, *windowd.json*(5)), and
	turns the screens off. *"nothing"* leaves both alone.

*lid-close-on-battery =* *"sleep"* | *"lock"* | *"nothing"*
	The same on battery. *"sleep"* as built.

*power-button =* *"shut-down"* | *"sleep"* | *"nothing"*
	What a press of the machine's power button does. *"shut-down"* as
	built. Holding it for several seconds turns off any machine, as its
	firmware sees to that.

*battery-critical =* _percent_
	The charge at which the battery is almost empty and the machine
	does what *battery-critical-does* says, 60 seconds after the person
	at the screen is told. Plugging the machine in calls it off. 0 to
	20; 3 as built; 0 never.

*battery-critical-does =* *"shut-down"* | *"sleep"*
	What the machine does then. *"shut-down"*, as built, stops every
	program in order. *"sleep"* keeps what is open for as long as the
	last of the charge lasts, and it is lost when that is gone.

A value of the wrong kind is said in the log and the key is as built.
A key that is not in this list is kept and said once in the log.

# EXAMPLES

Lock every session after 10 minutes at most, and turn the sign-in
screen off after 30 seconds:

```
lock-after-most = 600
sign-in-screen-off = 30
```

Ask for an administrator's password before shutting down from the
sign-in screen, and show a name field in place of the tiles:

```
power-at-sign-in = "administrators"
show-people = false
```

Sleep after half an hour while plugged in too, and only lock when the
lid of a laptop on a desk is closed:

```
sleep = 1800
lid-close = "lock"
```

# FILES

_/system/settings/session.toml_
	The setting.

# SEE ALSO

*sessiond*(8), *session*(1), *power*(8), *authd*(8), *windowd.json*(5), *prompt.toml*(5), SES-104
