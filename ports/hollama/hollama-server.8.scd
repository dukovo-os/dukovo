hollama-server(8) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

hollama-server - serve Hollama's chat page for Ollama, behind a password

# SYNOPSIS

*hollama-server* *serve*

*hollama-server* *password* [*--data* _folder_]

# DESCRIPTION

Hollama is a chat page for the language models Ollama runs. It runs in
the browser and keeps its chats there, in the browser's own storage,
which its settings export and import. *hollama-server* serves the page
on port 4173 and passes the page's requests for Ollama, under
_/ollama/_, on to Ollama's API, so that a browser anywhere on the
network chats with the models of this machine while Ollama answers on
the machine alone.

It comes in the bundle *io.github.fmaclen.hollama* of the Dukovo
catalog, whose service, *hollama*, runs *hollama-server serve*. An
administrator sets the password and turns the service on:

	elevate hollama-server password++
elevate service hollama enable

The page is then at _http://NAME:4173/_, NAME being the machine's name,
and asks for the password; any user name will do. Its settings show the
machine's Ollama, at the page's own address and _/ollama_, which
*Verify* turns on.

# COMMANDS

*serve*
	Serve the page, in the foreground, as the bundle's service. It takes
	the socket Spark holds for the service, and listens on port 4173
	itself when run without one. SIGHUP reads its certificate again;
	SIGTERM and SIGINT finish the requests in flight, for up to 10
	seconds, and stop it.

*password* [*--data* _folder_]
	Ask for a new password twice, of 8 characters or more, and write its
	hash to _conf/password_ in the service's data folder,
	_/shared/services/io.github.fmaclen.hollama/hollama_ unless
	*--data* names another, as a file of the folder's owner. The page
	asks for the new password from then on; the service need not be
	restarted.

# THE PASSWORD

The page and _/ollama/_ answer nothing without the password: until one
is set, every request is answered with a 503 that says how to set it,
and a request without it, or with a wrong one, with a 401, after which
the browser asks for it. The hash is PBKDF2 with SHA-256 at 600,000
rounds. An address that gives 10 wrong passwords within a minute is
answered with a 429 for a minute.

Over HTTP the password crosses the network as readable as the chats do;
give the service a certificate, and the page is served over HTTPS alone.

# HTTPS

Spark gives a service the certificates its file names (*service.toml*(5),
CERTIFICATES). Name the machine's own, *this-machine*, or one added
with *cert add*, and restart the service:

	elevate service edit hollama        # add: certificates = ["this-machine"]++
elevate service hollama restart

*hollama-server* serves HTTPS with the certificate *certificate* names in
its settings, *this-machine* unless changed, when Spark gave it one, and
HTTP when not. A renewed certificate is read without a restart.

# FILES

_/shared/services/io.github.fmaclen.hollama/hollama/conf/hollama.conf_
	Its settings, a line each of _name_ = _value_:

	*ollama*
		Ollama's API, as _address_:_port_: _127.0.0.1:11434_, Ollama on
		this machine, unless changed.

	*certificate*
		The name of the certificate to serve HTTPS with:
		_this-machine_ unless changed.

	An update of the bundle leaves a changed file as it is and writes
	the bundle's own beside it as _hollama.conf.default_.

_/shared/services/io.github.fmaclen.hollama/hollama/conf/password_
	The password's hash.

# EXAMPLES

A coding tool that speaks Ollama's API and can send a password reaches
Ollama through the page's server, with the password, while Ollama
answers on the machine alone:

	curl -u any:PASSWORD https://server.local:4173/ollama/api/tags

# SEE ALSO

*ollama*(1), *service*(8), *service.toml*(5), *cert*(8)
