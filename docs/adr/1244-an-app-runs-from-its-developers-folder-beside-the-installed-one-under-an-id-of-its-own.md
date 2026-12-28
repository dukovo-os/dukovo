<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1244. An app runs from its developer's folder, beside the installed one and under an ID of its own

- Status: Accepted
- Date: 2026-12-23

## Context

Every bundle that runs is installed first: bundled checks it, seals its
folder as root's and records the hash of its signed list, and `bundle
run` checks the folder against that record (ADRs 0223 and 0225). Whoever
builds an app would have to pack and install it at each change. The build
would also take the place of the app they use every day, with its data
and with what they said of its permissions (ADR 0224).

A folder that a person builds in cannot be sealed. It is theirs, and any
program they run with their own access can change it at any time.

## Decision

- **`bundle develop FOLDER` runs the app in a folder.** The client sends
  bundled the folder, open, and its path. bundled opens the path itself,
  through no link, and goes on only when both are one folder, so that no
  program names a folder it cannot open. A program inside an app's sandbox
  cannot ask. Nobody needs an administrator for it.
- **The folder is held to what an install holds an archive to.** The
  folder and all in it belong to the person and may be changed by nobody
  else. It has a list of its files, signed, and holds those files and no
  others, each with its hash: no link, device, pipe, socket or set-ID
  program, and no more files or folders than an install takes. The
  manifest is valid for this release, and none of its commands or services
  is another bundle's or the system's.
- **The key is the person's own**: the developer key of this computer or a
  key they added (ADR 1252). A key that a catalog or an installed app
  brings runs no folder.
- **The app has the ID of its manifest with `.dev` behind it.** The
  manifest in the folder keeps the real ID. bundled and the app's runner
  add the ending before anything else goes by the ID, so all that is kept
  by it is the developed app's own: its data and their copies, its `/tmp`,
  its keyring, its answers, its place on the desktop, its sockets, its
  notifications and its history. It neither sees nor replaces what the
  installed app has. An ID that ends in `.dev` is refused by `bundle new`,
  `bundle check`, an install and a catalog's index, and an app that asks
  for the data of its own release with `files.app-data` is refused.
- **A package that somebody else made has another ending, `.dev-package`,**
  and `dukovo run FILE.dkv` runs one so: unpacked, signed again with the
  developer's key, which stands for "this person runs it" and not for who
  made it. It never has what the person's own build of that ID keeps. Each
  `bundle develop --package` begins with no data, no `/tmp`, no add-ons, no
  answers and none of the files that a package was handed before (ADR 1225):
  a package starts with nothing that another left. So bundled forgets the one
  before it, ends it and removes what it left, and only then is there another
  to start; where something cannot be removed there is none. From then on only
  the package with that very list starts from the folder: one that is put in
  its place is another, which `bundle develop --package` runs. Its keyring entries (ADR 0396) have the
  hash of its list behind the ID, so another package finds none of them. The
  question for a permission says that somebody else made it, and no such
  package runs under the ID of its release.
- **`--release-id` keeps the real ID, on a test machine alone**: a system
  whose image has `/system/resources/test-machine`, as no release has.
  It is how a move of data from one version to the next is tried.
- **Every start is checked, twice.** bundled keeps the folder's path, key,
  version and list in a file of its own, `developed`. At each start it
  makes every check again and gives the runner the key and the hash of the
  list it found then. The runner opens the folder itself, through no link,
  makes the same checks against both, and gives the app the descriptor it
  checked, attached read-only at `~/applications/NAME-dev`. Another folder
  put in its place meanwhile is thus not run.
- **What a check does not hold is that the folder stays as it is.** What
  may change the person's files there can change one after the check, while
  the app runs. A program with the person's access gains nothing by it: it
  can sign another build as well, as the developer key is the person's file
  too. An app of theirs that was given the folder gains the rights of the
  `.dev` app, or for a command that runs with the person's access, which is
  started by its path, theirs. It could have had both from the source that
  the person builds there.
- **`bundle develop` ends the build before.** What runs of the app from its
  folder has ended before the next build starts or its data is emptied, as
  an app with one window would hand what opens it to the build before. A
  build that is refused ends nothing. bundled follows no command that runs
  with the person's access, so none of those is ended.
- **Its answers are kept from build to build, but for those that watch or
  stand in for the person.** Camera, microphone, location, the screen's
  picture and typing for others are asked anew after each sign-in for an
  app from a folder, because a lasting yes to one build would be one to
  whatever is put in its place. The system has none of these permissions
  yet; the list of their names and the place where it is asked are in
  bundled's `develop`, so that each is held to it from its first day.
- **It is listed with its folder.** `bundle list` and `info` say
  "(developing)" and the folder, and the JSON the desktop reads has it in
  `developed`. `bundle remove ID` ends what runs of it, takes its data,
  its answers and the record, and leaves the folder. An app whose folder
  is gone stays listed as gone until it is removed and is not offered to
  start. No command is linked for it, and no update, hold or rollback ever
  reaches it.
- **It is offered for the files and links it opens, and opens none by
  itself** (ADR 0760): "Open with" and `open --with` have it after every
  installed app, with its mark. It is refused as anybody's choice, since
  another build may be there the next time.
- **Its services run in the terminal,** by name with `--command`, for the
  person alone and until Ctrl+C. Spark hears nothing of them.
- **A managed account asks as for an install** (ADR 1113), at each
  `bundle develop`, with the ID that has the ending and the key.
- **An administrator turns it off** with `develop = false` in
  `/system/settings/bundled.toml`. Settings that do not read turn it off
  too, since they may be the ones that say so.
- **`--news` writes what happens as lines of JSON** for the developer's
  tools: that the app runs, what it writes, and how and why it ended. When
  the client is asked to end, or nobody reads the news any more, the app is
  sent SIGTERM and is killed five seconds later. The exit status is the
  app's.
- **An app started over SSH shows on the screen its person is signed in
  at.** When they are signed in at none, an app that needs a screen does not
  start, and the reason says what to do.

## Alternatives

- **An install at each build, under a second ID.** Each build would be
  copied and sealed, its links and its sheet made again, and an app a
  person works on would need a yes each time or a rule that says yes for
  them.
- **The folder copied and sealed before it runs.** What runs could not
  change. It would cost a copy of the whole app at each start, for a guard
  against programs that can sign another build themselves.
- **The app run by the client, with the client's word for the checks.** No
  daemon would be needed, but the client is a program of the person's, and
  what holds an app's data and answers apart cannot go by its word.
- **The real ID, with the installed app set aside.** The app in use would
  be gone while its next version is written, and a fault in that version
  would be a fault in the data of the one in use.

## Consequences

- A build runs a moment after it is made. A start reads every file of the
  folder twice, which takes a time in line with the size of the app.
- An app that finds its own ID in its environment or by its data folder's
  name sees one that ends in `.dev` or `.dev-package`.
- A person runs at most 64 apps from folders.
- bundled opens folders of people's at its own access. It does so without
  the registry's lock, so a file system that never answers stops the
  request that asked and no other. That request keeps one of the 16
  connections that all people's programs share.
- The file `developed` in `/system/state/bundled` outlives the removal of
  every app (ADR
  [0591](0591-removing-a-bundle-leaves-only-its-data-and-its-services-accounts-come-back-to-it.md)).
- The boot test `sdk-develop` runs an app from its folder beside the
  installed one, and holds the refusals.
