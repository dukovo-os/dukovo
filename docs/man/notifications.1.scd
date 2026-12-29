notifications(1) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

notifications - list the notifications, and choose which show

# SYNOPSIS

*notifications* [*-f*] [*-n* _count_] [*--json*]

*notifications* *settings* [*--json*]

*notifications* *set* _setting_ _value_...

# DESCRIPTION

notifications lists your notifications and the system's that *notifyd*(8)
keeps, and root's lists every account's (ADR 1210). It
shows the oldest first: when each came, in UTC, the program that sent it, its
urgency if it is not normal, its title, and its body's lines indented
(ADR 0212):

```
2026-10-30 23:40:01  notify-send (backup): Backup done
    All 3 disks are copied.
2026-10-30 23:41:15  notify-send [critical]: Disk full
```

The program is the one the kernel names, or the app's ID, with the name it
said it goes by after it. One that you cleared is gone from the list, as is
one older than 14 days, or that many newer ones pushed out (ADR 1205). A
program in a bundle's sandbox cannot list them.

*notifications settings* shows your settings, each as *set* takes it, and
*notifications set* changes one. Root's are the system account's own, and
not everyone's.

# OPTIONS

*-f*, *--follow*
	Then show each new notification as it comes, until interrupted.

*-n*, *--lines* _count_
	Only the newest _count_.

*--json*
	Each as notifyd sends it, a line of JSON (*notifyd*(8)).

# SETTINGS

*do-not-disturb* *on*|*off*|*hour*|*tomorrow*|*back*
	No banner shows while it is on but of what is critical. *hour* turns
	it on for an hour and *tomorrow* until 7:00 the next morning. *off*
	in the hours of the schedule holds until they end. *back* undoes the
	last turn by hand, also one that an AI client asked for, while it
	holds.

*schedule* _days_ _from_ _to_, *schedule* *never*
	When do not disturb is on by itself, in the computer's time zone. It
	begins at _from_ on each of _days_ and ends at the next _to_, which
	may be past midnight. _days_ is *daily*, or days and spans of days:
	*mon-thu,sun*.

*full-screen* *on*|*off*
	Whether do not disturb is on while a window fills a screen; *on*
	unless set.

*history* *kept*|*session*|*off*
	How long your notifications are kept: 14 days, and through a restart
	(the default); until you sign out, and never on the disk; or not at
	all, where one is gone when its banner is.

*show* _sender_ *banner*|*center*|*off*
	How a sender's show: as a banner and in the notification center (the
	default), in the center alone, or not at all. _sender_ is an app's
	ID, *program/*_name_ for a program that is no app, or *system*, whose
	critical ones show whatever is chosen.

*critical* _app_ *on*|*off*
	Whether an app that may send critical notifications does; *on* unless
	set.

*kind* _app_ _kind_ *on*|*off*
	Whether an app's notifications of one of the kinds that its manifest
	names (*manifest.json*(5), *notices*) come at all; *on* unless set.

```
notifications set schedule mon-fri 22:00 07:00
notifications set show org.example.chat center
```

# EXIT STATUS

0, or 1 if notifyd is not running, refuses, or for a mistake in the command
line.

# SEE ALSO

*notify-send*(1), *notifyd*(8)
