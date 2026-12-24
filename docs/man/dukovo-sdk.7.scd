dukovo-sdk(7) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

dukovo-sdk - what Dukovo's SDK is, and where it is kept

# DESCRIPTION

An app for Dukovo is built with an SDK. One SDK belongs to one release of
Dukovo and has its number, such as 1.1; one for a release that is to come
has the number of its beta, 1.2-beta.1. An app names the SDK it is built
with in its _bundle.toml_:

```
sdk = "1.1"
```

It runs on the release of that number and on every later one. Several SDKs
stand side by side, and each app is built with its own. *dukovo*(1) is the
one program that works with them all, and it says when an SDK needs a
newer *dukovo*.

Nothing is installed for the whole computer, and nothing needs an
administrator. Building an app needs no copy of Dukovo's source code.

# PACKAGES

An SDK is made of packages, each fetched when it is first needed:

*rust*
	What a Rust app is built with: Rust's standard library for Dukovo,
	the C library and its start files, the crates that are changed for
	Dukovo, and DukUI.

*dev*
	The system's icons, the fonts the desktop's words are set in, the
	manual pages, and the developer pages with their pictures, which
	*dukovo docs* shows without a network.

*machine*
	The disk image of the test machine, fetched by the first command
	that runs an app on one.

The *rust* package takes one nightly of Rust's, which *rustup*(1) installs
beside the toolchains of your own, which stay as they are. *dukovo* makes a
toolchain of its own of it, _dukovo-1.1_, which the _rust-toolchain.toml_ of
an app names, so that editors find it.

The first command that needs a package says what it will fetch, how large
it is and where it goes, and asks once. With *--yes*, or in a CI job with
nobody at the terminal, it does not ask. A fetch that is cut off goes on
where it stopped, in the same command or the next. When two commands need
packages at once, the second waits for the first.

# WHERE IT IS KEPT

The data folder is _~/.local/share/dukovo_ on Linux and Dukovo,
_~/Library/Application Support/dukovo_ on macOS and _%LOCALAPPDATA%\\dukovo_
on Windows. It holds what can be fetched or made again:

[[ *Folder*
:[ *What it holds*
|  _sdk/1.1/_
:  The packages of SDK 1.1, a folder each
|  _toolchains/_
:  The toolchains made for the SDKs
|  _machines/_
:  The test machines
|  _downloads/_
:  Files of packages that are not fetched whole yet
|  _index/_
:  What was trusted of the index of packages

Your own files are in _~/.config/dukovo_ (_%APPDATA%\\dukovo_ on Windows):
your developer key, and _config.toml_ with the SDK a new project takes and
the channel you follow. *DUKOVO_HOME* puts both in one folder.

# THE INDEX AND WHAT IS CHECKED

The packages and their index are a TUF repository, signed as Dukovo's
catalog is. *dukovo* holds its first root and takes nothing the index does
not list with its length and its SHA-256. An index older than one seen
before is refused, and so is one that has expired; a computer whose clock
is wrong refuses a good one. A package that does not match is thrown away.

The index and the packages are files of the releases of
_dukovo-os/sdk_ on GitHub. Proxies are taken from *HTTPS_PROXY*,
*http_proxy* and *NO_PROXY*, and certificates from the system's own store.

# MIRRORS

A company or a school may serve the packages itself, on a web server or in
a folder that its computers share. A mirror holds the files of the releases
in folders of the releases' names: _index/_, _1.1/_ and so on. It is
named by *DUKOVO_SDK_MIRROR*, an _https_, _http_ or _file_ address, or the
path of a folder. A mirror's files are checked as the project's are, so
a mirror need not be trusted; it must only be brought up to date before its
index expires.

A repository that signs its own packages has a root of its own, which
*DUKOVO_SDK_ROOT* names with the path of its file. It is taken only
together with *DUKOVO_SDK_MIRROR*, and *dukovo* says each time that it
trusts it. Whoever holds the keys of that root decides what your computer
builds with.

# CHANNELS

The stable channel has the SDKs of Dukovo's releases. *dukovo sdk use
beta* follows the betas of the releases to come as well, and moves the app
at hand, or the number a new project takes, to the newest.

*dukovo* never looks for a newer SDK by itself: *dukovo sdk list* shows
those there are, and *dukovo sdk install* brings one.

# COMMANDS

*dukovo sdk list*
	The SDKs here and those there are.

*dukovo sdk install* [_number_]
	Fetch an SDK, or bring one up to date: the newest of the channel you
	follow when no number is given.

*dukovo sdk use* _number_|*beta*
	Set _sdk_ in the _bundle.toml_ of the app at hand, or, outside an
	app, the number a new project takes.

*dukovo sdk remove* _number_|*--all*
	Take away an SDK with its toolchain and test machines, or everything
	*dukovo* made.

*dukovo sdk update*
	Replace *dukovo* with a newer one from the index, when it is a file
	you downloaded. One that Cargo, a package manager or Dukovo's catalog
	installed is replaced the way it came, and the command says how.

# REMOVING IT ALL

*dukovo sdk remove --all* removes every SDK, toolchain and test machine and
says how much room that gives. It asks first. For each nightly of Rust's
that *dukovo* had rustup install, it asks separately, and it never touches
one you had. Your projects and your developer key stay. The program itself
is removed the way it was installed.

# SEE ALSO

*dukovo*(1), *bundle*(1), *dukui*(1), *rustup*(1)
