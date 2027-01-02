manifest.json(5) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

manifest.json - what a bundle is, what it runs and what it asks for

# SYNOPSIS

_folder/manifest.json_, at the top of a bundle's folder and of the
_.dkv_ file made from it

# DESCRIPTION

A bundle is an app, a command-line tool or a service, with everything it
needs, in one folder or one _.dkv_ file. Its _manifest.json_ says what
it is, which programs it holds, the commands and services it adds, the
permissions it asks for and the data it keeps (ADR 0221). Dukovo reads
nothing else to install it, show it, or decide what it may do.

The file is JSON (RFC 8259), without comments, read strictly by the same
code that installs bundles, so *bundle check* says what installing will
say (*bundle*(1)):

- A field this version does not know is an error, so a misspelt one is
  never silently ignored. The exceptions are fields whose names start
  with *x-*, which are a vendor's own and which Dukovo reads past, such
  as *x-com.example.build*, and *$schema*, which editors read.
- Each error names its line and says what is wrong in plain words:

```
nginx/manifest.json:12: program nginx has no path for aarch64
```

- A field written twice is an error.

*bundle new* _id_ writes a manifest to start from, and *bundle schema*
prints its JSON Schema, for an editor that checks as you type.

# VERSIONS

*manifest_version* = _1_ | _2_
	The version of this format the manifest is written for; every
	manifest has it. Version 1 is a preview until Dukovo 1.0.0, when it
	freezes; after that a version only adds fields and never changes
	what one means, and a later Dukovo reads every earlier version. A
	manifest for a version newer than this Dukovo reads is refused,
	with a message to update Dukovo.

Version 2 adds *runtime* (ADR 0625), *actions*, *short_name* and
*arguments_reach_data* (ADR 1044), *entries* (ADR 1203), and *terminal*
(ADR 1242); a version 1
manifest is a version 2 manifest without them, and one that has any of
them is refused.
*bundle upgrade-manifest* changes a version 1 manifest's number to 2 and
nothing else.

The names of what later versions bring are reserved, and a manifest
that uses one is refused: *display*, what its windows ask of the desktop
(with a later release; to show windows at all is the permission *display*,
below), and *plugins* (1.10).

# FIELDS

*id* = _"reverse.dns.name"_
	The bundle's ID: a domain its publisher holds, reversed, and the
	bundle's own name, lowercase, such as *"org.nginx.nginx"*. At
	least two parts of letters, digits and *-*. Installing ties it to
	the key that signs the bundle. Its last part, without the line,
	names the bundle's folders (*bundled*(8), FOLDER NAMES): _notes_
	for _org.example.notes_. Required.

*short_name* = _"name"_
	What the names of its actions start with for AI clients (see
	*ACTIONS*): 1 to 32 lowercase letters and digits, and nothing else,
	such as *"notes"*. Unless given it is the last part of the ID, so a
	bundle with actions whose ID ends in anything else, as
	_org.example.photo-album_ does, needs it. From manifest version 2.

*name* = _"text"_
	What people call it: one line, at most 200 characters. Required.

*summary* = _"text"_
	What it is, in one line. Required.

*description* = _"text"_
	More about it, in paragraphs, at most 4000 characters.

*version* = _"version"_
	Its version: numbers between dots, one to four of them, as
	semantic versioning writes them, such as *"1.27.3"* or *"17.2"*,
	with a pre-release after *-* (*"2.0.0-beta.1"*) and metadata after
	*+*. It may end in a build number, *\_N* with N from 2 to 9999,
	written last: *"15.2.0\_2"*, *"19.0-rc.2\_2"*, *"1.0.0+meta\_3"*.
	Build 1 is the plain version, with no *\_1*; *\_0*, *\_1*, *\_01*,
	*\_10000*, a bare *\_*, *\_\_2* and *\_2\_3* are refused. Neither a
	pre-release nor metadata may hold *\_*, so the last *\_* splits a
	version without doubt. Versions order as semantic versioning
	orders them (numbers, a missing one counting 0; a pre-release
	before its release; metadata ignored) and then by build, a missing
	build counting 1: *15.2.0* < *15.2.0\_2* < *15.2.0\_10* <
	*15.2.1-rc.1*, and *19.0-rc.2\_2* < *19.0*. A catalog gives a
	rebuild of a version its build number (*ob*(1), *catalog sign*); a
	feed's publisher may write one by hand. Required.

*line* = _"line"_
	The major version line its version is of, such as *"22"* or
	*"3.13"*: one to three numbers between dots, which its version
	starts with. A bundle with a line is a bundle of its own,
	_id_*@*_line_, beside the ID's other lines: it updates within its
	line, and a newer line never replaces it (ADR 0387). Not with
	*services*, for now.

*line_files* = [ _"file"_, ... ]
	The files a project keeps that say which line it wants, such as
	*[".nvmrc", ".node-version"]*: at most 8 names, without a */*. When
	several lines of the ID add a command, the nearest of these from the
	working folder up chooses the line that runs it (*bundle*(1), LINES).
	Needs *line*.

*add_ons* = { *variables* = [ _"NAME"_, ... ], *commands* = _"folder"_ }
	Where the line's package manager installs what each person adds,
	as *npm install -g* does (*bundle*(1), ADD-ONS): a folder of
	theirs for the line, _~/applications/add-ons/NAME@LINE_, which each
	command of the line that runs with your access finds in the
	environment variables *variables* names, such as
	*["NPM_CONFIG_PREFIX"]*: 1 to 4 names of capitals, digits and
	underscores, none the system sets, such as *PATH*, *HOME* and those
	that start with *LD_* or *LC_*.
	*commands* is the folder in it where the package manager puts
	commands, such as *"bin"*: one to three names between */*. Needs
	*line*, and a command that runs with your access.

*publisher* = { *name* = _"text"_, *url* = _"https://..."_ }
	Who publishes it, and their web site. The key comes from the
	signature, never from the manifest. *name* is required.

*license* = _"expression"_
	Its license, as an SPDX expression (https://spdx.org/licenses/):
	identifiers joined by *AND* and *OR*, an exception after *WITH*,
	and parentheses, such as *"MIT OR Apache-2.0"*, or
	*"LicenseRef-Proprietary"* for terms of the publisher's own.
	Required.

*source* = _"https://..."_
	Where the exact source of this version is. A bundle under a GNU
	license (GPL, LGPL or AGPL) must have it, which those licenses ask.

*homepage* = _"https://..."_
	Its web site.

*support* = _"bugs@example.org"_ | _"https://..."_
	Where its publisher takes problem reports: an email address or a
	web address. The sheet shows it.

*icon* = _"path"_
	Its icon: an SVG or PNG file in the bundle, such as
	*"resources/app.svg"*. A PNG needs Dukovo 1.1 or later.

*requires_os* = _"version"_
	The first Dukovo release it runs on, such as *"1.0"* or
	*"1.4.1"*. Required.

*architectures* = [_"name"_, ...]
	The architectures it carries programs for, each once: *"x86_64"*;
	later *"wasm"* (Dukovo 1.9), *"aarch64"* (1.16) and *"riscv64"*
	(1.17). One bundle may carry several. Required.

*runtime* = _"native"_ | _"linux"_
	What its programs are written for, from manifest version 2:
	*"native"*, Dukovo, the default; or *"linux"*, x86-64 Linux. A
	native bundle's programs are Dukovo's, carrying Dukovo's note or
	naming its dynamic linker, or scripts, which *bundle check*, *bundle
	sign* and *bundle install* read the headers of (ADR 1062). A
	Linux bundle's programs are Linux programs or scripts, read the same
	way, and they run on the
	Linux base (*org.dukovo.linux-base*) in a Linux view of their own,
	with linuxd beside them, as *linux run* starts a program (linux(1)):
	its folder is attached read-only, a program in its sandbox gets its
	data folder as its home and what its permissions give, and a
	command that runs with your access gets all of your files and the
	folder it was started in. A Linux bundle has no services yet, and
	may not ask for *devices.serial* or *keyring.shared* (ADR 0625).

*programs* = { _"name"_: { *path* = {...}, *permissions* = [...] } }
	Its programs, by name. A bundle of files alone, such as fonts or
	wallpapers, has none (*{}*) and needs Dukovo 1.1 or later; one with
	*commands*, *services* or *actions* has at least one. *path* gives the file for
	each architecture, as a path in the bundle such as *"bin/nginx"*:
	one for each of *architectures*, and no other. *permissions*, if
	given, narrows the program to some of the bundle's permissions,
	each one the bundle asks for. Required.

*commands* = [ { *name*, *program*, *runs_with* } ]
	The commands it adds to the terminal: the name people type, the
	program it runs, and *runs_with*, either *"sandbox"*, with what the
	bundle's permissions give, or *"your-access"*, with everything the
	shell that starts it holds, as a program of the system's does. Each
	name once, and none of _/system/commands_: *bundled*(8) links each
	where the shell's *PATH* finds it, and *bundle run* runs it. The
	program gets the command's name as its first argument (_argv[0]_),
	so one program may be several commands, as _valkey-server_ is
	_valkey-check-rdb_ too.

*terminal* = _true_ | _false_
	Whether an app with windows works in a terminal too, where there is
	no desktop; _false_ unless given. It needs a command that runs in
	the sandbox, by which a terminal finds the app, and *bundle
	install* says that the app works without its window where it shows
	an optional *display*. From manifest version 2.

*services* = [ {...} ]
	The services it runs, each with the settings of a service file
	(*service.toml*(5)), its program by name:

	*name*
		Its name, which *service*(8) takes, written as a service
		file's name is. Required, and each once.

	*program*
		The program it runs, one of *programs*. Required.

	*arguments* = [_"word"_, ...]
		Its arguments, after the program's name.

	*environment* = { _"NAME"_: _"value"_ }
		More of its environment.

	*account* = _"name"_
		The account it runs as, its own, made when it is installed;
		the service's name unless given, which must then be one an
		account may have: lowercase letters, digits, *\_*, *-* and *.*.
		Its data folder and home is _/shared/services/ID/name_
		(*bundled*(8)).

	*restart* = *"always"* | *"on-failure"* | *"never"*
		When it is started again after it ends; *"always"* unless
		given.

	*limits* = { *cpu_weight*, *memory*, *oom*, *open_files* }
		What it may use: a service file's limits, and *open_files*,
		how many files each of its processes may have open, 1 to
		1048576 (Linux's *fs.nr_open*), 1024 unless given.

	*secrets* = [_"name"_, ...]
		The names of the secrets it gets as read-only files, as a
		service file's.

	*start* = *"when-enabled"* | *"at-boot"* | *"on-connection"*
		When it starts: once an administrator enables it (the
		default), at boot once it is installed, or at the first
		connection to one of its *sockets*, which Spark holds until
		then (ADR 0477). *"on-connection"* needs at least one socket in
		*sockets*, and a service that it starts is put back to waiting
		when it is stopped by request.

	*sockets* = [ { *port* | *path*, *address*, *udp*, *name*, *backlog*, *non-blocking* } ]
		The sockets Spark makes and holds for it, at most 16, with the
		keys and checks of a service file's *[[sockets]]*
		(*service.toml*(5)), and passed to it as *sd_listen_fds*(3)
		passes them. A *port* must be one of the *ports* of the
		*network.listen* permission, which the bundle then asks for;
		a *path* is a name in the service's own live folder, where the
		sockets it provides go. A socket in *provides* is one of these
		*path* sockets. A restart and an update keep them open, so
		connections wait for the new version and none is refused
		(*bundled*(8)).

	*stop* = { *signal*, *timeout* }
		How Spark stops it, as a service file's *[stop]* (ADR 0477):
		the signal, *"SIGTERM"* unless given, and the seconds before
		Spark ends what is left of it, from 1 to 3600, 5 unless given.
		*nginx*'s is *{ "signal": "SIGQUIT", "timeout": 30 }*.
		*bundled*(8) waits for a stop as long as the longest *timeout*
		of the services it stops, and 10 seconds more.

	*backup* = { *before*, *after*, *time_limit* }
		What it runs around the snapshots of *backup*(8), as a service
		file's *[backup]*: *before* and *after* are each { *program*,
		*arguments* }, with *program* one of *programs*, and
		*time_limit* is from 1 to 3600 seconds, 300 unless given.

	*needs* = [_"interface/1"_, ...]
		The interfaces that must be up before it starts.

	*requires*, *wants*, *after* = [_"service"_, ...]
		The services it requires, wants and starts after, as a service
		file's (*service.toml*(5), ADR 0470): each one of the bundle's
		own services or one of the system's, such as *netd*; any other
		is refused at install.

	*give_up_after* = _number_
		The failed starts in a row after which Spark gives up on it, 0
		to 1000; never unless given.

	*ready* = { *when*, *port*, *path*, *timeout* }
		When it is ready, as a service file's *[ready]*: *when* is
		*"started"* (the default), *"listening"*, *"socket"*,
		*"healthy"* or *"ended"*; *port*, for *"listening"*, one of
		the ports it asks for; *path*, for *"socket"*, which needs it,
		the socket's name in its *RUNTIME_DIRECTORY*; and *timeout* the
		seconds it has, 90 unless given.

	*health* = { *socket* = _"name"_, *command* = {...} }
		How to tell it works, with one or both:

		*socket*, a socket the service makes itself in its
		*RUNTIME_DIRECTORY*, which answers once it works; after an
		update, a new version that does not answer on it within 60
		seconds goes back to the version before, with its data
		(*bundled*(8), ADR 0386). Not one of its *sockets*: Spark holds
		those and takes connections before the service runs, so they
		tell nothing.

		*command* = { *program*, *arguments*, *every*, *timeout*,
		*failures* }, a check Spark runs while it runs, as a service
		file's *[health]*: *program* is one of *programs*, and the
		others are *health.every*, *health.timeout* and
		*health.failures*, with their defaults. Without a *socket*, the
		command is what an update is checked by: the new version must
		be running, with its last check passed, within 60 seconds, as
		Spark reports it, or it goes back as above (ADR 0522); a service
		of *start* *"on-connection"* that waits for its first
		connection passes. With a *socket*, the socket is the check.

	*timer* = { *at*, *every*, *after_boot*, *spread*, *catch_up*,
	*time_zone* }
		Start the service at set times, as a service file's *[timer]*
		does (*service.toml*(5), ADR 0478): *at* is a list of times,
		such as *"daily"* or *"30 3 \* \* \*"*; *every* a duration such as
		*"6h"*; and the others are *timer.after_boot*, *timer.spread*,
		*timer.catch_up* and *timer.time_zone*, with their defaults. It
		needs *at* or *every*. *timerd*(8) starts the service when
		it is enabled.

	*logs* = { *files*, *turn_over*, *keep*, *compress*, *reopen* }
		The log files the service writes itself, which *logturn*(8)
		turns over, as a service file's *[logs]* (ADR 0478): *files*
		are patterns in its data folder, such as *["logs/\*.log"]*;
		*reopen* is the signal that has it open them again, such as
		*"SIGUSR1"*, or *"restart"* or *"none"*.

	A service that uses any of *requires*, *wants*, *after*,
	*give_up_after*, *ready*, *health.command* or *stop* needs Dukovo 1.0 or
	later, so its *requires_os* is *"1.0"* or later, as *ob ports*
	writes it for the catalog's; *bundled*(8) writes its service file
	as *service_version = 2*.

*permissions* = { _"name"_: { *need*, *why*, ... } }
	The permissions it asks for, by the names of the list below, each
	once. *need* is *"required"*, when the bundle does not work without
	it and is not installed without it, or *"optional"*, when it works
	with less. *why* is one line in its own words, shown under the
	system's, which an app cannot reword; *bundle check* notes each
	permission without one. A permission that takes more takes it here:

	*folders* = { _"name"_: *"read"* | *"read-write"* }
		For *files.folder*, your folders by name; for *files.shared*,
		folders of _/shared_ by name.

	*ports* = [_port_ | _"first-last"_, ...]
		For *network.listen*: ports and ranges of ports, not
		overlapping, such as *[80, 443]*.

	*apps* = [_"id"_, ...]
		For *files.app-data*: the IDs of the other bundles.

*data* = { *settings*, *data*, *cache*, *skip_in_backup* }
	Which of its folders it keeps, each *true* or *false*: settings and
	data, which backups keep, and a cache, which is never backed up or
	snapshotted.

	*skip_in_backup*, from manifest version 2, lists at most 32 folders
	below the data folder that can be made again, such as _"index"_ or
	_"made/thumbnails"_, so that backups leave them out. Each is a
	relative path without _.._, and never the data folder itself. No
	backup reads it yet.

*arguments_reach_data* = *true* | *false*
	Whether the arguments one of its programs is run with can make it run
	code, or show or change what is in the bundle's data folder, as an
	interpreter's or an export command's can; *false* unless given. From
	manifest version 2.

	Any program of a person's may run a bundle's command, so with *true* a
	program that runs one with arguments has the person asked on a card,
	which shows the arguments (*bundle*(1), APPS' DATA). The yes holds for
	that program and this bundle until the program ends. The desktop's
	launcher, a line the person typed at *nukesh*(1)'s prompt, and root need
	no card. It is for apps that run in a sandbox: a command that runs with
	the person's own access is given no data folder.

	The card is for arguments and nothing else. A bundle whose program
	shows what it keeps, or runs code, without an argument, at what it reads
	on its standard input, does so for every program of the person's,
	whatever this says.

	The review of a catalog checks, for each program that runs in the
	sandbox:

	. that no argument of a bundle without *true* has it print, copy out,
	  bring in, change or delete what it keeps, or takes such a file by its
	  path;
	. that none has it run code: a script, an expression, an add-on or a
	  setting that names a program, or a port or socket that another program
	  steers it by;
	. that a file or an address it is given to open, as the desktop does,
	  shows in its window and gives the program that ran it nothing back;
	. that with no arguments, and with anything on its standard input, it
	  does none of this, as no card is shown for that. A bundle that does
	  is changed before it is listed.

	*true* costs the person a card and nothing else, so one in doubt says
	*true*.

*provides* = [ { *socket* | *interface*, *to* } ]
	The sockets and interfaces it offers, each a socket by name or an
	interface by name and major version (*"org.example.sync/1"*), one
	of the two, and *to*, who may connect: *"approved"*, the programs an
	administrator or you approve; *"anyone"*; *"publisher"*, the
	publisher's other bundles; or *"system"*, the system's own programs.
	A socket is the *name* of a *path* socket in the *sockets* of one of
	its services. Spark makes it in that service's live folder, owned by
	root: with mode 0666 for *"anyone"*, 0600 for *"system"*, and, for
	*"publisher"* and *"approved"*, 0660 with a group of its own,
	_ACCOUNT-socket_, which *bundled*(8) has *authd*(8) make as it
	installs the bundle and which goes with the account (ADR 0477).
	bundled writes this into the service file as *to* and *group* of the
	socket (*service.toml*(5)); a bundle's own *sockets* do not say it.
	The service's live folder is open to look in, 0755.

*uses* = [ { *interface* | *socket*, *need* } ]
	The interfaces of other bundles and of the system it talks to, such
	as *"dukovo.certificates/1"*, or a socket another bundle offers, as
	its ID and the socket's name, such as *"org.php.php-fpm/fpm"*; each
	*"required"* or *"optional"*. *bundled*(8) grants a socket as it
	installs the bundle when *to* allows: *"anyone"* at once;
	*"publisher"* when both bundles have the same publisher;
	*"approved"* when the person who installs the bundle approves it,
	which the install's sheet asks and *--yes* answers; *"system"*
	never, to a bundle. A required socket that is not given stops the
	install, and an optional one is left out, which the install says. A bundle that was granted it has the
	socket in the view of its services and the socket's group, which
	its service file's *groups* names. Without the grant it has
	neither, and the mode refuses the socket if it reached it another
	way. A person's own programs do not reach a socket offered to the
	approved.

*actions* = { *description*, *kinds*, *client*, *sends_out*, *ids*, *list*, *skills* }
	What it offers AI clients, and which of its programs are clients
	themselves (see *ACTIONS*). From manifest version 2.

*update* = { *feed* = _"https://..."_, *key* = _"minisign key"_ }
	Its own update feed, for a bundle outside a catalog (ADR 0390): the
	address of a small TUF repository, with _metadata/_ and _targets/_
	under it, by *https* or *http*, since all it serves is signed; and
	the minisign public key it is rooted in, as *minisign -G* writes it,
	which its first root, _metadata/1.root.json_, must name alone for
	root. *bundled*(8) reads the feed that the installed version names;
	*bundle feed* makes and signs one (*bundle*(1), OWN FEEDS). It lists
	each bundle as a catalog does.

*entries* = { *launchers* = [...], *opens* = [...], *types* = [...],
*fonts* = {...}, *settings* = [...], *file_actions* = [...], *start* = {...},
*search* = {...}, *notices* = [...], *shortcuts* = [...],
*added_launchers* = {...} }
	How its apps show on the desktop, from manifest version 2, a preview
	until Dukovo 1.0.0 (ADR 1203). Each of at most 16 *launchers* has an
	*id*, unique in the bundle, a *program* of *programs*, and if wanted
	a *name*, *summary*, *arguments*, *icon*, *keywords*, *terminal* and
	at most 8 *tasks*; *launchers*(5) says each. A bundle that asks for
	*display* and names none has one made from its first program.
	*opens* and *types* say what they open (OPENING FILES AND LINKS), and
	*fonts* that the bundle brings fonts for every program (FONTS).
	*settings* are its pages in Settings (SETTINGS PAGES). *file_actions*,
	*start*, *search*, *notices* and *shortcuts* are what it adds to the
	system (WHAT AN APP ADDS).
	*added_launchers* = { *program*, *arguments* } lets the app add
	launchers while it runs, each of which the person agrees to
	(*dukovo-launchers*(7)): the program of *programs* that they all
	start, and its arguments, at most 16, one of which holds _{id}_ where
	the launcher's ID goes.

*translations* = { _"language"_: { *name*, *summary*, *description*, *why*,
*settings*, *entries* } }
	Its texts in other languages, by BCP 47 tag such as *"de"* or
	*"pt-BR"*; *why* gives the reason for each permission it asks for,
	and *settings* the words of its settings pages (SETTINGS PAGES).
	*entries* there has the names of *file_actions.ID*, *notices.ID*
	and *shortcuts.COMMAND* (WHAT AN APP ADDS).

# WHAT AN APP ADDS

Each of these stands in the signed manifest, is known before the install and is
gone with the app; an app adds nothing while it runs (ADR 1291). An app's links of
a scheme of its own are items of *entries.opens*. *bundle sheet* and *bundle
info* say them all, and so does the sheet that Atlas shows before an install.
Nothing acts on *search* yet.

*file_actions*, at most 4, are lines in the menu of files: *id*, *name*,
*types* (1 to 32 types or groups such as _image/\*_), *folders*, and if wanted the
*launcher* it starts (else the first) and *arguments* before the files. Atlas
and the desktop show those that are for every file chosen, each with the app's
name beside it, so *name* need not say it. The app gets the files that
the line is for, as it gets one that it opens, and may change them if its
*opens* says *edit* for their type.

*folders* names up to 4 entries, such as _.git_, of 1 to 64 characters each.
With it a line is only where a folder holds one of them, itself or a folder
above it: it is in the menu of such a folder, and of the files of *types* that
lie in one. *types* may then be left out, for a line for folders alone. Only
whether the entry is there is looked at, never what it holds. The folders above
are those of the place where the folder really is, up to the home or the drive
it is in, and no folder on another computer or a phone has such a line. The app gets the folder as it gets a file.
A system that does not know *folders* refuses the manifest, so ask in
*requires* for one that does.

*start* = { *launcher*, *arguments* } says that the app can start when the
person signs in. It is off until the person turns it on, on the app's page in
Settings or under Startup apps. The desktop then starts *launcher* (else the
first) with *arguments* in place of its own. What the person said stays when
the app is updated, or removed and installed again.

*search* = { *word*, *query* }: the app answers in the search when the person
types _word_ (at least two characters) first, by its query _query_.

*notices*, at most 32, are kinds of notices with *id* and *name*, so that the
person can turn off each by itself, on the app's page in Settings or under
Notifications. The app names the kind of each notification by its *id*
(*notifyd*(8), *kind*). One of a kind that is off does not come; one without a
kind, or of a kind that the manifest does not name, is held by what the person
chose for the app as a whole.

*shortcuts*, at most 8, are keys that work everywhere once the person allows
them, on the app's page in Settings, under Shortcuts, or on the card that asks
as the app proposes the command: the *command*'s ID, its *name* and *keys*, _Ctrl_, _Alt_ or _Super_, if wanted
_Shift_, and a letter, a digit, _F1_ to _F24_, _Space_ or _Print_, such as
_Ctrl+Alt+N_.

# SETTINGS PAGES

*entries.settings* holds an app's own pages in Settings as facts (ADR 1273), at
most 8 pages with 200 rows together, headings among them. The app draws nothing
there. The build of a DukUI app writes them from its code (*bundle.toml*(5),
PAGES IN SETTINGS).

A page has an *id*, a *title* of at most 40 characters, if wanted an *icon* (the
name of a system icon) and *search* (at most 20 other words it is found by), a
*model* (the app keeps its values in _MODEL.toml_ in its data folder), the
*version* of that file's form (1 when left out) and *rows*. The file has it as
_stored-version_ from 2 on. A file of another version is the app's to bring
forward, and nothing is written into it. Every ID and *model* is one word of lowercase letters, digits and _-_,
at most 32, so that none names a path. A title that is the name of one of the
system's pages of safety, such as _Firewall_ or _Permissions_, is refused.

With *decimals* the four numbers of a number count tenths, hundredths and so
on, and the file has a number with a point; without, a whole one. None is
further from 0 than 9007199254740991, so that each is exact. A text has no rule
but its length: what an app reads with rules of its own is a button's. Each row has a *kind* and an *id*, unique in its page. A setting's *id* is its
key in the file, and one key of one model stands on one row only. No key is
_stored-version_ or begins with _dukui-_, which the file has for itself. A row with a
*label* (at most 100 characters) may have a *detail*, a line under it.

[[ *kind*
:- *its other fields*
|  _heading_
:  *title*
|  _switch_
:  *label*, *default* (*true* or *false*)
|  _number_
:  *label*, *min*, *max*, *step*, *default*, *decimals* (0 to 6)
|  _choice_
:  *label*, *choices* (1 to 50 of *id* and *label*), *default* (the ID of one)
|  _text_
:  *label*, *max* (characters, 1 to 500), *default* (one line)
|  _button_
:  *label*, *command* (the ID of the command the app is opened at)

```
"entries": { "settings": [ {
  "id": "general", "title": "General", "model": "prefs",
  "rows": [
    { "kind": "switch", "id": "wrap-lines", "label": "Wrap lines", "default": true },
    { "kind": "number", "id": "font-size", "label": "Text size",
      "min": 8, "max": 72, "step": 1, "default": 12 }
  ]
} ] },
"translations": { "de": { "settings": {
  "general": "Allgemein", "general.wrap-lines": "Zeilen umbrechen"
} } }
```

In *translations.LANGUAGE.settings* a page's title is _PAGE_, its other words
_PAGE:search_ (one line, with commas between them), a heading's title
and a row's label _PAGE.ROW_, a detail _PAGE.ROW:detail_ and a choice
_PAGE.ROW.CHOICE_. A name that names no text is refused.

# FONTS

A bundle whose *entries.fonts* names a *folder* brings the fonts in it for every
program of the computer (ADR 1313):

```
"entries": { "fonts": { "folder": "fonts" } }
```

Every program reads them, so such a bundle holds nothing else. It has no
*programs*, *commands*, *services*, *permissions*, *data*, *provides*, *uses*,
*actions*, *add_ons* or *line*, and no other *entries*. The folder holds
_.ttf_, _.otf_ and _.ttc_ files, their licenses as _.txt_ files, and _index_,
which is dukovo-font-index(5); *bundle.toml*(5) has the bounds. Signing the
bundle writes the index. *bundled*(8) has it made anew from the fonts as it
unpacks the bundle, by a process that holds nothing but the bundle, and
refuses one that is not the same bytes. The bundle is installed for everyone
and not for one person.

# OPENING FILES AND LINKS

*entries.opens* says which files and links an app opens, so that the person
finds it under *Open with* and can have it open them always (ADR 0760).
An app is not chosen by saying so: the person chooses (*open*(1)). It needs
no permission to be handed a file, and gets that file alone (*docd*(8)).
Each of at most 32 items has either *types*, with a *role*, or *schemes*:

*types* = [_"type"_, ...]
	The kinds of files, as media types in lowercase (*types*(5)), at most
	128, or a group of them such as _image/\*_. The groups are _audio_,
	_font_, _image_, _message_, _model_, _text_ and _video_. An app that
	opens _text/plain_ opens every kind of text, after those that open it
	itself, and one that opens _application/octet-stream_ any file. No app
	opens what runs, installs or starts something; a script is text.

*role* = _"edit"_ | _"view"_
	Whether it changes such files or only shows them. A file goes to a
	viewer to be read alone. Required with *types*.

*related* = [_"NAME.ending"_ | _"."_, ...]
	What goes along with the file, at most 8: _NAME.srt_ is the file
	beside it with the same name and that ending, as the subtitles of a
	film are, and _._ the folder that it is in, which an app needs that
	opens a whole project by one file. The person sees that it does.

*schemes* = [_"scheme"_, ...]
	The schemes of links, such as _mailto_, at most 16. _http_ and _https_
	are one. The schemes that name files or hold what a page runs, and
	the system's own, _settings_ and _manual_ among them, are nobody's.
	An app is given a link of its scheme as an argument, at most 8192
	bytes with no line end, space or mark that turns the direction of
	text. It asks and does not act: any page can hold one.

*launcher* = _"id"_
	The launcher that opens them, if there are several.

*entries.types* brings kinds of files that the system has not, at most 64,
as a game does for what it saves. They are there as long as the bundle:

*type* = _"type"_
	Its name. Required.

*words* = _"what it is"_
	What people call such a file, at most 40 characters. Required.

*endings* = [_"ending"_, ...]
	The endings of its files' names in lowercase, without the first dot,
	at most 16. Required.

*also* = [_"type"_, ...]
	Other names it goes by, at most 16.

*parent* = _"type"_
	The type it is a kind of.

*icon* = _"path"_
	Its icon, an SVG file; the bundle's when left out.

A type or an ending that the system has, or that an app brought which was
installed earlier, stays what it is. *bundle check* says so, and what
breaks these rules is passed over where the bundle is installed.

```
"entries": {
  "launchers": [{ "id": "main", "program": "chess" }],
  "opens": [
    { "types": ["application/vnd.example.chess-game"], "role": "edit" },
    { "types": ["application/vnd.chess-pgn"], "role": "view" }
  ],
  "types": [
    { "type": "application/vnd.example.chess-game",
      "words": "Chess game", "endings": ["chessgame"] }
  ]
}
```

# PERMISSIONS

Each permission has the words the system shows for it and a way it is
given: at install, with the bundle; on first use, asked the first time
it runs wanting it, on the console's trusted prompt; with a warning, the
same way, in red; by an administrator; always, unless the person turns
it off with *bundle revoke* (*bundle*(1), PERMISSIONS); or at use, while
the app runs, once the person does what needs it (*AT USE* below).
Version 1 defines these:

[[ *Permission*
:- *What the system says*
:- *Given*
|  *files.folder*
:  Use these folders of yours (*folders*: documents, downloads, desktop,
   development, music, pictures, videos)
:  on first use
|  *files.volumes*
:  Use drives you plug in
:  on first use
|  *files.shared*
:  Use these folders of /shared (*folders*)
:  on first use
|  *files.home*
:  Use all of your files, and can change what starts with your terminal
:  with a warning
|  *files.in-place*
:  Work inside folders you choose; what it changes there can run later
   (*FolderRequest::in_place*, ADR 1471)
:  at install
|  *files.app-data*
:  Read these other apps' private data (*apps*)
:  with a warning
|  *keyring.shared*
:  Use every secret in your keyring, other apps' too
:  with a warning
|  *network.outbound*
:  Connect to the internet and to services on this computer
:  at install
|  *network.listen*
:  Accept connections on these ports (*ports*)
:  at install
|  *network.local*
:  Reach devices on your local network and see what discovery finds
:  on first use
|  *network.raw*
:  Send raw packets and capture network traffic
:  by an administrator
|  *devices.serial*
:  Use a serial port or USB serial device
:  on first use
|  *memory.jit*
:  Make machine code as it runs, as JavaScript engines do (memory
   that is writable and executable at once, ADR 0624)
:  at install
|  *start-at-login*
:  Start when you sign in
:  at install
|  *notifications*
:  Show notifications
:  always, unless you turn it off
|  *notifications.critical*
:  Show urgent notifications that come through do not disturb
   (notify-send(1)'s *critical*, unless you turn that off)
:  at install
|  *display*
:  Show windows
:  at install
|  *clipboard.read*
:  Read the clipboard while not in front
:  on first use
|  *screen.capture*
:  Ask you to share a window or the screen, which you pick each time
:  at use
|  *input.control*
:  Ask to use your mouse and keys, each time anew
:  at use
|  *git.settings*
:  Ask to read your name, email and signing key from Git's settings
:  at use
|  *terminal*
:  Ask to show Terminal in its window
:  at use
|  *processes.debug*
:  Trace or debug your other programs
:  with a warning
|  *runs-with-your-access*
:  Run with everything you can reach, without a sandbox
:  with a warning
|  *admin.users*, *admin.services*, *admin.network*, *admin.firewall*,
   *admin.storage*, *admin.updates*, *admin.apps*, *admin.logs*,
   *admin.settings*, *admin.power*, *admin.printers*, *admin.hardware*,
   *admin.time*, *admin.users-files*
:  Administer accounts, services, the network, the firewall, disks,
   updates, apps for everyone, read the logs, change the system's
   settings, shut down, administer printers, drive fans and lights, set
   the clock, and reach every person's files
:  by an administrator

A program whose bundle was given *display* finds the desktop it was
started in, if there is one, through WAYLAND_DISPLAY (*desktop*(1),
APPS); without it, nothing of the desktop is in its sandbox. It reads
the clipboard while one of its windows has the keyboard, as every
program with a window does. With *clipboard.read* it also reads it, and
hears of each change, while another program's window has the keyboard,
as a clipboard manager does.

These are reserved, each until the release that brings it: *devices.usb*
(1.6), *devices.camera* (1.6.6), *devices.microphone* (1.7),
*devices.bluetooth* (1.6.5), *devices.scanner* (1.7.1),
*devices.gpu-compute* (1.6), *devices.hardware* (1.8), *fonts* (1.5.2),
*shortcuts.global* (1.5), *background* (1.6), *location* (1.6),
*contacts*, *calendar*, *reminders* and *mail* (1.5.6) and *ai.ask*
(1.10). A release defines a
permission in the manifest version there is then: a Dukovo that lacks
it refuses the bundle and names the permission and its release.

## AT USE

An app starts without being asked about a permission that is given at
use, whether its manifest says that it requires it or not. It asks while
it runs, and only what the person does themselves in one of its windows
brings the question up (ADR 1270). What they answer lasts as the
permission says:

[[ *Permission*
:- *Answers*
|  *screen.capture*
:  Allow; only this time; don't allow. An app that runs from a folder in
   development is asked about anew each time it runs
|  *input.control*
:  Allow until it is stopped; don't allow. Never kept
|  *git.settings*, *terminal*
:  Allow; don't allow

"Only this time" ends when the app does, or as the session locks. After
a "don't allow" the app is not asked about again, and is told no, until
the person changes that. An app that names none of these in its manifest
is refused without a question.

Dukovo may later narrow what a permission gives, or ask again, when that
protects people: a bundle keeps installing and running, perhaps with
less.

# ACTIONS

An app offers its commands, queries and prompts to scripts and AI clients
under the names the *actions* section gives them (ADR 1044). The bundle
build writes the section from the app's commands folder
(*dukui-commands*(5)), and *bundle check*, *bundle sign* and installing
hold it to the rules below, whoever wrote it.

*description* = _"text"_
	What the app offers, in its own words, which the person reads when a
	client asks for the app: one line of at most 500 characters.

*kinds* = [_"kind"_, ...]
	What kinds of app it is, by which a client asks for one that it
	cannot name, each once: *"mail"*, *"notes"*, *"calendar"*,
	*"contacts"*, *"photos"*, *"music"*, *"video"*, *"files"*,
	*"browser"*, *"chat"*, *"tasks"*, *"documents"*, *"maps"* and
	*"settings"*.

*client* = [_"program"_, ...]
	The programs of the bundle that act as AI clients, each one of
	*programs*. A program named here answers for everything it runs as
	itself.

*sends_out* = *true* | *false*
	Whether the app can send data out; *false* unless given. It must be
	*true* for a bundle that asks for *network.outbound*,
	*network.local*, *network.listen*, *network.raw*,
	*runs-with-your-access* or *processes.debug*, that has a command that
	*runs_with* *"your-access"*, that names another bundle's socket in its
	own *uses*, or with an action whose *uses* sends data out.

*ids* = [_"type"_, ...]
	The types in the actions' schemas that are IDs of the app's own, such
	as *"note-id"*. An ID carries nothing from a client but which item it
	names, so each is an integer, or an integer's digits as text.

*list* = [ {...} ]
	The actions, each with:

	*id* = _"group.name"_
		Its ID, such as *"note.set-pinned"*, which key bindings and
		scripts name it by too. Required, and each once.

	*kind* = *"command"* | *"query"* | *"prompt"*
		A command, which may change something; a query, which reads; or
		a prompt, which a person picks in their client. Required.

	*owner* = *"model"* | *"component"* | *"document"*
		What runs it: a model, reached with no window open; a component,
		reached in a window; or a document type, reached through an open
		document. A document type has queries and prompts alone, each
		with an argument *document*. Required.

	*name* = _"name"_
		Its name for a client, without the app's in front: the ID with
		*\_* for *.* and *-*, such as *"note\_set\_pinned"*. A group
		named as the app is left out, so that _viewer.find-duplicates_ of
		the app _viewer_ is *"find\_duplicates"*. With the short name and
		*\_* in front it has at most 44 characters. No two actions have
		one name, none has another's with the short name and *\_* in
		front, and with that in front none is *apps*, *request\_access*
		or *call*, the tools of actionsd's own. Required.

	*description* = _"text"_
		What it does, in English, which a client's model reads: one line
		of at most 1000 characters.

	*label* = _"message"_
		The ID of the message in the bundle's _i18n_ folder that holds
		its label, or of DukUI's own for a standard command. Required.

	*icon* = _"name"_
		Its icon, by its name in the system's set.

	*input_schema*, *output_schema* = {...}
		The JSON Schemas of its arguments and of its answer. A command
		and a query have both, a prompt only the first (see *Schemas*).

	*output_wrapped* = *true* | *false*
		Whether the answer is no record, so that *output_schema* holds it
		in the property *value*, which is then its one property and
		required.

	*risk* = *"read"* | *"view"* | *"sensitive"* | *"change"* | *"confirm"* | *"destructive"*
		What a call of it can do, from the least to the most: read what
		any client the app is granted to may read; change only what a
		window shows; read what the person is asked about first; change
		something, or carry a client's text out of the app; do what the
		app itself asks about; and lose something for good. A query is
		*"read"*, *"sensitive"* or *"change"*, a document's never
		*"read"*; a command is any but *"read"* and *"sensitive"*; and a
		prompt is *"read"*. Required.

	*scriptable* = *true* | *false*
		Whether scripts and clients may call it. One they may not call is
		listed so that the person sees it. Required.

	*always_ask* = *true* | *false*
		Whether the person is asked at every call, on a card they cannot
		relax. It is *true* for an action whose *uses* names
		*"device.camera"*, *"device.microphone"*, *"location"*,
		*"screen.capture"* or *"system.elevate"*.

	*long* = *true* | *false*
		Whether a call is answered once the work it started has ended.

	*local* = *true* | *false*
		Whether its work never sends data out. It is the app's own
		promise, which DukUI, running inside the app, holds its own calls
		to. actionsd takes it from the sealed system image and the Dukovo
		catalog; for any other bundle, an action that only this makes
		*"read"*, *"view"* or *"sensitive"* counts as a *"change"*, so the
		person sees a card for such a query.

	*idempotent* = *true* | *false*
		Whether running it twice leaves what running it once does.

	*uses* = [_"identifier"_, ...]
		What its work relies on: *"network.outbound"*,
		*"network.local"*, *"share"*, *"print"*, *"mail.send"*,
		*"messages.send"* and *"link.open"*, which send data out, and the
		five of *always_ask*.

	*choices* = { _"argument"_: _"query"_ }
		For an argument whose values change as the app runs, the ID of
		the query of *list* that gives them.

	*bridge* = [_"https://..."_, ...]
		For a command that a page in one of the app's web views may send,
		the origins of the sites whose pages may.

*skills* = [ { *name*, *description*, *files* } ]
	The skills it ships for AI clients: each a folder _skills/NAME_ of the
	bundle in the Agent Skills format, with a _SKILL.md_. *name* is the
	folder's, the app's short name, *-* and words of lowercase letters and
	digits joined by *-*, at most 64 characters, such as
	*"notes-weekly-review"*. *description* says what it is for, in one line
	of at most 1000 characters. *files* lists each file as { *path*,
	*sha256*, *size* }: its path in the skill's folder, its SHA-256 in
	lowercase hex and its size in bytes. A skill has at most 64 files and 1
	MiB, and all of them at most 4 MiB. A *path* holds no character that
	does not show. *bundle check*, *bundle sign* and installing check that
	each file is there and is the one listed.

The fields that are *true* or *false* are *false* unless given, but for
*scriptable*. A manifest is refused when an action says less than its own
fields show:

- a *"view"* command that *uses* what sends data out, or that takes a link
  and is not *local*, since opening one sends it;
- a *local* action that *uses* what sends data out;
- in an app whose *sends_out* is *true*, a *"read"*, *"sensitive"* or
  *"view"* action that is not *local* and takes from a client anything but
  an ID, a *bool*, one of a fixed set of words, or a list with a
  *maxItems* of 8 or less of these;
- a command that is *scriptable* and takes what only the person can give,
  or has the label of a standard command that clients may not send;
- a command with the label of *Revert* whose *risk* is not
  *"destructive"*.

*Schemas*
	A schema is JSON Schema (draft 2020-12), with an object at its root
	that takes no property it does not name. Its arguments' names are in
	kebab case, and those that begin with *\_* are DukUI's. An answer that
	is no record is in a property *value*, and a command without an answer
	has *done* and perhaps *undo*. An integer of 64 bits or more is text.
	A client runs a schema and its model reads it, so one holds only what
	the build writes: the keywords *type*, *properties*, *required*,
	*additionalProperties*, *items*, *prefixItems*, *minItems*, *maxItems*,
	*minLength*, *maxLength*, *minimum*, *maximum*, *enum*, *const*, *not*,
	*anyOf*, *oneOf*, *format*, *pattern*, *description*, *$ref* to its own
	*$defs*, and *$defs*, of which there are at most 256, none made of
	itself; and of patterns only those of the types of
	*dukui-commands*(5). An answer's schema may have *x-dukovo-quoted*,
	which is *true*, beside the type *string*: what is there was written by
	somebody else, and *actionsd*(8) hands it to a client as data. No text
	in one holds a character that does not show.

# EXAMPLES

nginx, as the catalog ships it (ADR 0491): its command, and the program
its service runs, which starts nginx in the foreground:

```
{
  "manifest_version": 1,
  "id": "org.nginx.nginx",
  "name": "nginx",
  "version": "1.30.6",
  "summary": "Web server and reverse proxy",
  "publisher": { "name": "Dukovo catalog" },
  "license": "BSD-2-Clause",
  "homepage": "https://nginx.org",
  "source": "https://github.com/nginx/nginx",
  "requires_os": "0.12",
  "architectures": ["x86_64"],
  "programs": {
    "nginx": { "path": { "x86_64": "bin/nginx" } },
    "nginx-service": { "path": { "x86_64": "bin/nginx-service" } }
  },
  "commands": [ { "name": "nginx", "program": "nginx", "runs_with": "your-access" } ],
  "services": [ {
    "name": "nginx",
    "program": "nginx-service",
    "account": "nginx",
    "restart": "on-failure",
    "limits": { "memory": "512M" },
    "start": "when-enabled"
  } ],
  "permissions": {
    "network.listen": { "ports": [80, 443], "need": "required", "why": "Serves websites over HTTP and HTTPS" },
    "network.outbound": { "need": "optional", "why": "Passes requests on to other servers, as a reverse proxy" },
    "files.shared": { "folders": { "www": "read" }, "need": "required", "why": "Reads the sites it serves from /shared/www" }
  },
  "data": { "settings": true, "data": true }
}
```

The *actions* of a notes app, with one of its commands and one skill:

```
"actions": {
  "description": "Reads your notes, and adds, pins and deletes them.",
  "kinds": ["notes"],
  "sends_out": false,
  "ids": ["note-id"],
  "list": [ {
    "id": "note.set-pinned",
    "kind": "command",
    "owner": "model",
    "name": "note_set_pinned",
    "description": "Pins a note to the top of the list, or unpins it.",
    "label": "note-set-pinned",
    "icon": "pin",
    "input_schema": {
      "type": "object",
      "properties": {
        "note": { "$ref": "#/$defs/note-id" },
        "pinned": { "type": "boolean" }
      },
      "required": ["note", "pinned"],
      "additionalProperties": false,
      "$defs": { "note-id": { "type": "string", "pattern": "^[0-9]{1,20}$" } }
    },
    "output_schema": {
      "type": "object",
      "properties": { "done": { "const": true }, "undo": { "type": "string" } },
      "required": ["done"],
      "additionalProperties": false
    },
    "risk": "change",
    "scriptable": true,
    "idempotent": true
  } ],
  "skills": [ {
    "name": "notes-weekly-review",
    "description": "Reviews the week's notes and lists what is still open.",
    "files": [ {
      "path": "SKILL.md",
      "sha256": "2c26b46b68ffc68ff99b453c1d30413413422d706483bfa0f98a5e886266e7ae",
      "size": 1480
    } ]
  } ]
}
```

# SEE ALSO

*bundle*(1), *dukovo-launchers*(7), *dukui-commands*(5), *launchers*(5),
*service.toml*(5), *service*(8)
