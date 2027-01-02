notify-send(1) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

notify-send - send a notification

# SYNOPSIS

*notify-send* [_option_...] _title_ [_body_]

*notify-send* *--withdraw* _key_

# DESCRIPTION

notify-send sends a notification to *notifyd*(8), which keeps it and passes
it to the screen: the desktop shows it as a banner, and the console on its
bottom line, after the name of the program that sent it, for 8 seconds or
the time asked for (ADRs 0212 and 1205). The options are libnotify's, so
that scripts written for Linux work, and some more.

```
notify-send -a backup 'Backup done' 'All 3 disks are copied.'
```

shows

```
 notify-send (backup): Backup done - All 3 disks are copied.
```

The title is one line; a body may have several, which the console
shows joined on its one line and *notifications*(1) shows in full.

# OPTIONS

*-u*, *--urgency* _level_
	*low*, *normal* (the default) or *critical*. A low notification is
	kept and shows no banner. A critical one stays until it is answered,
	and shows through do not disturb. It counts only from root: another
	account's is *normal*.

*-t*, *--expire-time* _ms_
	Show it this many milliseconds, rounded up to seconds, at most 60;
	0 shows it until it is answered.

*-a*, *--app-name* _name_
	The name the program goes by, shown after the name of the program
	that sent it.

*-p*, *--print-id*
	Print the notification's number.

*-r*, *--replace-id* _number_
	Take the place of the notification of this number, which notify-send
	sent for the same account.

*-k*, *--key* _key_
	A name for the notification. The next one that notify-send sends for
	the account with the same key takes its place.

*--withdraw* _key_
	Send nothing, and take back the notification with this key, shown or
	still waiting for its time.

*-A*, *--action* [_name_*=*]_text_
	A button with this text; up to 4. Wait for an answer, and print the
	_name_ of the button that was pressed, or where it has none how many
	came before it, from 0.

*--reply*[*=*_text_]
	A field to reply in, which shows _text_ while it is empty, or
	"Reply". Wait for an answer, and print what was written.

*-w*, *--wait*
	Wait until the notification is answered or gone. This goes on after
	its banner went, as it can be answered from the notification center.

*--progress* _percent_|*unknown*
	Show how far something is, from 0 to 100. With *--key*, the next one
	moves the bar without another banner.

*-I*, *--image* _file_
	Show the picture in _file_, a PNG or JPEG file of up to 1 MiB.

*--at* _time_
	Show it at _time_, *"2026-12-24 08:00"* or, for the next time that a
	clock shows it, *08:00*, in the computer's time zone. notify-send
	does not wait for it.

*--repeat* *daily*|*weekly*|*monthly*|*yearly*
	With *--at*, show it again each day, week, month or year, until it is
	withdrawn.

*--thread* _name_
	What it belongs to: those of one thread are shown together.

*--kind* _id_
	Which of the kinds of notices it is that the manifest of the app that
	runs notify-send names (*manifest.json*(5)).

*-i*, *--icon* _icon_, *-c*, *--category* _type_, *-h*, *--hint* _hint_, *-e*, *--transient*
	Taken and ignored.

# EXAMPLES

```
answer=$(notify-send -A now='Restart now' -A 'Later' 'An update is ready')
notify-send -k copy --progress 40 'Copying'
notify-send -k tea --at 16:00 --repeat daily 'Tea'
notify-send --withdraw tea
```

# EXIT STATUS

0 when notifyd took the notification, whatever was answered; 1 when it
refused it, as for a flood of more than 10 in 10 seconds, when notifyd is
not running or ends while notify-send waits, or for a mistake in the
command line.

# SEE ALSO

*notifications*(1), *notifyd*(8), *consoled*(8)
