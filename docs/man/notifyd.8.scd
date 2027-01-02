notifyd(8) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

notifyd - keep notifications and pass them to the screen

# SYNOPSIS

*notifyd*

# DESCRIPTION

notifyd takes notifications from programs, keeps them for each account
they are for, and passes them to the programs that show them (ADR 1205):
the desktop as banners and in its notification center (*desktop*(1)), and
*consoled*(8) on the bottom line of the screen (ADR 0212). It says by the
account's settings which shows as a banner, and takes what the person
answers back to the program that sent it. Spark runs it as the *notifyd*
service, before the services that have something to tell at a start.

A program sends a notification with *notify-send*(1), or by writing a
request, a line of JSON, to notifyd's socket,
_/system/live/notify/socket_:

```
{"ask":"send","title":"Backup done","body":"All 3 disks are copied.",
 "urgency":"normal","seconds":8,"app":"backup"}
```

(one line). notifyd answers with the notification's number, *{"id":7}*, or
why it refused it, *{"error":"..."}*, and closes the connection. Only
*title* is needed. The rest:

*body*
	The text under the title, which may have several lines.

*urgency*
	*low*, which shows no banner, *normal* (the default) or *critical*,
	which stays until it is answered and comes through do not disturb.
	*critical* counts from the system, and from an app whose manifest
	asks for the permission *notifications.critical*
	(*manifest.json*(5)) and that the person has not turned off;
	another's is *normal*.

*seconds*
	How long to show it, 8 by default, at most 60, and 0 for until it is
	answered.

*app*
	A name the program goes by. It is shown after the program's own, as
	*notify-send (backup)*, never alone.

*terminal*
	The terminal the program runs on, as *pts/3*: a console does not
	show the notification while it shows that terminal.

*key*, *replaces*
	The sender's own name for the notification, and the number of an
	earlier one of the sender's. The new one takes the place of the
	earlier one, keeps its number and shows again; where only *progress*
	is another, it changes without a banner.

*thread*
	What it belongs to, as a conversation: those of one thread are shown
	together.

*kind*
	Which of the kinds of notices it is that the manifest of its app names
	(*manifest.json*(5), *notices*), by its ID: one word of lowercase
	letters, digits and *-*, at most 32 characters. One of a kind that the
	person turned off does not come, whatever its urgency. notifyd does not
	read the manifest: a kind that it lacks is held by the choice for the
	app as a whole. At most 32 kinds of an app are kept as turned off, also
	while the app is gone.

*actions*, *open*, *reply*
	Up to 4 buttons, each *{"id":"mark","label":"Mark as read"}*, the ID
	of the action that a press on the notification itself is, and the
	words of an empty field to reply in.

*progress*
	How far something is: *{"percent":40}* or *"unknown"*. Such a
	notification stays when it is pressed and when all are cleared.

*picture*
	A PNG or JPEG file of up to 1 MiB, *{"kind":"png","bytes":20480}*,
	whose bytes follow the line. notifyd checks its size and its first
	bytes, and never decodes it.

*at*, *repeat*
	When it shows, *{"local":"2026-12-24T08:00"}* in the computer's time
	zone or *{"instant":1798099200}* in seconds since 1970, and how often
	again: *"daily"*, *{"weekly":[1,5]}* with the days from 1 for Monday,
	*"monthly"*, *"yearly"* or *{"every":3600}* in seconds. Up to 64 of
	one sender and 256 of an account wait, with 16 MiB of pictures. One
	shows when a desktop of the account's is there; else at the next
	sign-in if that is less than a day later, and after that the desktop
	only says how many were missed. A time that the clocks skip is the
	first after it, and one that they repeat comes once.

*to*
	Root's to give: the accounts, by number, that alone are shown the
	notification, besides root. *authd*(8) addresses so what tells that
	an account is managed (ADR 1110) and that one ends, and a root shell
	what tells that a long command ended.

notifyd cuts a title to 120 characters and a body to 1000, shows a tab as a
space and any other control character as *?*, and keeps no newline in a
title. A line has 32 KiB at most.

*{"ask":"withdraw","key":"copy"}* takes back what the sender sent with that
key, shown or still waiting for its time.

# WHO SENT THEM

notifyd puts on each notification the number of the process that sent it,
that process's name and the account it acted for when it connected, as the
kernel gives them, whatever the request says. A program in a bundle's
sandbox (*bundle*(1)) finds at _/system/live/notify_ a folder with a socket
of its own, _/system/live/notify/apps/socket_. notifyd asks *bundled*(8)
which app such a program is, and shows the notification as that app's. One
that bundled does not name within 2 seconds is shown as *unknown app*, with
its process's name after it as *unknown app (backup)*. All such of an account
are one sender, whatever they are called.

A sender is an app of an account, or an account's programs of one name. It
may send 10 notifications in any 10 seconds; notifyd refuses more, and logs
once that it does. From the fifth within a minute they are kept without a
banner.

# WHO READS THEM

A notification may hold private text, so notifyd sends a program only
what is for the account it acts for (ADR 1210), in a list and as it
comes:

- root's programs have every one, with *to* on those addressed to
  accounts;
- another account's have those its own programs sent, those root sent,
  which are the system's, and those root addressed to it;
- a program whose account the kernel does not name has none, and what
  such a program sends goes to root alone.

A program in a bundle's sandbox reads none: its socket takes *send*,
*withdraw* and *answers* and refuses all else. What a bundle's program that
root runs sends is not the system's: it goes to root alone.

The request

```
{"ask":"list","count":5,"follow":true}
```

answers with the newest 5 kept (all without *count*), oldest first, a line
of JSON each, and with *follow* goes on sending each new one as it comes:

```
{"id":7,"time":"2026-10-30T23:40:01.123456Z","process":57,
 "name":"notify-send","user":1000,"app":"backup","urgency":"normal",
 "title":"Backup done","body":"All 3 disks are copied.","seconds":8,
 "banner":true}
```

It has what was sent and besides: *user*, the number of the account the
sender acted for, 0 for the system's own programs, left out if the kernel
did not say; *desktop*, that *windowd*(1) of the account's desktop sent it (THE
DESKTOP); *bundle*, the app's ID,
with the number of its maker behind it where another maker's app had the ID
before (*bundled*(8), _makers_ in FILES); *timed*, that the sender said how long
it shows, without which *seconds* is notifyd's 8 and a program that shows
notifications may use a time of its own; *banner*, whether it shows as one;
*crowded*, how many of its sender's have come too fast for one; *asks*, that
the person has not said yet whether they want this app's (ADR 1208); and
*seen*, that they had the notification center open since.

# ANSWERS

A connection that asks *{"ask":"answers"}* stays open, takes any number of
requests, and is told of what people do with its sender's notifications:

```
{"answer":{"id":7,"key":"copy","action":"open","activation":"b2f1"}}
{"answer":{"id":8,"reply":"On my way"}}
{"closed":{"id":9}}
```

An app is told of all its own, the system's programs of those that a
program of their name sent, with the *account* and *session* of who
answered, and another program of those its own process sent. Where no such
connection is open, an answer to an app or to the system waits 30 seconds
for one, in which the desktop starts the app.

*activation* comes with a press where the app runs already. It is an
activation token (*xdg-activation-v1*): a window that the app names it for
comes in front with the keyboard, once and within 30 seconds, unless the
person went on to another program (*windowd*(1)).

# THE DESKTOP

Only a desktop answers. *authd*(8) opens a connection for it as root, says
*{"ask":"desktop","account":1000,"session":4}* and hands it on; from then
on it speaks for that account. It is told the account's settings, the apps
that listen for answers, what is kept, *"ready"*, and then each thing as it
happens. A second one for the same session ends the first.

A desktop also tells its person of the system's work, such as files that
were copied while no window showed that (*docd*(8)). What it sends on its
connection is the system's, for its own account alone, never critical and
without a picture; it withdraws nothing that another sent, and forgets no
account.

*windowd*(1) tells its person of the pictures of the screen that it saved, on a
connection of its own. They are the account's, with their pictures, and are
kept as the account's are, but they show as the system's, and the person's
choice about those counts for them. notifyd takes only the windowd that authd
started for that: its file and those of the processes above it are looked at
as it connects (ADR 1097). Another program of the name is a program of the
person's.

# WHAT IS KEPT

Each account keeps the last 50 notifications of a sender and 200 in all,
with 16 MiB of pictures, for 14 days, and through a restart. The system's
are kept once, and an account that is done with one of them no longer has
it while the others do. *notifications*(1) lists them.

They are in a folder of the account's that root alone enters, written at
most every 5 seconds. With *history* set to *session* nothing of a
notification is on the disk, and all go a minute after the person's last
desktop has ended; with *off* one is gone when its banner is. An account's
go with the account, and a guest's when the guest signs out. Which of the
system's an account is done with and has seen is kept in its settings, as
numbers, whatever *history* is. Nothing of a notification is written to the
log.

A file that does not read is set aside beside itself as _NAME.unread_, with
a line in the log, and the account goes on without it.

# SETTINGS

*{"ask":"settings"}* gives the account's settings and *{"ask":"set",...}*
changes one; *notifications*(1) does both and says what each is.
*{"ask":"follow-settings"}* gives them and keeps the connection open, on which
they come again each time that they change, and nothing else. A
program of the account's may, but none in a bundle's sandbox, so an app
that was turned off cannot turn itself on again.

Do not disturb is on by hand, by its schedule in the computer's time zone,
and while a window fills a screen. No banner shows meanwhile but of what is
critical, and at its end the desktop says how many came. What the person chose
until a time is over as well once the clock is set back by more than a day.

notifyd keeps who turned do not disturb on or off by hand last: *turned* in
the settings says when, whether it was on before, and which AI client asked
for it, if one did, for as long as that holds. The change
*"do-not-disturb-back"* gives back what was chosen before. The desktop names
the client, with *"do-not-disturb-for"*: that is its word, and any program of
the person's could say it, so Settings shows the name as what a program said.

The settings name 256 senders at most, with 7 KiB of names. One that the
person chose nothing about, and of which nothing is kept, makes room.

# LIMITS

notifyd serves 256 connections at a time, 64 of one account, 16 of one app
and 8 of one process, of which the last 16 are for root's. A connection has 5 seconds to
send its request and a picture, and 5 seconds to read what it is sent, or
notifyd closes it, as it does one with more than 256 KiB unread. One picture
of an account comes at a time and 8 in all; the others wait for their turn,
and a sender with several gets no second one before each other sender's first.

# FILES

_/system/live/notify/socket_
	The socket notifyd answers on.

_/system/live/notify/apps/socket_
	The one that the programs in a bundle's sandbox have in its place.

_/system/live/notify/pictures/_*uid*
	The pictures of an account that keeps nothing on the disk.

_/system/state/notifyd/_*uid*
	What an account keeps: _kept.json_, _timed.json_, _settings.json_ and
	_pictures_.

_/system/settings/spark/services/notifyd.toml_
	The service.

# EXIT STATUS

As a service, notifyd does not exit but when it is stopped, with 0; it
exits with 1 if it cannot start.

# SEE ALSO

*notify-send*(1), *notifications*(1), *consoled*(8), *desktop*(1),
*bundled*(8), *spark*(8), *dukovo-privacy*(7)
