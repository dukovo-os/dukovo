launchers(5) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

launchers - the apps the desktop's menus show

# SYNOPSIS

_/system/resources/launchers/NAME.toml_

*entries.launchers* in _manifest.json_

_~/.local/share/launchers/NAME.json_

# DESCRIPTION

A launcher is an app as the desktop shows it: a name, an icon and the
program it starts, with words to find it by and other ways to start it
(ADR 1203). A bundle names its own in its manifest, a preview until
Dukovo 1.0.0, the system's own are files of the image, and a person can
have some of their own for any command of theirs. authd(8) starts them.

A launcher's full ID is _BUNDLE/LAUNCHER_ for a bundle's, such as
_org.dukovo.mosaic/main_, a bare word for the system's own, such as
_terminal_, and _own/NAME_ for one of the person's own, such as
_own/backup-photos_.

# KEYS

The same keys make a launcher in a manifest (*manifest.json*(5)) and in a
file of the system's. No text may hold a control character.

*id* = _"word"_
	One word of lowercase letters, digits and *-*, at most 32
	characters, starting with a letter or a digit, unique in its bundle.
	Required. A system file's is its
	name without _.toml_.

*name* = _"name"_
	What people call it, at most 40 characters. A bundle's launcher
	without one takes the bundle's name, cut to 40.

*summary* = _"what it does"_
	One line of at most 200 characters; the bundle's summary when left
	out.

*program* = _"name"_
	In a manifest, one of the bundle's *programs*; in a system file, the
	path of a command in _/system/commands_. Required.

*arguments* = [_"argument"_, ...]
	What the program is started with, at most 16 of at most 256
	characters.

*icon* = _"path"_
	An SVG file, at most 255 bytes of path: in the bundle, its own icon
	when left out; for the system's, below
	_/system/resources/launchers_. It shows on the taskbar, in the Super
	menu and in the title bars of the app's windows.

*keywords* = [_"word"_, ...]
	Words it is found by besides its name, at most 16 of at most 32
	characters.

*terminal* = _true_ | _false_
	Whether it runs in a terminal window; *false* when left out.

*tasks* = [{ *id*, *name*, *arguments* }, ...]
	Other ways to start it, at most 12: each with an *id* of its own in
	the launcher, a *name* of at most 40 characters and the *arguments*
	the program is started with, in place of the launcher's.

*pages* = [_"name"_, ...]
	Only in a system file: the pages its program opens at, at most 64,
	each given as its only argument, or, followed by a slash and a word
	named as an *id* is, as two. The desktop's menus lead to them;
	the launcher's own does not list them.

*links* = _"scheme"_
	Only in a system file: a scheme that the pages are given in, as one
	argument in place of two: with *"atlas"*, the page _choose_ with the
	word _7_ is _atlas://choose/7_.

*app* = _"id"_
	Only in a system file: the ID its program gives itself as an app,
	such as _org.dukovo.atlas_, for one that AI clients may use. What it
	offers them is in the image (*actionsd*(8)).

*administrator* = [_"kind"_, ...]
	Only in a system file: the kinds of an administrator's work that its
	program may have *authd*(8) ask the person for, at most 8: _settings_,
	settings of the whole computer, and _services_, which start and stop.
	The kernel says which program asks, so none can pass for another, and
	one with no such key is refused. The desktop starts its program in a
	domain of its own, where no other program of the person's can signal it.

*listed* = _true_ | _false_
	Only in a system file: *false* for one the menus do not list, which
	only what names it starts.

*starts* = _true_ | _false_
	Only in a system file, and *false* only with *listed* = _false_: for a
	program that runs with the session by itself, which nobody starts by
	its name. That is the desktop, _org.dukovo.desktop_ to AI clients.
	*bundled*(8) reaches it for nobody: *windowd*(1) hands the connection to
	*actionsd*(8).

*opens* = [{ *types*, *role*, *related*, *schemes* }, ...]
	Only in a system file: which files and links it opens, as
	*entries.opens* in a manifest says it (*manifest.json*(5)). A program
	that runs in a terminal opens a file on the desktop only if the person
	chose it, or chooses it from *Open with*.

A bundle has at most 16 launchers. One that asks for the permission
*display* and names none has one made from its first program, with the
ID _main_, the bundle's name, summary and icon.

# STARTING

What the person chooses on the desktop goes to *windowd*(1), which passes
its ID to *sessiond*(8), and *authd*(8) starts it as the person, in their
own domain and session. For an app and for the system's own nothing on the
way gives a command: an app's comes from its sealed bundle, and the
system's from the file here. One of the person's own is a command of
theirs, which goes the same way whole (YOUR OWN).

- An app's program runs in its bundle's sandbox, whatever a command of the
  bundle runs the same program with. An app that is started again after an
  update starts without the task.
- *terminal* opens a terminal window, which closes as the program ends.
- The system's own start in the person's home folder. They may be started
  in another, as a stick's *Open* starts the terminal in it. It is entered
  with the person's own rights; where they may not enter it, the program
  starts at home.
- The system's own may also be started as the administrator, through
  *elevate*(8), once the secure screen has a password.

*bundle run --launcher* starts a bundle's from a terminal (*bundle*(1)).

# THE SYSTEM'S OWN

A file that does not read, or breaks a rule above, is passed over, and
what reads the folder names it and says why. At most 64 files of at most
32 KiB are read. A system file needs a *name* and a *summary*.

The image has *atlas*(1) as _atlas_, *terminal*(1) as _terminal_,
*text-editor*(1) as _text_, which opens text too, the manual as _help_,
*monitor*(1) as _monitor_, and,
unlisted, the preview of *atlas*(1) as _preview_, which opens pictures, texts and
archives, *nano*(1) as _nano_, which opens text, the
system's log as _logs_, the network cards as _network_, the disks as _disks_,
what waits to be updated as _updates_, and as _terminal-pane_ the terminal that
*windowd*(1) lays into an app's window. _atlas_ has the tasks _window_,
_home_, _computer_, _trash_, _work_ and _empty-trash_, and three about the
folder they are started in: _here_ opens it, _by-size_ with the largest
first, and _bring-in_ copies the photos from the phone it is on. _help_ has the task
_desktop_, which opens *desktop*(1) for its keys, _terminal_ has _window_
and _administrator_, and _updates_ has _restart_, _tonight_ and _apps_,
which the buttons of the notification of *updated*(8) start as the
administrator. The desktop starts a system program's task
_administrator_ as the administrator, for a person who is one.

```
id = "logs"
name = "Logs"
summary = "Follow the system's log"
program = "/system/commands/log"
arguments = ["-f"]
icon = "icons/logs.svg"
keywords = ["journal", "errors", "messages"]
terminal = true
listed = false
```

# A BUNDLE'S

```
"entries": {
  "launchers": [ {
    "id": "main",
    "name": "Mosaic",
    "summary": "Clear the board without a guess",
    "program": "mosaic",
    "icon": "icons/mosaic.svg",
    "keywords": ["mines", "puzzle"],
    "tasks": [ { "id": "daily", "name": "Today's board", "arguments": ["--daily"] } ]
  } ]
}
```

*bundled*(8) gives a person the launchers of their own bundles and of
everyone's (LAUNCHERS), and those of the apps that run from their
developer's folder (*bundle*(1), DEVELOPING). The menus mark these with a
wrench on the icon, *(developing)* behind the name, or *(package)* behind
that of a package that somebody else made, and the folder under it.

# WHAT AN APP ADDS

An app whose manifest has *entries.added_launchers* can add launchers while it
runs, as a browser does for each web app, once the person agrees to each on a
card (*dukovo-launchers*(7), ADR 1408). Such a launcher has an *id* of at most
64 characters, a *name*, a *summary* and a picture, and none of the other
keys. It starts the program that the manifest names for all of them. It is the
person's alone, and they remove it without the app: in its menu in the Super
menu, or on the page *Added by you* of *settings*(1).

# YOUR OWN

A file _NAME.json_ in _~/.local/share/launchers_ is a launcher of yours: a
command of any kind, which the menus show as they show an app. *Add to
Super menu* in the desktop's Run box writes one, and *Remove* in its menu
on the desktop removes it, for 10 seconds with a way back. The desktop
follows the folder, so one that you write by hand shows at once. _NAME_ is
one word as an *id* is. *Apps*, *Added by you* in *settings*(1) changes
and removes them too. One that is marked to start when you sign in is
started without your press only if its command, folder and *terminal* are
what its file says.

```
{
  "name": "Backup photos",
  "summary": "Copies them to the other disk",
  "command": [ "./backup-photos.sh", "--all" ],
  "folder": "/users/ana/scripts",
  "icon": "backup",
  "keywords": [ "pictures" ],
  "terminal": true
}
```

*name*
	What the menus call it, at most 40 characters. Required.

*command*
	The program and its arguments, a word each: at most 256 words, and
	32768 bytes with the folder. Required. The program is a path, or a name
	to find on your _PATH_. No shell reads the words, so *~*, *\** and *$*
	stand for themselves; for what a shell does, name one: *["sh", "-c",
	"..."]*.

*folder*
	The whole path of the folder it starts in; your home when left out.

*summary*, *keywords*
	As above; none when left out.

*icon*
	A name of the system's icons, in _/system/resources/icons_, or the
	whole path of a picture. The terminal's when left out.

*terminal*
	*true* for one that runs in a terminal's window, which stays once the
	program ended (*terminal*(1), *--stay*).

It runs as you, outside every sandbox, as if you had typed it. An app in a
sandbox writes nothing in the folder, with the permission *files.home*
either (ADR 1214); a script of yours that a launcher runs is a file as any
other, which such an app can change. *Run as administrator* starts it
through *elevate*(8). At most 256 files are read,
of at most 256 KiB each. A key with a mistake is passed over by itself; a
file without a name or a command, or with a wrong _NAME_, is passed over
whole. The system's log says which and why.

# SEE ALSO

*authd*(8), *bundle*(1), *bundled*(8), *desktop*(1), *desktopd*(8),
*dukovo-launchers*(7), *manifest.json*(5), *sessiond*(8), *terminal*(1), *windowd*(1)
