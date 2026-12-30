devbox(1) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

devbox - a Linux distribution's tools in a container that shares your home
folder

# SYNOPSIS

*devbox create* [_name_] [*--image* _image_] [*--json*]

*devbox enter* [_name_] [*--root*]

*devbox run* _name_ [*--root*] *--* _command_ [_argument_...]

*devbox list* [*--json*]

*devbox stop* _name_

*devbox remove* _name_ [*--force*]

# DESCRIPTION

A devbox is a rootless Podman container for development work (ADR 1154). It
has the programs of its image, *apt* or *pacman* among them, and the
person's home folder at its own path. Inside, the person runs under their own
name and Linux id, so that a file they make there is their own file outside,
with the mode they made it with. Nothing is installed into the system.

It shares the machine's network. It has its own processes and System V
objects, and no privileged features. It reaches what the person's own
terminal reaches, so it is no place for code they do not trust.

Podman must be installed for everyone (CTR-101) and allowed to run with the
person's access (CTR-102), as for *containers*(1). The account needs a Linux
id, and root has no devboxes: run devbox without *elevate*(8) (CTR-114).

# COMMANDS

*create* [_name_] [*--image* _image_] [*--json*]
	Makes a devbox and starts it, waiting up to 600 s until it is ready.
	Without them, _name_ is *devbox* and the image *ubuntu*. _image_ is a
	full reference or a short name (IMAGES).

	On its first start the devbox gives the person bash where the image
	has it, installs *sudo* through the image's package manager where it
	is missing, and lets the person use it with no password. A start that
	cannot install *sudo*, with no network for one, says so, and the next
	start tries again; until then, install packages with *enter --root*.
	A devbox that does not start, or is not ready in time, is left for
	*remove*, which the message names.

*enter* [_name_] [*--root*]
	Starts the devbox if it is stopped, resumes it if it is paused, and
	runs a login shell in it, in
	the current folder when that is inside the home folder, else in the
	home folder. With *--root* the shell is the container's root. The
	shell ends when its terminal goes, as when the window is closed: it
	is sent SIGHUP, and killed if it has not ended 5 seconds later. When
	the shell ends, by itself too, what it started and left in the
	background is sent SIGHUP; a program that is to go on is started with
	*setsid*. The devbox goes on. Every key is the shell's, Ctrl+P too,
	so nothing typed detaches from it.

*run* _name_ [*--root*] *--* _command_ [_argument_...]
	Runs a command in the devbox as *enter* runs the shell, with a terminal
	only when there is one, and exits with the command's status.

*list* [*--json*]
	The devboxes, with *--json* an array of *name*, *image*, *state* and
	*created*.

*stop* _name_
	Stops the devbox. Its files and installed packages stay.

*remove* _name_ [*--force*]
	Removes the devbox. A running one needs *--force*. The home folder is
	never touched.

# IMAGES

[[ *Name*
:- *Image*
|  *ubuntu*
:  _quay.io/toolbx/ubuntu-toolbox:24.04_
|  *fedora*
:  _registry.fedoraproject.org/fedora-toolbox:43_
|  *arch*
:  _quay.io/toolbx/arch-toolbox:latest_
|  *debian*
:  _docker.io/library/debian:13_
|  *alpine*
:  _docker.io/library/alpine:3.22_

# EXAMPLES

```
$ devbox create work --image ubuntu
$ devbox enter work
$ devbox run work -- cargo build
$ devbox remove work --force
```

# NOTES

*dnf* and *rpm* do not work in a container yet: they end with "disk I/O
error", as their package database needs memory that programs share through a
file. A Fedora devbox has the programs of its image alone.

# FILES

_/system/resources/devbox/init_
	The program the devbox starts with.

# SEE ALSO

*containers*(1), *podman*(1)
