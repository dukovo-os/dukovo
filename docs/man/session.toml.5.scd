session.toml(5) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

session.toml - what the sign-in screen shows, who may shut down, and when screens turn off

# SYNOPSIS

_/system/settings/session.toml_

# DESCRIPTION

*sessiond*(8) reads this file when it starts. It is an administrator's
to write, and it need not exist. A key it does not have is as built.
After a change, tell *sessiond*:

```
elevate service sessiond restart
```

Restarting *sessiond* locks every session, which is the safe state, and
a person unlocks theirs with their password.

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

*lock-after-most =* _seconds_
	The longest a session may stay without input before it locks,
	whatever the person set in *session.lock_after* (*windowd.json*(5)).
	A window that holds idle off does not delay it. Not set as built:
	only the person's own time applies.

*screen-off =* _seconds_
	How long without input before the screens turn off with a session
	in front. 600 as built. 0 never.

*screen-off-on-battery =* _seconds_
	The same on battery. 300 as built. Read from release step L2b on
	and ignored now.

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

# FILES

_/system/settings/session.toml_
	The setting.

# SEE ALSO

*sessiond*(8), *session*(1), *authd*(8), *windowd.json*(5), *prompt.toml*(5), SES-104
