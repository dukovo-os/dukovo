actionsd(8) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

actionsd - the service through which AI clients and scripts use a person's apps

# SYNOPSIS

*/system/commands/actionsd* _descriptors_

# DESCRIPTION

An AI client, or a script, uses the apps of a person's desktop through
actionsd, as far as that person lets it. actionsd speaks the Model Context
Protocol: a client sees the apps it was let use as tools, resources and
prompts, made from the _actions_ of their manifests (*manifest.json*(5)).
It offers three tools of its own: *apps* lists what the client may use,
*request_access* asks for an app, and *call* runs an action by name.

Each screen session has its own. *windowd*(1) starts it when a client
first connects and no actionsd runs, at most three times a minute, and it
ends with the desktop. A desktop that *desktop*(1) starts has none. Nobody
runs it by hand: its one argument is the numbers of four descriptors, with
commas between them: the socket, its store, a connection to *bundled*(8)
made for the person, and its connection to the desktop.

# THE SOCKET AND WHO MAY CONNECT

The socket is *actions-0*, beside the desktop's own. *authd*(8) binds it
and has the kernel keep who connects. actionsd takes a connection only from
*actions*(1), known by its file in the sealed image and not by its path,
run by the person whose desktop it is. At most 64 connections are open at
once, 16 of them from one process, and a connection has 10 seconds to say
what it is for. One more is told that there are too many, and closed.

A client outside the desktop's login session, such as a program of a
sign-in over SSH or of a job, is refused until the person turns such
clients on with *actions remote on*, which shows a card on the screen.

# HOW A CLIENT IS NAMED

actionsd names a client from the kernel's report of the process that ran
*actions* and of each process above it, made as the connection was made. It
never takes a client's word for who it is. A process is trusted for who
started it, never for the file it runs.

*An app*
	The first process of an app that the system launched, running a
	program that its manifest declares a client.

*A plug-in*
	Code of others' that such an app runs, each in a connection of its
	own made with *actions mcp --as-plugin*.

*The person typing*
	A line that the person typed at the prompt of *nukesh*(1) in a
	terminal that the system started, which the shell vouches for and
	the Enter in that terminal backs. An *actions* that the system's
	terminal runs itself, as the window of the actions log does, is the
	person too, for the person's own requests alone.

*One process*
	Every other client: a script, a program in a terminal, a helper of
	an app. It is shown under the app or the terminal it came from, and
	ends with its process.

A client that nothing the system started answers for, as one in *tmux*, is
refused. So is one in an app that bundled does not know, until the app is
started again.

# CARDS

The person is asked on a card that *windowd*(1) draws and only their own
input answers (*CARDS*). There are three kinds:

- whether a client may use the person's apps at all, at its first call;
- whether it may use one app, which the person picks where several match
  what it asked for;
- whether a change, or a read of the person's content, may run.

What shows or reads nothing of the person's content needs no card once the
app is granted. A change and a sensitive query are asked about, and the
person may choose not to be asked again for that action from that client.
What is destructive, what the app itself asks about, and what uses the
camera, the microphone, location, screen capture or elevation is asked
about each time. A call that carries data from the client into an app that
can send data out is asked about again once the client read from any app,
and the card names the apps it read. An ID that the app handed out carries
none, unless a client changed its item. While a command of the client's, or
of another that the same app or terminal answers for, may still change the
app's items, each of its IDs counts as carrying data. The same holds for 30
days after one that ended without the app saying what it changed.

On a managed account, the account's *ai-actions* rule (*user*(8)) says what
the first card offers: with *ask*, a manager is asked in place of the
person's yes, and with *never*, nothing is offered. A manager is asked about
the client by its name and the ID of its app, or of the app or terminal it
came from, such as _Mail (org.example.mail)_. A client from outside the
desktop has _(remote)_ in its place.

# GRANTS

A grant is one client's use of one app. An app that is a client keeps its
grants until the person takes them back, or until 90 days pass without a
call, after which it is asked for again. Every other client's grants end
with its process. What the person typing chose not to be asked again also
ends when the session locks, or after 12 hours.

An update that changes what an action is asks again for what was relaxed
for it, and one that adds a way to send data out asks again for the app.
After one that adds other actions, the next card names them. A client whose
app is to be asked for again still sees what the app offers, and none of
its documents or windows.

*actions*(1) lists what clients may do and takes any of it back, which
ends the calls of that client that are open there, and its marks on what it
changed there. A program that runs *actions remove* takes back grants alone,
and no mark ends. It is told the same whatever there was, and the log says
which program it was.

# NOES AND PAUSES

*Don't allow, and stop asking* keeps a no: against every app, against the
words the client asked with, an app, or an action. A no to a program is
kept against whoever it came from, so a new process is refused the same. A
no to a plug-in is kept by its name, and one with a new name asks again.
*actions* lists these and takes them back.

After three refusals in a row the cards of that client pause for a minute,
then for 10 minutes, then for an hour, and then until actionsd ends. A card
that nobody answered counts as a refusal, and so does one that its client or
the app takes back after it showed for three seconds. The refusals and
pauses of a program or a plug-in are also those of whoever answers for it.
What the person types, and an app that is a client itself, count for
themselves alone. One app's or terminal's clients get three first cards an
hour; this does not bind what the person types.
A client may call each app 50 times a second, and 100 times at once after
a rest; one that keeps on past that for 10 seconds is paused for a minute.

# LIMITS

A line from a client holds at most 1 MiB, and a connection has at most 64
requests open. An app has at most 256 calls at once, 64 of them from one
client; a further call waits, for five minutes at the most. An app has 45
seconds to answer a call, and 10 minutes for a command that replies or
whose call waits for its tasks. A long command that its client was told goes
on does so after the client ends too, until the person takes the app back.
At most 48 cards are out at once. A client that leaves more than 32 MiB
unread is let go.

# WHEN IT ENDS

actionsd ends when its connection to the desktop or to *bundled*(8) does. It
first writes what is not written yet, and *windowd*(1) starts it again when
a client next connects. What is kept only in memory ends with it, such as
the pauses of a client's cards.

Why it ended, when that is not the end of the desktop, and what else went
wrong is in the system's log, which *log actionsd windowd* shows (*log*(1)).

# THE LOG

actionsd writes down what clients did: each call with the person's answer
and how it ended, each read of a sensitive resource or an open document,
what was asked, refused and taken back. No record holds what a query
answered, nor a secret, and a long argument is cut to 64 characters. A
record is kept 30 days, and longer while a mark in an app points to it;
nothing else bounds the log. When the machine's clock moves by more than a
day at once, no record counts as too old by it before it has stood for ten
minutes. While a record cannot be written, as on a full
disk, a call that would change something is refused. *actions log* shows
it.

The log is a folder of one file for each day of UTC, such as
_2026-12-22.jsonl_, with one JSON object on each line: _at_, seconds since
1970; _by_, whose doing it was (_client_, _app_, _person_ or _service_);
_app_, the app it was about, if any; and _what_, whose _did_ is _call_,
_read_, _access_, _card_, _chain_, _taken-back_ or _lost_. A _call_ whose
app did not say what it changed has _said_, which is _nothing_. If the app
says it later, a second record of the call follows, in which it is _later_.

# FILES

_/system/commands/actionsd_
	The service.

_/system/state/actionsd/_*uid*/
	The person's store, in a folder that no program of theirs enters,
	which goes with the account. *authd*(8) hands it to the service as a
	descriptor.

_/system/state/actionsd/_*uid*/_grants.json_
	The grants of apps that are clients, the kept noes, the last 500
	clients a manager said yes to and whether clients from outside the
	desktop are let in. A file that does not read is kept as
	_grants.json.unread_, and everything is asked again.

_/system/state/actionsd/_*uid*/_log/_
	The log.

_/system/state/actionsd/_*uid*/_marks.json_
	The marks on what clients and others changed in the person's apps, as
	the apps told them, and what the person does not want to be asked about
	them again. It is written five seconds after a change, at once when the
	person does not want to be asked again, and when the service ends, and
	holds the last 500 marks of one app and 3000 in all; an app tells the
	rest itself. It also has the marks that ended as the person took the app
	back, until the app says so. Who left a mark is kept only for a client
	that outlasts its process. A file that does not read is kept as
	_marks.json.unread_.

_/system/resources/actions/managed_
	The commands of the system's apps that an administrator can also set,
	one a line: the app's ID, a space and the command's ID. actionsd reads
	it as it starts, and tells a client at once that someone else set such
	a command, where it needs no card.

# ENVIRONMENT

*LANGUAGE*
	The person's languages, with *:* between them, which *windowd*(1)
	sets: apps and their actions are named in them.

# SEE ALSO

*actions*(1), *log*(1), *windowd*(1), *nukesh*(1), *bundled*(8), *authd*(8),
*manifest.json*(5)
