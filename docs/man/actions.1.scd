actions(1) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

actions - use your apps from AI clients and scripts, and see and take back what they may do

# SYNOPSIS

*actions* [*--json*]

*actions mcp* [*--as-plugin* _name_]

*actions call* [*--text*] _tool_ [_json_]

*actions remove* _client_ [_app_]

*actions log* [*--since* _day_] [*--app* _id_] [*--client* _name_] [*--json*] [*--wait*]

*actions remote* [*on*|*off*]

*actions stop* [*on*|*off*]

*actions data* _number_

# DESCRIPTION

AI clients and scripts use the apps of your desktop through the actions
service, as far as you let them: a card on the screen asks you before a
client may use an app, and again before a change it asks for. *actions*
is the only program the service takes a connection from. The service
knows who runs it from the system, never from what the program says of
itself. The same card asks before a program of yours reaches what an app
keeps, which *bundle data* is for (*bundle*(1)).

It connects to the socket *actions-0* beside the one *WAYLAND_DISPLAY*
names. Where that variable is not set, as over SSH, it asks your newest
desktop session at the screen. Clients from outside the desktop are
refused until you turn them on. With no desktop there is nobody to ask:
the web console has its own server for AI clients (*admin mcp*).

The first argument chooses what *actions* does. With none it lists what
each client may do, and what you refused for good.

*mcp*
	Serves the Model Context Protocol on standard input and output, for a
	client that starts its servers as programs. Bytes pass unread both
	ways until either side ends. With *--as-plugin*, the connection is
	that of a plug-in of the app which starts it, shown by _name_, with
	grants of its own.

*call* _tool_ [_json_]
	Calls one tool once, with the arguments in the JSON object _json_,
	and prints its value as a line of JSON, or its text where it has no
	value. A call is never made again when its answer is lost, since it
	may have run. Ctrl+C gives the call up.

*remove* _client_ [_app_]
	Takes back what _client_ may do, in _app_ or in every app, and what
	you refused it for good there. The client and the app are named as
	the list shows them.

*log*
	Shows what clients did in the last 30 days, the oldest first, and
	longer what a change that is still marked in an app points to.
	*Open the actions log* in the desktop's status area opens a terminal
	window that shows it.

*remote* [*on*|*off*]
	Says whether clients from outside the desktop are let in, or changes
	it. Turning it on shows a card on the screen.

*data* _number_
	For *bundle*(1) alone, which runs this when a command of *bundle
	data*, or an app whose arguments reach its data, waits for your yes.
	_number_ is the run's. The card says what *bundled*(8) knows of the
	run, and the yes goes to *bundled*. It exits with 0 once you allowed
	it, and says why not otherwise. Run by anything else it is refused.

*stop* [*on*|*off*]
	Stop every AI client, as the desktop's Stop does: each call ends, each
	card that waits closes as a refusal, copying and moving files for a
	client pauses, and nothing is taken of any client, also after a
	restart, until you say *actions stop off*. A program may stop them too,
	and only you let them go on.

Listing, *log*, *remote*, *stop off* and taking back a refusal are yours alone: type
them at the prompt of a terminal window. Run by a script or a program,
the first four are refused. *remove* then takes back only what clients of
that name may do, leaves your refusals as they are, and says the same
whatever there was. *nukesh*(1) says which lines count as typed.

# OPTIONS

*--as-plugin* _name_
	With *mcp*: the plug-in's name, of at most 256 bytes.

*--text*
	With *call*: print the answer's text, not its value.

*--since* _day_
	With *log*: only from the start of _day_, written as 2026-12-31.

*--app* _id_
	With *log*: only the records of this app.

*--client* _name_
	With *log*: only the records of this client.

*--json*
	With no command or with *log*: print lines of JSON.

*--wait*
	With *log*: after the log, or after why it cannot be shown, wait for
	a key, so that a window which closes with the command can be read.

*--help*
	Show how the command is used.

*--version*
	Show the version.

# EXIT STATUS

*0* on success. *1* when a call fails, when the service refuses a request
or cannot be reached, and when it closes the connection of *actions mcp*
first. *2* for a mistake in the command line.

# ENVIRONMENT

*WAYLAND_DISPLAY*
	The desktop to ask: the path of its socket, or its name in
	*XDG_RUNTIME_DIR*.

# EXAMPLES

A client's configuration names the command and its argument:

```
actions mcp
```

A script makes a note, if you allow it:

```
actions call notes_note_new '{}'
```

# SEE ALSO

*bundle*(1), *nukesh*(1), *desktop*(1), *actionsd*(8)
