dukovo-launchers(7) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

dukovo-launchers - launchers that an app adds to the menus while it runs

# DESCRIPTION

Some apps hold things that a person starts as apps of their own: a
browser its web apps, a remote desktop program its computers, a game
library its games. An app's manifest cannot name them, as they come while
the app is used. The Wayland protocol *dukovo_launchers_v1* is how such an
app adds a launcher for each (ADR 1408).

An added launcher is in the Super menu and its search beside the others,
with its own name and picture. It can be pinned, put on the desktop and
started at sign-in, and its windows have a button of their own on the
taskbar. The person agrees to each before it is there, and can remove each
without the app.

A program that is a bundle's may bind the protocol. This page is for
whoever writes such an app or a toolkit, and for the person who wants to
know what an app may and may not add.

# WHAT THE MANIFEST SAYS

An added launcher names no command. It starts the program that
*entries.added_launchers* of the app's manifest names, with the arguments
that stand there, one of which has _{id}_ where the launcher's ID goes:

```
"entries": {
  "added_launchers": { "program": "browser", "arguments": ["--web-app={id}"] }
}
```

The app starts as it always does, in its own sandbox and with the
permissions it has. In _bundle.toml_ the key is *[added_launchers]*
(*bundle.toml*(5)). Without it an app adds none.

# THE PROTOCOL

The protocol's file is _dukovo-launchers-v1.xml_ of the window protocols.
The program binds *dukovo_launchers_v1*, version 1, and is told what its
app has, once the window server knows it:

*listed*(id)
	The app has this launcher.

*removed*(id)
	The launcher is gone: the person removed it, or the program did. A
	program that keeps something for it alone lets go of it, and then
	says so with *let_go*. Before *ready* it is sent for each that is gone
	and that the app did not let go of, and after that as it happens.

*ready*
	Every launcher was listed.

A launcher that is neither listed nor told to be removed is one that this
computer does not know, as after the person's files moved to a new one. The
app may add it again. It should not take it for one that the person
removed.

The program has three requests:

*add*(id, name, summary, picture, side)
	Adds the launcher _id_, or changes the app's launcher of that ID.

	_id_ is one word of at most 64 lowercase letters, digits and hyphens
	that starts with a letter or a digit. _name_ is what people call it.
	_summary_ is what the app says it is, such as the address of a web
	app, and may be empty. Each is at most 1024 bytes. The menus show a
	name of 40 characters and a summary of 200; the window server leaves
	out what does not show and cuts what is longer.

	_picture_ is a memory file sealed against every change, with _side_
	times _side_ pixels of four bytes each: blue, green, red and how much
	it covers, with the colors times that. A picture has from 32 to 256
	pixels on a side. The largest that the app has is best.

*remove*(id)
	Removes the app's launcher _id_. Nobody is asked. An *add* of it that
	waits for the person is refused first.

*let_go*(id)
	The program knows that the launcher _id_ is gone, and did what it had
	to. Until then each object that the app binds is told *removed*, so
	that a program that ends before it is done hears of it again. It has
	no answer.

The window server answers the first two with one of these events:

*added*(id)
	The launcher is in the menus. It is also the answer, and nobody is
	asked, for one that is there and would stay as it is.

*removed*(id)
	It is gone, or was not there. One event may answer several requests.

*refused*(id, reason)
	Nothing changed. The reason is a number:
	*0* the person did not allow it, or the app has to wait before it
	asks again;
	*1* the program is no bundle's, or its manifest has no
	*entries.added_launchers*;
	*2* the app has 64 launchers, or eight that wait for the person, or 16
	objects beside this one, or the person's apps added 128;
	*3* the system could not do it: the program did not wait for
	*ready*, the ID is that of a launcher of the manifest, the name has
	nothing that shows, or the disk is full.
	A number of a later version means the same as *3*.

An ID that is no such word, a name or a summary that is too long and a text
that is not UTF-8 are the error *bad_text*. A picture of another size, or in
a file that is too short or not sealed, is the error *bad_picture*. Each
ends the program's connection, as a protocol error does.

# THE PERSON'S ANSWER

Each launcher is put to the person on a card of the window server's
(*windowd*(1), *CARDS*), one at a time. The card names the app that asks as
the Super menu does, with its bundle's ID where another app is called the
same, and shows the launcher's picture, name and summary as
the menus will. *Add* keeps the launcher. *Don't add*, where the keyboard
begins, refuses it, and so does a card that nobody answers for a minute. A
change of a launcher is put to the person too, with the name that it has
now.

After a card that was refused or that nobody answered, the app has to wait
before it asks for that launcher again: a minute, and twice as long each
time in a row, up to an hour. After three such cards in a row, whatever
launchers they were for, it waits as long before it asks for any. What it
asks meanwhile is *refused* with reason 0, and a *yes* ends the wait.

What the person allowed is theirs alone, and *bundled*(8) keeps it. An app
cannot hide that a launcher is its own: *App details* in the Super menu
says which app added it, and where it is called as another app is, the
menus put the name of the app that added it behind its name.

# HOW ONE IS REMOVED

*Remove it...* in the launcher's menu in the Super menu removes it, and so
does the page *Added by you* of *settings*(1). It goes out of the menus,
the taskbar and the desktop, and the app is told with *removed*. The
launchers of an app that is uninstalled go with it.

# THE WINDOWS OF A LAUNCHER

A window belongs to an added launcher of its app if its application ID
ends in a dot and the launcher's ID, such as _org.example.browser.maps_. It
has the launcher's name and picture on the taskbar. The app's other windows
stay with the app, and so does a window whose launcher is removed while it
is open.

# SEE ALSO

*manifest.json*(5), *bundle.toml*(5), *launchers*(5), *windowd*(1),
*bundled*(8), *settings*(1), *dukovo-global-shortcuts*(7)
