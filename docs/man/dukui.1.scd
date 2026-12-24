dukui(1) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

dukui - write, build and open a DukUI app

# SYNOPSIS

*dukui new* _name_ [*--lang* _language_]++
*dukui run* [*--no-open*] [*--dry-run*]++
*dukui --help*

# DESCRIPTION

*dukui* is the developer's command for DukUI, Dukovo's UI kit. It runs on
the machine the developer builds on, not on Dukovo, and is not part of
the image. Dukovo cannot build Rust programs on itself yet, so *dukui*
works inside a Dukovo source tree and asks the tree's *ob*(1) to do each
step of building.

*dukui new* writes a first app, a counter with two buttons and two
keyboard shortcuts, as a project of its own. *dukui run* builds the app
in the current folder for Dukovo, packs its bundle and opens it.

A developer who has no source tree writes, runs, tests and packs apps
with *dukovo*(1), Dukovo's SDK in one command. *dukui* is for work on the
tree's own DukUI.

# COMMANDS

*new* _name_
	Writes the counter app in a new folder _name_ below the current
	folder. _name_ is the last part of the app's ID and its Cargo package
	name: lowercase letters, digits and single hyphens, starting with a
	letter, at most 64 characters long, and not *dukui*. The app's ID is
	*org.example.*_name_, its title is _name_ with each hyphenated word
	capitalized, and its icon is *accessories-calculator*. The folder
	must not exist.

	The folder holds *Cargo.toml* (edition 2024, depending on *dukui*, and
	on *dukui* with the *testing* feature for the tests), *bundle.toml*
	(the app's *id*, *name* and *icon*, and a *short_name* when _name_ has
	a hyphen), *src/main.rs* (the app and its test),
	*i18n/en-US/main.ftl* (its English messages), a *.gitignore* that
	leaves out what a build and the tests make, and an empty *commands/*
	folder, which the first *cargo test* fills with the record of the
	app's commands (*dukui-commands*(5)); building alone writes nothing
	there. Inside a Dukovo
	source tree *Cargo.toml* names the tree's own *dukui* by path;
	elsewhere it names the release the tool belongs to. *Cargo.toml*
	holds an empty *[workspace]* table, so the app is a Cargo workspace
	of its own and builds inside a folder, such as a Dukovo source tree,
	whose *Cargo.toml* is a workspace that does not list it.

	Inside a Dukovo source tree *cargo test* builds the app with what the
	tree builds with. *Cargo.toml* also has a *[patch.crates-io]* table
	that names, by path, the crates the tree changes and *dukui* needs,
	and *Cargo.lock* is a copy of the lock of the tree's host builds, so
	that Cargo takes the tree's versions and not the newest ones. If a
	patched crate is not in the tree yet, *dukui new* makes it with
	*./ob crates*, and writes nothing if that fails.

	*--lang* _language_ (also *--lang=*_language_)
		The language of the project. The default and the only one that
		writes a project is *rust*. The others, *c*, *cpp*, *zig*, *go*,
		*python*, *swift*, *csharp* and *typescript*, are refused with
		the status 2 and a message that says when their template comes.

*run*
	Builds the app in the current folder for Dukovo as the tree builds its
	own programs, packs its bundle, signs it with the build's key, prints
	its path, and then boots an installed system made from the tree in
	QEMU, with the bundle on a second disk, a graphics card and a tablet,
	so that the desktop can open it.
	It runs the tree's *ob app*, from the tree's root. The folder must
	hold a *Cargo.toml* and a *bundle.toml* with an *id* and a *name*, as
	*dukui new* writes them, and must be below the folder that holds the
	tree's *ob*. What the app offers scripts and AI clients is made from
	its *commands/* folder, and each rule of *dukui-commands*(5) that it
	breaks is a line that begins with *error*, which stops the build,
	*warning* or *note*.

	Dukovo cannot start the app by itself on the machine it boots. When
	the system has started, sign in in QEMU's window, not on the serial
	line, which has no desktop. The system has no account yet, so it
	first asks for one to make: a name, a full name and a password,
	twice. Then type the command *ob* prints, *desktop sh
	/volumes/\*/dukui-run.sh*. What the system writes is gone when QEMU
	ends, so each run starts this way.

	*--no-open*
		Stops after the bundle is packed and its path printed. QEMU is
		not started.

	*--dry-run*
		Prints the *ob* command *dukui run* would run, and runs nothing.

# TESTS

*cargo test* in the app's folder runs the app's tests on the headless
engine, with no display. A test finds what a person sees, by role and
name, and drives it as a person would.

# EXIT STATUS

0
	The work was done, or the help was shown.

1
	The work failed: the folder is no app, is in no Dukovo tree, or
	could not be written. *dukui run* ends with the status of the *ob*
	that failed.

2
	The command line is wrong: no command, an unknown command or
	option, a missing or second name, or a language that is not
	written yet. The message says what to type instead, and the usage
	follows it.

# SEE ALSO

*dukovo*(1), *dukovo-sdk*(7), *ob*(1), *dukui-commands*(5),
*manifest.json*(5), *dukui-reserved*(7)
