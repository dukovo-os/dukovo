notifyd(8) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

notifyd - pass notifications to the screen

# SYNOPSIS

*notifyd*

# DESCRIPTION

notifyd takes notifications from programs and passes them to the
programs that show them: *consoled*(8) shows each on the bottom line of
the screen (ADR 0212), and a desktop as a banner (*desktop*(1), ADR
0845). Spark runs it as the *notifyd* service, before consoled.

A program sends a notification with *notify-send*(1), or by writing a
request, a line of JSON, to notifyd's socket,
_/system/live/notify/socket_:

```
{"ask":"send","title":"Backup done","body":"All 3 disks are copied.",
 "urgency":"normal","seconds":8,"app":"backup"}
```

(one line). Only *title* is needed. *urgency* is *low*, *normal* (the
default) or *critical*; *seconds* how long to show it, 8 by default, at
most 60, and 0 for until a key is pressed, which a critical one always
is; *app* a name the program goes by. notifyd answers with the
notification's number, *{"id":7}*, or why it refused it,
*{"error":"..."}*, and closes the connection.

notifyd puts on each notification the number of the process that sent
it, that process's name and the account it acted for when it connected,
as the kernel gives them, whatever the request says: a name in *app* is
shown after the program's own, as *notify-send (backup)*, never alone.
It cuts a title to 120 characters
and a body to 1000, shows a tab as a space and any other control
character as *?*, and keeps no newline in a title.

A request from root may also name, in *to*, the accounts by number that
alone are shown the notification, besides root: *{"to":[1002,1000]}*.
notifyd sends it to no one else, neither at once nor in a list, puts the
reader's own number on it as its account, so that a desktop shows it, and
tells no reader but root who else has it. *authd*(8) addresses so what
tells that an account is managed (ADR 1110) and that one ends, and a
root shell what tells that a long command ended.

A process may send 10 notifications in any 10 seconds; notifyd refuses
more, and logs once that it does.

notifyd keeps the last 64 notifications in memory and nowhere else:
nothing of a notification goes to the disk or to the log, and they are
gone when notifyd stops. *notifications*(1) lists them. The request

```
{"ask":"list","count":5,"follow":true}
```

answers with the newest 5 kept (all without *count*), a line of JSON
each, and with *follow* goes on sending each new one as it comes:

```
{"id":7,"time":"2026-10-30T23:40:01.123456Z","process":57,
 "name":"notify-send","user":1000,"app":"backup","urgency":"normal",
 "title":"Backup done","body":"All 3 disks are copied.","seconds":8}
```

*user* is the number of the account the sender acted for, 0 for the
system's own programs; it is left out if the kernel did not say. With
*"timed":true* the sender said how long the notification shows, and
*seconds* is its own; without it *seconds* is notifyd's 8, and a
program that shows notifications may use a time of its own, as the
desktop does. A critical one is never timed.

A connection has 5 seconds to send its request, and a follower 5
seconds to read what it is sent, or notifyd closes it.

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

A program in a bundle's sandbox (*bundle*(1)) sends notifications and
reads none. What it finds at _/system/live/notify_ is the folder
_/system/live/notify/apps_, whose socket takes *send* and refuses *list*.
What a bundle's program that root runs sends is not the system's: it goes
to root alone.

# FILES

_/system/live/notify/socket_
	The socket notifyd answers on.

_/system/live/notify/apps/socket_
	The one that the programs in a bundle's sandbox have in its place,
	to send alone.

_/system/settings/spark/services/notifyd.toml_
	The service.

# EXIT STATUS

As a service, notifyd does not exit but when it is stopped, with 0; it
exits with 1 if it cannot start.

# SEE ALSO

*notify-send*(1), *notifications*(1), *consoled*(8), *desktop*(1),
*spark*(8), *dukovo-privacy*(7)
