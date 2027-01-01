key-server(8) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

key-server - let other computers open their encrypted disks by themselves

# SYNOPSIS

*key-server* [*status* [*--json*]]

*key-server* *on* [*--port* _N_]

*key-server* *off*

*key-server* *rotate*

*key-server* *forget* _thumbprint_

*key-server* *forget* *--unused*

# DESCRIPTION

A computer with an encrypted disk that was set up with a key server
(*encrypt*(8)) starts without anyone typing its passphrase, as long as
the server answers. Taken away from the network, or while the server is
off, it asks for the passphrase as before. The passphrase and the
recovery key always work.

The protocol is that of Tang, so Linux computers with Clevis can use
this server, and a computer that runs Dukovo can use a Tang server.
What a computer sends is blinded: the server never learns the disk's
key, and holds nothing about its clients.

The server is off until *key-server on* (or the feature _key-server_ of
*feature*(8)) turns it on. It runs as the *key-server* service and
listens on port 7500, over plain HTTP, which is enough because nothing
it is told or answers is a secret. It answers 32 connections at once,
four from one address, and gives each 10 seconds.

# COMMANDS

*status*
	Show whether it runs, the addresses to give another computer, and
	the keys, each by its thumbprint. Compare the thumbprint with what
	the other computer shows when it is set up. An administrator also
	sees since when each key exists, when a computer last asked for it
	and how often today. Old keys that still answer are listed apart.

*on* [*--port* _N_]
	Start the server now and at each start, on port _N_ if given.

*off*
	Stop the server and do not start it again. Computers that use it ask
	for their passphrase at their next start.

*rotate*
	Make new keys. New computers use them; the old keys still answer, so
	that a computer set up with them goes on starting. Dukovo computers
	move to the new keys by themselves, while they run.

*forget* _thumbprint_
	Remove an old key. A computer that still uses it asks for its
	passphrase. The key in use cannot be removed. Write *--* before a
	thumbprint that begins with a dash.

*forget* *--unused*
	Remove every old key that no computer has asked for since it was
	replaced. A computer that has been off all that time asks for its
	passphrase once.

Every command but *status* needs an administrator.

# OPTIONS

*--json*
	Print the status as one JSON document with the members _on_,
	_running_, _port_, _addresses_, _complete_ (whether every key and its
	times are listed, which only an administrator sees) and _keys_, each
	with _thumbprint_, _in_use_, _since_, _last_used_ and _asked_today_.

# FILES

_/system/state/key-server_
	The keys, one file each, readable by root alone, in Tang's own form:
	_THUMBPRINT.jwk_, and _.THUMBPRINT.jwk_ for an old one. The folder of
	a Tang server moves here by a copy. _uses_ holds when each key was
	last asked for, and is written at most once a minute.

_/system/settings/spark/services/key-server.toml_
	The service, with its port.

# SECURITY

The server's keys are what opens the disks of its clients. They are not
sealed by the TPM: encrypt the server's own disk (*encrypt*(8)) with a
passphrase or the TPM, so that a stolen server gives nothing away.

A key server does not protect against somebody who takes a computer and
also reaches the server, for example by sitting on the same network.

Each answer is a line in the log: _key-server: gave 10.0.0.7 its answer
for the key THUMBPRINT_, at most one a second for an address.

# SEE ALSO

*encrypt*(8), *feature*(8), *firewall*(8), *service*(8)
