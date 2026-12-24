launchers(5) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

launchers - the apps the desktop's menus show

# SYNOPSIS

_/system/resources/launchers/NAME.toml_

*entries.launchers* in _manifest.json_

# DESCRIPTION

A launcher is an app as the desktop shows it: a name, an icon and the
program it starts, with words to find it by and other ways to start it
(ADR 1203). A bundle names its own in its manifest, a preview until
Dukovo 1.0.0, and the system's own are files of the image. authd(8)
starts them.

A launcher's full ID is _BUNDLE/LAUNCHER_ for a bundle's, such as
_org.dukovo.mosaic/main_, and a bare word for the system's own, such as
_terminal_.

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
	_/system/resources/launchers_.

*keywords* = [_"word"_, ...]
	Words it is found by besides its name, at most 16 of at most 32
	characters.

*terminal* = _true_ | _false_
	Whether it runs in a terminal window; *false* when left out.

*tasks* = [{ *id*, *name*, *arguments* }, ...]
	Other ways to start it, at most 8: each with an *id* of its own in
	the launcher, a *name* of at most 40 characters and the *arguments*
	the program is started with, in place of the launcher's.

*listed* = _true_ | _false_
	Only in a system file: *false* for one the menus do not list, which
	only what names it starts.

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
own domain and session. Nothing on the way gives a command: an app's
comes from its sealed bundle, and the system's from the file here.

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

The image has *atlas*(1) as _atlas_, *terminal*(1) as _terminal_, the
manual as _help_, and, unlisted, *nano*(1) as _nano_, which opens text, the
system's log as _logs_, the network cards as _network_, the disks as _disks_
and what waits to be updated as _updates_. _atlas_ has the tasks _window_, _home_, _computer_, _trash_,
_work_, _empty-trash_, and _here_ and _by-size_, which open the folder they
are started in, the second with the largest first. _help_ has the task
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
everyone's (LAUNCHERS).

# SEE ALSO

*authd*(8), *bundle*(1), *bundled*(8), *desktop*(1), *desktopd*(8),
*manifest.json*(5), *sessiond*(8), *terminal*(1), *windowd*(1)
