<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Bundles and permissions

This chapter describes apps on Dukovo: how they are installed, from a
catalog or from a file, what they may do, and how they update and go
back. An app, a command-line tool or a service comes as a bundle: one
`.dkv` file, signed by its publisher, which the `bundle` command
installs, sealed and apart from the system. The full references are
bundle(1), bundled(8), manifest.json(5) and service.toml(5).

## What works

- **Installing from a catalog**, by the bundle's ID, with `bundle
  search` to find it; the catalog is a signed repository that vouches
  for each file it lists
  ([ADR 0383](https://github.com/dukovo-os/dukovo/blob/main/docs/adr/0383-bundled-installs-from-the-catalogs-an-administrator-trusts.md)),
  and may vouch for an app's publisher as well, so that no other key
  holds its ID
  ([ADR 0592](https://github.com/dukovo-os/dukovo/blob/main/docs/adr/0592-a-catalog-that-vouches-for-an-apps-publisher-may-take-its-id-and-a-publisher-may-move-its-app-to-a-new-key.md)).
- **Installing from a file**, signed by a key this computer may not
  know, after a warning
  ([ADR 0223](https://github.com/dukovo-os/dukovo/blob/main/docs/adr/0223-bundled-installs-seals-and-removes-bundles.md)),
  and a file with no signature only when you say so
  ([ADR 0391](https://github.com/dukovo-os/dukovo/blob/main/docs/adr/0391-an-unsigned-bundle-installs-only-with-an-override-that-signs-it-here.md)).
- **Permissions you give**, asked on the console's bottom line, which
  no program can draw or answer, and taken back at any time
  ([ADR 0224](https://github.com/dukovo-os/dukovo/blob/main/docs/adr/0224-grants-and-the-trusted-permission-prompt.md)).
- **A sandbox for each app**, which sees its own folders and what you
  gave it, and nothing else
  ([ADR 0225](https://github.com/dukovo-os/dukovo/blob/main/docs/adr/0225-bundles-run-in-a-sandbox-of-their-own.md)).
- **Its own secrets**, in its part of your keyring, and all of your
  keyring only when you give it `keyring.shared`
  ([ADR 0396](https://github.com/dukovo-os/dukovo/blob/main/docs/adr/0396-an-app-in-a-sandbox-reaches-its-own-keyring-entries-alone.md),
  [Your keyring](keyring.md)).
- **Updates, going back and holding**, with the app's data kept from
  before each update
  ([ADR 0384](https://github.com/dukovo-os/dukovo/blob/main/docs/adr/0384-bundles-update-from-their-catalog-go-back-and-hold.md)).
- **Several major versions side by side**, such as Node.js 20 and 22,
  each with its own add-ons
  ([ADR 0387](https://github.com/dukovo-os/dukovo/blob/main/docs/adr/0387-a-bundles-line-keeps-its-major-versions-side-by-side.md),
  [ADR 0388](https://github.com/dukovo-os/dukovo/blob/main/docs/adr/0388-a-lines-add-ons-are-each-persons-and-run-on-it.md)).
- **Known flaws**, which the catalog lists for each bundle and the
  daily check reads for what is installed
  ([ADR 0389](https://github.com/dukovo-os/dukovo/blob/main/docs/adr/0389-a-catalog-lists-its-bundles-known-flaws-which-the-daily-check-reads.md)).
- **Services**, which a bundle may run for everyone, under accounts of
  their own, and whose updates prove themselves or go back
  ([ADR 0385](https://github.com/dukovo-os/dukovo/blob/main/docs/adr/0385-a-bundles-services-run-as-accounts-of-their-own.md),
  [ADR 0386](https://github.com/dukovo-os/dukovo/blob/main/docs/adr/0386-a-service-bundles-update-proves-itself-or-goes-back-with-its-data.md)).
- **A feed of its own** for a bundle no catalog lists, so that it
  updates too
  ([ADR 0390](https://github.com/dukovo-os/dukovo/blob/main/docs/adr/0390-a-bundle-from-no-catalog-updates-from-a-feed-its-publisher-signs.md)).

Apps live outside `/system`: yours in `~/applications`, everyone's in
`/applications`. Updating an app never touches the system, and updating
the system never touches an app.

An app's folders are named by the last part of its ID: `org.example.notes`
is in `/applications/notes` and finds its data at `~/app-data/notes`; a
line adds its number, `node@24`. When another app has the name already,
the next gets `-2`, `-3` and on, so `org.example.linux` is `linux-2`
(`add-ons`, `commands` and `linux` are never a name). An app keeps its name
for good, whoever installs it and wherever. A folder made before names
keeps its ID as its name until the machine moves it, and a link from the
old name leads to the new. The `bundle` commands still take the ID.

## Installing from a catalog

Dukovo comes with its own catalog, `dukovo`. Search it by any words of
a bundle's ID or name, then install by the ID:

```
$ bundle search ripgrep
ID                            VERSION  CATALOG  FLAWS  NAME
io.github.burntsushi.ripgrep  15.2.0   dukovo   none   ripgrep
$ bundle install io.github.burntsushi.ripgrep
```

bundle shows the install sheet before anything is installed: what the
bundle is and who publishes it, which catalog lists it, its size, the
permissions it asks for in plain words, its commands, and its known
flaws. It then asks `Install it? [y/N]`; `--yes` answers for scripts.
Installed, the bundle is sealed, root's and read-only, so nothing
changes it, and its commands are on your `PATH` at once: `rg` runs
ripgrep. Nothing is added to your shell's profile, and no environment
variable is set for everyone.

`bundle install` installs for you alone. An administrator installs for
everyone through elevate, `elevate bundle install --for-everyone ID`.
`bundle list` lists what you can run, yours and everyone's, and `bundle
info ID` shows a bundle's sheet again, with what you said of its
permissions.

To read a sheet before you decide, `bundle sheet ID` shows what an install
would show and installs nothing. bundle fetches the newest version, checks it
as an install does, and unpacks it only in a folder of your own, which it
removes; anyone may run it, also someone who may not install the bundle, and its
last line says *It would not install* and why when bundle would refuse the file.
bundle keeps the one download it read last, so the install that follows does not
fetch it again, and `--sha256` makes the install take that file and no other:

```
$ bundle sheet io.github.burntsushi.ripgrep --json | jq -r .sha256
3f1c...
$ elevate bundle install io.github.burntsushi.ripgrep --for-everyone --sha256 3f1c...
```

When the catalog lists another file by then, most often a newer version, nothing
is fetched or installed and bundle says so ([APP-102](../../errors/APP-102.md));
read the sheet again, which shows what the new file asks for. `bundle search
--json` prints the search as one line of JSON, lists every bundle the catalogs
list when it has no word, and names each catalog it could not read and why. The
web console's Add an app page is made of these three (see [Add an
app](web-console.md#add-an-app)).

An administrator can add other catalogs, each with the first root its
publisher gives, which every file the catalog serves is checked
against:

```
$ elevate bundle catalog add example https://apps.example.org/ example-root.json
$ bundle catalog
```

`bundle install ID --from example` takes a bundle from that catalog
when several list it. Once a bundle is installed from a catalog, its ID
installs only from that catalog's files, whoever offers another.

A catalog can also vouch for the publisher of an app, and Dukovo's does
for each app built from its own ports. Then a file of that app's ID from
any other key is refused, so a file someone installed first cannot keep
the real app out. If you already installed such a file, the sheet of the
real app warns you:

```
$ bundle install org.example.notes
Notes 2.0.0, for yourself
  org.example.notes, by Example, Inc.
  Signed by key RW…
  From catalog dukovo, which this computer trusts: it lists this very
  file and vouches for the publisher of org.example.notes.
  Warning: org.example.notes has been the app of key RW…
  here since 2026-11-01, a key the catalog does not vouch for.
  Installing this replaces that app: it is removed, and its data
  is set aside, not deleted. From now on only catalog dukovo
  may install org.example.notes.
```

On a yes, the old app is removed, and what it kept is moved, not
deleted: your data of it and its copies go to `.set-aside/NAME-DAY/`,
beside what your other apps keep ([What an app
keeps](#what-an-app-keeps)), as `data` and `snapshots`, where an
administrator can read them or move them back. An app installed for
everyone is replaced only by an administrator, with `--for-everyone`, and
each person's data of it and that of its services (`/shared/services/ID`)
is set aside the same way, in a `.set-aside` folder beside it. What you
allowed the old app is forgotten, and the new one asks again.

## Installing from a file

A `.dkv` file from a website or a friend installs too:

```
$ bundle install notes-1.0.0.dkv
```

When no catalog this computer trusts lists the file, the sheet says so,
and warns when the key that signed it is new here: the publisher's
name on the sheet is then its own word, which nothing has checked.
Install only what you trust. From then on, only that key may install
that ID, so another publisher cannot replace the app with one of their
own.

A publisher who changes its key says so in a `rollover` file, signed by
the old key, which goes in the bundle's folder before it is signed with
the new one (`bundle key rollover`, see bundle(1)). Installing that
bundle shows `A new key for` the app, with the old key and the day the
publisher moved it. What you allowed the app moves to the new key, and
from then on a file the old key signs is refused.

A file with no signature at all is refused: nothing says who made it,
or that it is as they made it. If you trust where it came from, install
it anyway with `--unsigned`, which you give for each such file:

```
$ bundle install --unsigned notes.dkv
notes.dkv is not signed: no publisher vouches for it, so nothing says who made it, or that it is as they made it.
signed here by your developer key RW…, which only this computer trusts, to install it; a later version of it needs --unsigned too
```

bundle signs a copy with your developer key and installs that, as your
own build. A file whose signature is there but fails is never
installed: someone changed it after it was signed.

## Permissions

An app runs in a sandbox of its own: it sees the system's programs and
libraries, read-only, its own folder of data, and only
what you give it. It cannot see your files, other apps' data, or the
network unless it asks and you agree.

A permission is asked about the first time the app needs it, on the
console's bottom line, which only the console draws:

```
 [permission] Notes (org.example.notes) asks to: use your documents folder, to read and change it      O: once    A: always    D: don't allow
```

`O` allows it this time, `A` from now on, and `D` not. A permission that
reaches much, such as all of your files or what another app keeps, is marked
`[warning]`. Some permissions, such as connecting to the internet, are
given at install, where the sheet names them, unless you take them back.

An app with all of your files, such as a backup, can also change what starts
with your terminal, as your shell's start-up files are among them. It reads
the desktop's settings and the launchers you made, and cannot write them, so
that nothing of its own starts outside its sandbox when you press a button
of the taskbar.

```
$ bundle revoke org.example.notes files.folder
$ bundle grant org.example.notes files.folder documents=read
```

`bundle revoke` takes a permission away at once, stopping the app if it
holds it now. `bundle grant` gives one back, or gives less than the app
asks, such as your documents to read only; it asks you on the console
first, so no program can give itself anything. Settings does both with a
check box: under Privacy and security > Permissions for all apps by kind,
and on the page of each app.

Where there is no screen to ask on, such as over SSH, the web console can allow
what an app asks on first use or with a warning (see
[Allowing an app](web-console.md#allowing-an-app)).

Command-line tools such as ripgrep run with your own access, as on
Linux, because searching your files is their job. The sheet says so
plainly, and the first run of such a command asks, with a warning,
whether it may.

## What an app keeps

An app keeps its settings and data in a folder of its own, which it finds
at `~/app-data/NAME`. The folder is not in your home: it is
`/users/.app-data/NUMBER/NAME`, with the number of your account, and only
an administrator opens the folders above it. So what your mail or your
browser keeps is read by no other program of yours: not by another app, by
a script you copied from a web page, or by an app you gave all of your
files. The app itself reaches it, and so does an app you let read that
app's data, a permission of its own that is asked with a warning.

When you want a command of your own to read it, to search your notes or to
copy them out, say so with `bundle data`, in a terminal window of your
desktop:

```
$ bundle data notes -- grep -ri dentist ~/app-data/notes
$ bundle data notes -- cp -r ~/app-data/notes ~/documents/notes-copy
```

A card shows the whole command and asks whether it may. The command runs
once you say yes, and finds the data at `~/app-data/notes`, to read only.
With `--change` before the `--` it may change the data, and the card says
so; with `--snapshot NAME` it reads the data as a snapshot has it. Each run
asks, and only that command has the data, not the program that asked for
it. A script or an AI client that runs `bundle data` has you asked in the
same way, and the card says which program it is. So read the command
before you say yes: a script that it names does whatever is in that file.

Some apps show or change what they keep when they are run with arguments,
as one with an export command does. When a program runs such an app with
arguments, a card asks you first, once for each program. The line you type
yourself asks nothing.

No card shows over SSH, at a text console or in a scheduled job, so there
both are refused. An administrator looks at the data with `elevate`, and
brings back an older state of it from a snapshot:

```
$ elevate ls -l --app /users/.app-data/$(id -u)
$ elevate snap restore --from 2026-11-11-0300 --beside "Nov 11" /users/.app-data/$(id -u)/notes
```

It is in the same filesystem as the homes, so snapshots and backups of
`/users` hold it. Snapshots and backups made before the data was moved out
of your home hold it there, open to your own programs, until they are
pruned.

Two things are not covered. Any program of yours may start an app and read
what it writes, so a command that prints what it keeps prints it for all of
them. And a command that runs with your own access, or a program you run
with `linux run`, keeps its settings in your home, as any program of yours
does.

## Updates

```
$ bundle update --check
$ bundle update
```

`bundle update` updates your bundles, or the ones named, each from the
catalog it came from. A new version that asks for no more than the one
before installs without a question; one that asks for more shows its
sheet, with what is new marked, and waits for your yes. A new version
never gains a permission silently.

A new version may need a newer Dukovo than the one that runs. It is then
refused, the version you have stays, and the other updates go on: update the
system ([Updates](updates.md)), then run `bundle update` again.

Bundles update only when you run `bundle update`, unless you turn on
updating by themselves, which runs daily:

```
$ bundle update --automatic on
```

An update that asks for more still waits for you then, and `bundle
history` says so.

A catalog may send a new version out in waves, as Dukovo's own releases
go out: its canary computers take it first, and the rest over the
following week, each by a number it draws and keeps to itself (ADR
0544). If something goes wrong, the catalog pauses the waves, as does a
canary that reports a failure or goes quiet (ADR 0533), and the
computers not reached yet wait. `bundle update` with no name, and
updating by themselves, leave such an update until your computer's wave
opens, and `bundle update --check` says on which day, and why the waves
are held:

```
$ bundle update --check
org.example.notes 2.1.0 reaches machines in waves; this machine's opens on day 3
  `bundle update org.example.notes` takes it now
0 to update, 0 up to date, 1 waiting for their wave
```

Naming the bundle, `bundle update org.example.notes`, takes it at once.
So does an update that ends a high or critical known flaw of the version
you run: a flawed version does not wait a week for its fix.

The version an update replaced is kept, sealed, to go back to:

```
$ bundle rollback org.example.notes
```

Going back holds the bundle at that version, so no update undoes it;
`bundle unhold` lets it update again, and `bundle hold` holds one
yourself. `bundle hold --why TEXT` keeps a reason with the hold, one line of
up to 200 characters, which `bundle list` shows to everyone who can run the
bundle, so it is not for what should stay private. The first time a new version
runs, bundle keeps a copy of the
app's data as the old version left it, for 30 days; going back puts that
copy back. `bundle history` shows each install, update, going back,
hold and removal, and who asked.

### A version that was pulled

A catalog, or the feed of an app that comes from no catalog, can pull a
version it listed: as *broken* when it does not work as it should, or as
*malicious* when it does harm. The version stays in the catalog, so every
computer learns of it, keeps that for good, and never installs, updates
to or goes back to it ([ADR 0593](https://github.com/dukovo-os/dukovo/blob/main/docs/adr/0593-a-catalog-or-a-bundles-feed-may-withdraw-a-version-and-machines-leave-it.md)).
`bundle install` of its file says who pulled it, when, and why.

If you run a pulled version, your computer leaves it at once, without
waiting for its wave:

- A broken one goes back to the version kept beside it, with the data that
  version left. With none kept, it keeps running, and the next good
  version, a newer one, is taken as soon as it is out: by itself on a
  computer that updates by itself, else when you run `bundle update`.
- A malicious one is stopped first. Its services stop, the programs of
  it that run are ended, with `bundle: org.example.notes was stopped:
  WHY` on their terminal, and nothing can start it: its commands say
  why. Its data stays. Your computer then goes back as for a broken one; with no
  good version kept, the app stays installed and stopped, and `bundle
  list` says "stopped by catalog dukovo: WHY". Remove it, or run `bundle
  update org.example.notes` for a version that was fixed.

An app you hold goes back, or is stopped, all the same, and stays held: the
next good version waits for you. `bundle history` says "was withdrawn", and
you get a notice at your next sign-in.

An update that would restart an app's services in the middle of the day can wait
for the night: `elevate bundle update ID --for-everyone --tonight` installs it in
the hour before the restart time of `updates.toml`, or between 2:00 and 3:00 AM
without one, and `--not-tonight` takes it off again. A computer that was off
through the window installs nothing in the day, and the request waits for the next
one. The web console has the same as **Tonight** and a reason on **Hold** (see
[Apps](web-console.md#apps)).

## Known flaws

The catalog's server checks the parts each bundle is built from, which
the bundle lists in its SBOM, against the published advisories of known
vulnerabilities, every day. `bundle search` and `bundle list` show what
it found in the FLAWS column, such as `2, high`, and the sheet and
`bundle info` name each advisory, the part it is in and the version that
fixes it. Each day bundled reads it again for what is installed and
writes what changed in the history. The sign-in screen lists the
installed versions with known flaws until they are updated, and a notice
says so when the list changes. Nothing is removed or blocked: whether to
update, go back or remove is yours.

## Several versions side by side

A bundle with a line, such as Node.js 22, installs beside its other
lines as a bundle of its own, `org.nodejs.node@22`, and updates only
within that line. When several lines add the same command, the one that
runs is the line a project asks for, in a file such as `.nvmrc` from
the working folder up; then your default, set with `bundle default node
22`; then the newest. `node-22` always runs line 22.

What a line's package manager installs, such as `npm install -g`, goes
into your own add-ons folder for that line, `~/applications/add-ons`,
with no elevate, and its commands join your `PATH` until you remove them
or the line.

## Services

A bundle may run services, such as a web server or a database. It
installs only for everyone, through elevate, and each service runs
under an account of its own, made for it, whose data folder in
`/shared/services` is that account's alone. Spark starts them, at boot
or when enabled, and starts them again when they crash. Your own
permissions never reach a service.

An update stops the services, keeps a copy of their data, and starts
the new version. If a service does not answer its health check within
60 seconds, the update goes back by itself, with the data as it was, and
holds the bundle. An update never asks about settings an administrator
changed: their file stays, and the new default goes beside it as
`NAME.toml.default`, which `service check` compares. Changes kept in
`settings.d/NAME.toml` are never touched.

## Removing

```
$ bundle remove org.example.notes
```

Removing asks whether to delete the app's settings and data too, which
then go to the Trash; `--keep-data` keeps them for a later version from
the same publisher, and `--purge` deletes them. Its commands go with
it.

An app with services is removed for everyone, with `elevate bundle
remove --for-everyone ID`. Its services stop and their accounts go; only
the data they wrote, in `/shared/services/ID`, stays, and installing the
app again hands it back to the new accounts. `--purge` deletes that data
too. Besides what an app wrote, a removal leaves only the records that
outlive it: the history, the publisher's key the ID is bound to, the
audit log, and the retired account numbers.

## For publishers

`bundle new ID` starts a bundle and makes your developer key, which
signs your own builds: they install on your computer with no warning,
and on others after the warning for a key they do not know. `bundle
check`, `bundle sign` and `bundle pack` check, sign and pack it into its
`.dkv` file; bundle(1) has the steps, and manifest.json(5) the
manifest.

A bundle's manifest names how its apps show on the desktop in
`entries.launchers`: a name, an icon, words to find it by and tasks. A
bundle that shows windows and names none still has one, made from its
first program. launchers(5) has the keys.

`entries` also says what an app adds to the system, all of it in the signed
manifest so that it is known before the install: lines in the menu of files,
a start at sign-in, answers in the search, kinds of notices and keys that
work everywhere (`bundle.toml`(5)), and its pages in Settings as rows of
facts (manifest.json(5)). Settings draws those pages under Apps > Installed
apps and has bundled write what the person changes (`bundled`(8)). The page
of the app there also has the start at sign-in and the keys, both off until
the person turns them on, and the kinds of notices, each of which can be
turned off by itself. Its lines stand in the menu of the files that they are
for, in Atlas and on the desktop. The sheet before an install says all of it.
Nothing acts on the answers in the search yet.

A bundle no catalog lists can still update by itself: name a feed in
its manifest's `update`, with the key it is rooted in, and sign the feed
with `bundle feed FOLDER FILE.dkv` each time you publish, and at least
once a month, then serve `FOLDER/site` at that address. The feed is a
small repository signed as a catalog is, so computers that installed the
bundle refuse an old feed served again, one past its time, and any file
other than the one you signed.
