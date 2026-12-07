open-webui-server(8) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

open-webui-server - serve Open WebUI, and make its administrator

# SYNOPSIS

*open-webui-server* *serve* [*--certificate* _name_]

*open-webui-server* *admin* [*--reset*] [*--name* _name_] [*--email* _email_] [*--data* _folder_]

# DESCRIPTION

Open WebUI is a chat page for language models, with accounts, roles and
groups, and chats, prompts and model presets kept on the server. It
chats with the models Ollama runs on this machine, at
_http://127.0.0.1:11434_. *open-webui-server* runs it as the service of
its bundle, and makes its first administrator.

It comes in the bundle *com.openwebui.open-webui* of the Dukovo catalog,
whose service, *open-webui*, runs *open-webui-server serve*. An
administrator turns the service on and makes Open WebUI's administrator:

	elevate service open-webui enable++
elevate open-webui-server admin

The page is then at _http://NAME:8080/_, NAME being the machine's name,
and asks to sign in with that email and password. Further accounts are
made in Open WebUI's admin pages, which also open sign-ups, closed until
then.

Until its administrator is made, the page answers every request with a
503 that says how to make one: Open WebUI makes whoever signs up
first its administrator, and nobody on the network should get there
before the machine's administrator.

# COMMANDS

*serve* [*--certificate* _name_]
	Serve Open WebUI, in the foreground, as the bundle's service, its log
	on its standard error. It takes the socket Spark holds for the
	service, and listens on port 8080 itself when run without one. It
	serves HTTPS when the service is given a certificate (see HTTPS).
	SIGHUP reads the certificate again; SIGTERM and SIGINT finish the
	requests in flight, for up to 10 seconds, and stop it.

*admin* [*--reset*] [*--name* _name_] [*--email* _email_] [*--data* _folder_]
	Make Open WebUI's administrator: ask for its name, its email, which it
	signs in with, and its password, twice, and have the service make the
	account. *--name* and *--email* answer their questions before they are
	asked. Open WebUI's own rules for a password hold: 72 bytes at most
	for its default hash, bcrypt, and the pattern of
	*ENABLE_PASSWORD_VALIDATION* when the service's environment turns it
	on. An empty password is taken with a warning.

	When standard input is not a terminal, its first line is the
	password, and *--email* is needed; the name is _Admin_ unless *--name*
	gives one.

	It refuses when Open WebUI has an administrator. With *--reset*, it
	sets a new password for the administrator instead, the first one
	unless *--email* names another, and signs its sessions out.

	The service makes the account, so it must be running: *admin* says so
	at once when Spark says it is not. *admin* runs as root, through
	*elevate*, and never runs Open WebUI itself, whose start works in a
	folder the service's account may change. It leaves its request in one
	file of the service's data folder,
	_/shared/services/com.openwebui.open-webui/open-webui_ unless *--data*
	names another, which must be a folder, not a link, owned by the
	account whose name it has. The service takes the request within a
	second, removes it, and carries it out through Open WebUI's own code,
	with the service's own settings, its database and its hash among
	them; its answer comes back the same way. The page opens within a
	second, without a restart.

	*admin* waits up to 120 seconds for the service to take the request,
	saying so after two, then up to 60 more for its answer. When the wait
	runs out, or Ctrl-C stops it, it removes the request, and nothing is
	changed.

# HTTPS

Spark gives a service the certificates its file names (*service.toml*(5),
CERTIFICATES). Name the machine's own, *this-machine*, or one added with
*cert add*, and restart the service:

	elevate service edit open-webui        # add: certificates = ["this-machine"]++
elevate service open-webui restart

*open-webui-server* serves HTTPS alone, with TLS 1.2 and 1.3, with the
certificate the service is given; of several, with the one *--certificate*
names in the service's arguments. It serves HTTP when the service has
none, and the passwords and chats then cross the network unencrypted. A
renewed certificate is read without a restart.

# ENVIRONMENT

*serve* runs Open WebUI with these of its settings, so that it reaches
nothing but Ollama on this machine until its administrator says
otherwise in its admin pages:

	*OLLAMA_BASE_URL*=_http://127.0.0.1:11434_++
*OFFLINE_MODE*=_true_, *ENABLE_VERSION_UPDATE_CHECK*=_false_++
*ENABLE_OPENAI_API*=_false_++
*ENABLE_COMMUNITY_SHARING*=_false_++
*ENABLE_PIP_INSTALL_FRONTMATTER_REQUIREMENTS*=_false_++
*USE_SLIM_DOCKER*=_true_, *RAG_EMBEDDING_ENGINE*=_ollama_++
*ENABLE_SIGNUP*=_false_++
*SCARF_NO_ANALYTICS*=_true_, *DO_NOT_TRACK*=_true_, *ANONYMIZED_TELEMETRY*=_false_++
*ENV*=_prod_++
*DATABASE_SQLITE_PRAGMA_SYNCHRONOUS*=_FULL_

and, over HTTPS, *WEBUI_SESSION_COOKIE_SECURE* and
*WEBUI_AUTH_COOKIE_SECURE*=_true_. The service's own *environment*
(*service.toml*(5)) may set any of Open WebUI's settings, these among
them; *DATA_DIR*, *STATIC_DIR* and *WEBUI_SECRET_KEY* are the service's, and
*DATABASE_ENABLE_SQLITE_WAL* is always _false_: SQLite's WAL needs a
shared writable mapping that Radix gives only under _/dev/shm_, so the
database keeps a rollback journal.
Most of Open WebUI's settings only seed its database at its first start;
after that, its admin pages change them.

# FILES

_/shared/services/com.openwebui.open-webui/open-webui/webui.db_
	Open WebUI's database, SQLite: accounts, chats and settings.

_/shared/services/com.openwebui.open-webui/open-webui/uploads/_
	The files people give Open WebUI.

_/shared/services/com.openwebui.open-webui/open-webui/cache/_
	Open WebUI's cache.

_/shared/services/com.openwebui.open-webui/open-webui/static/_
	The page's static files, which Open WebUI copies there at each start.

_/shared/services/com.openwebui.open-webui/open-webui/.webui_secret_key_
	The key Open WebUI signs sessions and encrypts its secrets with, made
	at the first start, mode 0600. Another key signs everyone out.

_/shared/services/com.openwebui.open-webui/open-webui/.admin-request_
	The request of *admin*, mode 0600, there until the service takes it,
	within a second while it runs. The service answers in
	_.admin-answer-ID_, ID being the request's, which *admin* reads and
	removes.

# EXIT STATUS

*admin* exits 0 when its request was carried out; 1 when it was refused,
by itself or by the service, or the service did not answer; 130 when it
was stopped, by Ctrl-C, SIGTERM or SIGHUP. *serve* exits 1 when it cannot
start, and ends by SIGTERM itself when SIGTERM stops it, as uvicorn does.
Both exit 2 for a command line they do not take.

# SEE ALSO

*ollama*(1), *service*(8), *service.toml*(5), *cert*(8)
