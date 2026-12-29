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

*actions box* *--folder* _folder_... [*--read* _folder_]... [*--internet*] [*--name* _name_] [_program_ [_argument_]...]

*actions box* _name_

*actions box list* [*--json*]

*actions box remove* _name_

*actions data* _number_

*actions page* [*log* _client_|_act_]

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
	may have run. Ctrl+C gives the call up. A picture in the answer is not
	printed.
	What you allow a script lasts until the process that ran *actions*
	ends, and a part of the script that runs apart, as in a pipe, may be
	such a process of its own. So a script of more than one call holds one
	connection of *actions mcp*; see *EXAMPLES*.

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

*page* [*log* _client_|_act_]
	For *settings*(1) alone, whose page AI assistants runs it. It prints
	what the page shows as lines of JSON, again as that changes, or all
	that the log has of one client, or has done what was pressed there,
	an object of JSON. Run by anything else it is refused.

*stop* [*on*|*off*]
	Stop every AI client, as the desktop's Stop does: each call ends, each
	card that waits closes as a refusal, copying and moving files for a
	client pauses, and nothing is taken of any client, also after a
	restart, until you say *actions stop off*. A program may stop them too,
	and only you let them go on.

*box*
	Runs _program_, or a shell, in a box, for an AI client that you do not
	want to give all of your files. See *BOXES*.

Listing, *log*, *remote*, *stop off* and taking back a refusal are yours alone:
type them at the prompt of a terminal window. Run by a script or a program,
the first four are refused, but for Settings, which shows you the first two.
*remove* then takes back only what clients of that name may do, leaves your
refusals as they are, and says the same whatever there was. *nukesh*(1) says
which lines count as typed.

# BOXES

A program that you start in a terminal has every file of yours and every
command. In a box it has the folders that you pick, at their own paths,
and beside them:

- the system and the applications, to read;
- a home folder and a */tmp* of the box's own;
- the programs of your bundles, which run inside the box, with no question
  and with nothing that the box does not have;
- the actions service, which asks you by cards as it does outside.

It has no other file of yours, none of your keys, no SSH agent, keyring or
desktop, no variable of your environment but the terminal's type, the
language and the time zone, and no *elevate*(8). It sees no process but its
own, and signals none but them. 127.0.0.1 is the box's own. It reaches the
network only with *--internet*, and then what is beyond the networks your
computer is on: not your computer, whatever listens there, and not the
printer or the drive beside it.

It has a terminal of its own, whose keys and size are those of yours. Ctrl+C
and Ctrl+Z do what they do outside, and *fg* has the box go on. What it writes
is shown in your terminal, but for what sets or reads the clipboard, has the
terminal type an answer in words, moves the window or prints. It can still
draw anything, set the title and write links: *a question in a box's terminal
is the box's*, also when it looks like one of the system's. Do not type your
password there. What it writes to a file or a pipe is not looked at.

What decides what starts is not written from a box, also where a folder that
you picked holds it: the settings of the desktop and launchers, what shells
read as they start, and git's own settings in your home. Nor is a folder put in
_~/app-data_, which an app that you install later could take for its data. Keys
are not there.
*What a program writes in your folders is run by you, if you build or start
it later*, and git runs what a repository's own settings and hooks name: look
at the changes first, as at those of anybody else.

A box is named after its first folder, or by *--name*, and *actions box*
_name_ starts it again as it was made. With the options for a box that is
there, the box is changed. A folder cannot be a link, your home folder or a
folder that holds it, one of the system's, or one in another folder of the
box. One that was moved or became a link is said as the box starts, and it
does not start. Nor does it where a folder has another name (*ln*(1)) of one of
your keys, or of a file that decides what starts: both names are said, and you
delete one of them. The same goes for a folder that a link in _~/.ssh_,
_~/.config/git_ or another such folder leads into, as where you keep your
settings in a folder of their own.

What you allow a client in a box is kept for the box, with its folders, its
program and whether it has the internet, and holds the next time it starts.
Once one of these changes you are asked again. Cards and the list call such
a client by its program and the box: *agent in the box Code*. That is so for a
box which you start by a line you type. The clients in one that a script
starts are asked about as programs of the terminal.

The box ends with its program, and whatever that left running, and so it does if
*actions box* itself is killed. *remove* takes
the box and its home folder away. Your folders stay, and what you allowed
stays in the list until you take it back.

# OPTIONS

*--folder* _folder_
	With *box*: a folder that programs in the box may change. A box has 1
	to 16 folders.

*--read* _folder_
	With *box*: a folder that programs in the box may only read.

*--internet*
	With *box*: the box reaches the internet.

*--name* _name_
	With *box*: what the box is called: up to 32 letters, digits, dots,
	dashes and underscores.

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
	With no command, with *log* or with *box list*: print lines of JSON.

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
first. *2* for a mistake in the command line. *box* exits as its program
does, and with *1* for a box that does not start.

# FILES

_~/.local/state/actions/boxes/_*name*
	A box: _box.json_ says what it was made with, and _home_ is the home
	folder of programs in it.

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

A script asks once and calls as often as it likes: it holds one connection,
as a client does, and what you allow it holds until it ends. It writes the
requests of the Model Context Protocol, each on a line, first _initialize_
and then _tools/call_, and reads an answer for each:

```
coproc actions mcp
printf '%s\\n' "$request" >&"${COPROC[1]}"
read -r answer <&"${COPROC[0]}"
```

A client works in one folder, with the internet, and again the next day:

```
actions box --folder ~/Code --internet agent
actions box Code
```

# SEE ALSO

*bundle*(1), *nukesh*(1), *desktop*(1), *actionsd*(8)
