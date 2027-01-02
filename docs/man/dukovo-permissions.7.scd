dukovo-permissions(7) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

dukovo-permissions - how an app asks for the screen or for control while it runs

# DESCRIPTION

An app asks for some permissions while it runs, once the person does what
needs them: to be given a window or the screen (*screen.capture*), to use
the mouse and keys (*input.control*), to have Terminal in its window
(*terminal*) and to read the person's name, email and
signing key from Git's settings (*git.settings*, *docd*(8)). The list of the fonts that the person
installed (*fonts*) is reserved: no manifest names it yet, so nobody is asked
for it. The window server, *windowd*(1), asks the person on a
card of its own, and *bundled*(8) keeps the answer. The Wayland protocol
*dukovo_permissions_v1* is how an app asks and hears where it stands (ADR
1270).

This page is for whoever writes a toolkit, and for the person who wants to
know what an app may ask and when. The permissions, and how long an answer
to each lasts, are in *manifest.json*(5), AT USE.

# WHEN THE PERSON IS ASKED

A card shows only if all of this is so:

- The program is an app's first process, in a screen session. In a
  desktop that was started at a console with *desktop*(1), and for a
  program that is no bundle's, nobody is asked.
- The app's manifest names the permission.
- The person has not answered for it.
- The person pressed a key or a button in one of the app's windows in the
  last second, or did something in it through their screen reader, and
  that was after the app's last question was over.
- No other question of the app's waits or shows, and its last one brought
  a yes, or long enough ago no answer or a no: a minute, which doubles
  each time in a row up to an hour.
- The session is not locked, and the desktop is in front.

The card says in the system's words what is asked for, quotes the app's
reason under them, and names the app and its ID. "Don't allow" is what
Enter chooses.

# THE PROTOCOL

The protocol's file is _dukovo-permissions-v1.xml_ of the window
protocols. The program binds *dukovo_permissions_v1*, version 1, and asks
with *ask*(permission, reason, serial):

*permission*
	The permission's name in the manifest, at most 64 bytes.

*reason*
	Why, in the person's language, at most 400 bytes. Line breaks are
	shown as spaces.

*serial*
	The serial of the key or button event that the person made, or 0 after
	an act of theirs that reached the app as neither.

An empty text, one that is too long or not UTF-8 and a reason of spaces are
the error *bad_text*, which ends the program's connection. So does
*too_many*, for a program that has more than 16 of these objects.

The window server sends:

*state*(permission, state)
	Where a permission stands: *undeclared*, *not_asked*, *granted*,
	*granted_once* or *denied*. It comes for each permission after the
	program binds the protocol, and each time one changes. What the person
	takes back ends at once.

*answered*(permission, outcome)
	What became of a request: *decided*, when the last *state* says what
	the person said, now or before; *not_now*, when they were not asked or
	did not answer; *undeclared*, when the manifest does not name the
	permission; *no_app*, when the program is not an app's first process.
	Each request has one.

An app that is told *not_now* does without, and may ask again when the
person next does what needs the permission. It is not told why.

# TROUBLESHOOTING

*No question shows.* windowd's log says why, once for each reason and
process: look for lines that begin with *permissions:* in *log desktop
windowd*. An app that asks as it opens, from a timer or after work that took
longer than a second names no event that counts.

*An app may nothing that it was allowed.* While bundled is away no app may
anything of this kind. windowd's log has a line that *bundled does not say
what apps may*, and the link is made again by itself.

# SEE ALSO

*manifest.json*(5), *bundled*(8), *bundle*(1), *windowd*(1),
*dukovo-global-shortcuts*(7), *dukovo-capture*(7)
