bundle.toml(5) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

bundle.toml - what a developer writes about an app by hand

# SYNOPSIS

_bundle.toml_, beside the app's _Cargo.toml_

# DESCRIPTION

*dukovo pack* makes an app's _manifest.json_ (*manifest.json*(5)) from
_bundle.toml_, _Cargo.toml_ and what the built program says of itself
(ADR 1242). A developer writes only what nothing else says: who the app
is, what it may do and why. Its version, description, license and author
come from _Cargo.toml_, its commands from the _commands/_ folder, its
translations from _i18n/_, and no _manifest.json_ is written by hand.

The file is TOML. A key that does not belong in it is an error that names
the nearest one that does, and every error names its line, as *dukovo
check* prints it here:

```
error: `sumary` is not a key of bundle.toml
  bundle.toml:4    sumary = "Keeps your notes."
  Did you mean `summary`?
```

*dukovo check --fix* corrects a misspelled key. *ob app* reads the same file
for an app built in the tree.

# KEYS

*id* = _"reverse.dns.name"_
	The bundle's ID, such as _"org.example.notes"_: a domain its
	publisher holds, reversed, and the app's own name, in lowercase. Its
	last part names the app's program in the bundle and, unless
	*[commands]* says otherwise, its command. It may not be _dev_, which
	*bundle*(1) adds to the ID of an app that runs from a folder. Required.

*name* = _"Notes"_
	What people call the app. Required.

*icon* = _"name"_ | _"icon.svg"_
	The name of an icon of the system's set, such as
	_accessories-calculator_, or a file of the project: an SVG or a PNG
	image. A PNG icon needs Dukovo 1.1. Required, except for a bundle of
	files.

*sdk* = _"1.0"_
	The SDK the app is built with, which is the release of Dukovo it
	belongs to, or a beta of one: _"1.1-beta.1"_. The release becomes the
	manifest's *requires_os*, so that *bundle*(1) refuses to install the
	app on an older one.
	Required, except for an app that *ob app* builds in the tree.

*kind* = _"app"_ | _"command"_ | _"service"_ | _"files"_
	What the app is: _app_, the default, has windows and is started from
	the desktop; _command_ is a program of the terminal; _service_ runs
	in the background; _files_ has no program, only files for others.

*app* = _table_
	What a *kind* = _"app"_ says of how it is found and used:

	*keywords* = [_"word"_, ...]
		Words that people find the app by besides its name, when they
		type in the Super menu: at most 16 of at most 32
		characters.

	*terminal* = _true_ | _false_
		Whether the app works in a terminal too, as a game that plays
		in text where there is no desktop does; _false_ unless given.
		The app's name is a command either way, the last part of its
		ID, and its arguments and the terminal's standard input, output
		and error are the program's. With _true_, *display* is
		optional unless *permissions* says _need = "required"_, and
		where it is, the install sheet says that the app works in a
		terminal too.
		A program that may run with no desktop asks
		*dukui::can_show_windows* before it launches its window, and
		answers _--help_ without one: *dukovo check* tries that
		(*dukovo-check*(7)), and *dukovo run --text* runs it at your
		own terminal (*dukovo*(1)). A Dukovo whose *bundle* does not
		know the key refuses the bundle, as it refuses any manifest
		with a field it does not know.

```
[app]
keywords = ["snake", "maze"]
terminal = true
```

*short_name* = _"name"_
	What the names of the app's actions start with for AI clients, as in
	*manifest.json*(5).

*summary* = _"text"_
	What the app is, in one line. Without it, the first line of the
	package's *description* in _Cargo.toml_, or the name.

*description* = _"text"_
	What the app is, at more length.

*version* = _"1.0.0"_
	The bundle's version, for a bundle without a _Cargo.toml_. An app's
	version is its package's.

*publisher* = _"name"_
	Who publishes the app. Without it, the package's first author.

*publisher_url* = _"https://..."_
	The publisher's web address.

*homepage* = _"https://..."_
	The app's web page. Without it, the package's *homepage*.

*source* = _"https://..."_
	Where the app's source is.

*support* = _"https://..."_
	Where people ask for help.

*license* = _"SPDX expression"_
	The app's license. Without it, the package's *license*.

*permissions* = _table_
	What the app asks for, each with the reason people read when they are
	asked. See PERMISSIONS.

*data* = _table_
	What the app keeps: *settings*, *data* and *cache*, each _true_ or
	_false_. Without the table, an app keeps its settings.
	*skip_in_backup* lists folders of its data that can be made again, such
	as _"index"_, which backups leave out (*manifest.json*(5)).

*arguments_reach_data* = _true_ | _false_
	Whether what the app is run with can run code or reach its data, as
	in *manifest.json*(5).

*commands* = _table_
	The commands a *kind* = _"command"_ adds, each name with how it runs:
	_"sandbox"_ or _"your-access"_, or a table with *runs_with*. Without
	it, one command named after the ID's last part runs in the sandbox.
	No name may be that of a command of the system's own, such as _tar_: a
	Dukovo would not install the app.

*service* = _table_
	How a *kind* = _"service"_ runs: the settings *manifest.json*(5)
	gives a service (*name*, *arguments*, *environment*, *account*,
	*restart*, *limits*, *secrets*, *start*, *sockets*, *stop*,
	*backup*, *needs*, *requires*, *wants*, *after*, *give_up_after*,
	*ready*, *health*, *timer* and *logs*). The program is the app's own.

*files* = _table_
	*folders*, a list of folders of the project that go into the bundle as
	they are, such as _"sounds"_. A folder of the bundle that *dukovo*
	fills itself (_bin_, _resources_, _i18n_, _skills_ and _licenses_) is
	not one of them. A bundle of the kind *files* needs one with a file in
	it, or skills, or *fonts*.

*fonts* = _table_
	Fonts that a bundle of the kind *files* brings for every program of the
	computer. Its *folder* is the project's folder of them. See FONTS.

*opens* = _list_
	The kinds of files and links the app opens, as *manifest.json*(5)
	writes *entries.opens*. See FILES THE APP OPENS.

*types* = _list_
	The kinds of files the app brings that the system does not know, as
	*manifest.json*(5) writes *entries.types*.

*added_launchers* = _table_
	*arguments*, a list: what starts the app for a launcher that it added
	to the Super menu itself, as a browser does for each web app. One of
	them has _{id}_ where the launcher's ID goes. Each launcher is a
	person's to agree to (*dukovo-launchers*(7)):

	```
	[added_launchers]
	arguments = ["--open={id}"]
	```

*settings* = _list_
	The app's own pages in Settings. See PAGES IN SETTINGS.

*file_actions* = _list_
	Lines in the menu of files, as *manifest.json*(5) writes
	*entries.file_actions*.

*start* = _table_
	That the app can start when the person signs in (*entries.start*).

*search* = _table_
	That the app answers in the search (*entries.search*).

*notices* = _list_
	The app's kinds of notices (*entries.notices*).

*shortcuts* = _list_
	The keys it asks to have everywhere (*entries.shortcuts*). A command
	whose code says *global_shortcut* asks for its key without a line here,
	and the *name* of one that stands here is its command's label. These
	five are each written as *manifest.json*(5) writes them:

	```
	[[notices]]
	id = "done"
	name = "Export done"

	[[shortcuts]]
	command = "note.new"
	keys = "Ctrl+Alt+N"
	```

*actions* = _table_
	What the app offers AI clients that no command says: its
	*description* for the card that grants it, its *kinds* and the
	programs of it that are AI clients, *client*.

*provides* = _list_
	The interfaces the app offers other bundles, as *manifest.json*(5)
	writes them.

*uses* = _list_
	The interfaces of other bundles that the app uses, as
	*manifest.json*(5) writes them. *dukovo.web/1* is for an app that shows
	web pages (*bundle*(1), WEB PAGES).

*update* = _table_
	Where the app's own update feed is, as *manifest.json*(5) writes it,
	for an app whose feed something else than *dukovo* signs.

*publish* = _table_
	Where *dukovo publish* puts the app (PUBLISHING).

# PERMISSIONS

A permission is written under the system's name for it (the list is in
*manifest.json*(5)), with the reason people read:

```
[permissions]
notifications = "Reminds you of a note on its day."
network.outbound = "Syncs your notes."
```

A permission that takes more is a table with *why*, the reason; *need*,
_"required"_, the default, or _"optional"_; and what it takes, such as
*folders*, *ports* or *apps*:

```
[permissions]
"files.folder" = { why = "Saves your notes.", folders = { documents = "write" } }
network.listen = { why = "Shares a page.", ports = [8080] }
```

An app of windows is given *display* without asking for it. Adding a
permission in a new version asks the person again at the update.

# FONTS

A bundle of the kind *files* with a *[fonts]* table brings fonts that every
program sets text in (ADR 1313), for scripts or families that Dukovo has no
fonts of. The fonts of one app alone go into *[files]* instead, and the app
gives them to DukUI itself.

```
id = "org.example.fonts"
name = "Example Fonts"
summary = "Fonts for Arabic and Hebrew."
kind = "files"
version = "1.0.0"
license = "OFL-1.1"
sdk = "1.1"

[fonts]
folder = "fonts"
```

The folder, and the folders in it, hold font files that end in _.ttf_, _.otf_
or _.ttc_, and their licenses as files that end in _.txt_. *dukovo pack* writes
their index, _index_ in the folder (*dukovo-font-index*(5)); one that is there
already is left out. The bundle holds nothing else but its icon, _i18n_ and
_licenses_: no program, no permission, no data and no *[files]*.

The bounds are 2048 font files of at most 64 MiB each and 512 MiB together,
128 faces in one file and 4096 in all, and 100 characters for the name of a
family. A face has outlines (*glyf*, *CFF* or *CFF2*) and a character map for
Unicode, and no pictures of glyphs (*CBDT*, *sbix*). A glyph that is made of others
is at most 16 deep, has at most 65,535 points with all it is made of, and
reaches at most 64 ems from its origin. A color glyph has at most 16,384
paints. *dukovo check* says of each file what is wrong with it.

Such a bundle is installed for everyone on the computer, by an administrator:
*bundle install --for-everyone*. Bundles of fonts lie side by side. Where two have
a family of the same name, the image's comes first, and then that of the bundle
whose ID comes first.

# FILES THE APP OPENS

An app that says what it opens is there under *Open with*, and a person can
have it open such files always. It asks for no permission by that: it is
handed the files that a person opens with it, and no others.

```
[[opens]]
types = ["text/markdown", "text/plain"]
role = "edit"

[[opens]]
types = ["application/vnd.example.notebook"]
role = "edit"

[[types]]
type = "application/vnd.example.notebook"
words = "Notebook"
endings = ["notebook"]
```

# PAGES IN SETTINGS

Each *[[settings]]* is a page of the app's own under Apps > Installed apps in
Settings, at most 8 of them. It says which settings stand there and in what
order. What each setting can be, its range, its choices and what it is at first
come from the code's *#[derive(Settings)]*, by way of the _commands/_ folder
(*dukui-commands*(5)), and its words from the Fluent files:

```
[[settings]]
id = "general"
title = "General"
keys = ["# Reading", "wrap-lines", "zoom", "# Your notes", "note.export"]
steps = { zoom = 0.25 }
search = ["line length"]
```

*id*, *title*
	The page's ID, one word, and its title in English. No page has the name
	of one of the system's pages of safety, such as _Firewall_.

*icon*
	If wanted, the name of an icon of the system's set.

*model*
	The name of the file the settings are kept in, _name_ of
	*#[stored(name = ..)]*. An app with one model of settings need not say.

*keys*
	The rows, at most 200 on all pages together, headings among them. A
	setting is named by its field, in kebab case. Text after _#_ is a
	heading. A command's ID, which has a dot, is a button: the app comes in
	front, started if it does not run, and runs the command, which has no
	arguments.

*steps*
	What one press changes a number by, where that is not 1.

*search*
	At most 20 other words the page is found by.

A row is a *bool*, an integer of up to 32 bits, an *f32* or *f64* with a
*range*, a *String* or an enum of plain variants. A range is written with
numbers. A list, a date or a number of 64 bits has no row, and a model with
*#[stored(check = ..)]* no page: Settings would write what the check refuses.

Its words are Fluent messages. In English, a row has the label of its
command, _.title_ of it where the label is made with the value, and its
_.detail_ as a line below. Other languages add _settings-PAGE_ with the title,
its attribute _.search_ with the other words, commas between them, and
_settings-PAGE-HEADING_ with a heading, whose English text is written there in
lowercase with hyphens: _settings-general-your-notes_. What a language does not
say is shown in English.

# PUBLISHING

*dukovo publish* (*dukovo*(1)) asks where the app goes the first time, and
writes the answers here:

```
[publish]
to = "github"
address = "https://alex.example.org/notes/"
key = "RWS4kT9e2FqaQbVf0c6uYyq2mA3nqk1ZrQm0dS2Xb7YxQf9KpLhT8e3W"
```

*to*
	_"github"_, for the releases of the project's repository on GitHub and
	its site there, or the path of a folder that a web server serves, such
	as _"../site/notes"_, from the project's folder.

*address*
	Where people find it: the app's page, the file they install, and the
	feed their computers update from.

*key*
	The public half of the key that signs the app, its feed and every
	version after. *dukovo publish* signs with no other key.

*page*
	_false_ where *dukovo* is to make no page of the app, for a site that
	has one; the file and the feed are put there all the same.

The page is one file, _index.html_, with no script and nothing from
elsewhere, light or dark as the reader has it. It has the name, icon and
summary, the previews marked *#[dukui::preview(page)]*, up to four, what
the app may do with your reasons, what is new, every version and the key.
The words between are those of _page.md_ beside _bundle.toml_, which are
Markdown, or else the first paragraph of _README.md_.

The app updates from there, so the manifest's *update* is made of
*address* and *key*, and *update* has no place beside *publish*. Both are
in every version people have: move them only as *dukovo*(1) says.

# WHAT COMES FROM ELSEWHERE

The rest of the manifest has no key here:

- *manifest_version*, *architectures* and *programs* are made by the
  build.
- *runtime* names a runtime a bundle is run by, which a program built
  from Rust has none of.
- *requires_os* comes from *sdk*.
- *actions*, apart from the *[actions]* table, comes from the
  _commands/_ and _skills/_ folders (*dukui-commands*(5)).
- *translations* comes from the Fluent files of _i18n/_: the messages
  _app-name_, _app-summary_ and _app-description_, and for each
  permission _permission-_ with its name, its dots as hyphens, such as
  _permission-network-outbound_. _file-action-ID_ and _notice-ID_ name the
  app's *file_actions* and *notices*, and PAGES IN SETTINGS has the rest.
- The licenses of the crates the program is made of, and of the standard
  library and the C library in it, go into the bundle as
  _licenses/third-party.txt_.

# EXAMPLE

```
id = "org.example.notes"
name = "Notes"
icon = "accessories-text-editor"
sdk = "1.0"

[permissions]
notifications = "Reminds you of a note on its day."
```

# SEE ALSO

*manifest.json*(5), *bundle*(1), *ob*(1), *dukui-commands*(5),
*dukovo-launchers*(7)
