<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1099. App data leaves the home, and bundled hands it to each app

- Status: Accepted; a command of the person's reaches an app's data after their yes on a card, and so does an app's own run with arguments that reach it (amended 2026-12-23; see Decision); `~/app-data` is read alone by an app with `files.home`, but for its own folder there, and by a box (2026-12-29; see Decision)
- Date: 2026-12-23

## Context

What an app kept was in `~/app-data/NAME`, in its person's home and with
their modes (ADRs 0225 and 0930). An app's sandbox shows it no other app's
folder, but any program outside a sandbox read and changed all of them: a
script from a web page, a build's helper, a tool that runs with the person's
access, and an app that was given all of the person's files (`files.home`).

The service that lets AI clients use a person's apps (section 43 of the
DukUI design) asks the person before a client may read what an app shows. A
client that can open the app's folder needs no answer. So the data has to be
where the person's own programs do not reach it, by the ways round a rule
about paths too: the home, a view of a program's own making, `..` from a
folder it was given, a snapshot, a backup that is put back, a share over the
network.

ADR 1098 has authd start each app and open a connection to bundled that
proves which app a run is of. What proves the app can carry its folder.

## Decision

- **The place** is `/users/.app-data/NUMBER/NAME`, with NUMBER the person's
  and NAME the app's folder name (ADR 0930). `/users/.app-data` and `NUMBER`
  are root's, mode 0700, and `NAME` is the person's, mode 0700. The copies
  of each version (ADR 0384) are in `NUMBER/.snapshots`, and what is set
  aside (ADR 0592) in `NUMBER/.set-aside`. No program of the person's walks
  into it, whatever view it is in, since it is the modes that refuse it and
  not the view. It is named by the number, so an account that is renamed
  keeps it.
- **In the homes' subvolume.** Snapshots, backups and an installation that
  keeps the homes hold it with no rule of their own, and its folders keep
  root's mode in each. No account's name begins with a dot, as
  `/users/.wiping` and `/users/.removed` rely on already.
- **bundled hands each run its folder.** Once a runner knows which bundle
  it runs, it asks for the folders on the run's connection, once. bundled
  makes the app's own when it is missing, keeps or brings back the copy
  that the version that runs calls for, which the runner did before, and
  sends the folder open. The runner attaches it at `~/app-data/NAME` in the
  app's view, or in a Linux program's, so an app sees no change. The app
  does not start when it cannot be given its folder.
- **Opened as the person.** A view takes only what acts for its own
  account, and only authd gives a capability another name (ADR 0214). So
  authd sends the file tree with each run it tells bundled of, opened for
  the person and their groups, with root's right to pass a folder's mode.
  bundled opens the folder through it and gives up that right on what it
  hands over. The runner holds the folder and no way up from it: `..` leads
  to a folder the person may not enter.
- **Another app's data needs `files.app-data`,** which names the apps.
  bundled hands those folders over, opened to read alone, when the app's
  sealed manifest names them and the person has not refused. `files.home`
  alone gives none, and the question about it no longer says that it does.
- **A command gets it after a yes on a card.** `bundle data APP -- COMMAND`
  runs one command that finds the folder at `~/app-data/NAME`: to read, to
  change with `--change`, or as a snapshot has it. The card is that of the
  service for AI clients (section 43 of the DukUI design), which names the
  program that asks from its lineage (ADR 1097) and shows the whole command
  and its folder. Each run asks, a typed one too, and no answer is kept.
  Refusals and pauses count as for the service's other cards.
- **The folder goes past the program that asks.** Whoever makes a process
  keeps every right to it, so neither the program that asks nor the `bundle`
  and `actions` it runs could hold the folder or be believed about what
  runs. authd starts a runner for the command, as it does for an app. The
  runner tells bundled the words that it is about to run, and waits. The
  asker carries a number and nothing else to the service, which has the
  words from bundled, shows them, and says the yes to bundled on the
  connection that authd opened for it. bundled then hands the folder to the
  runner on the run's own connection. To read, the folder comes without the
  right to write, which its holder cannot add. The command starts in a view
  of its own with that folder in it, below the runner, where no other
  program of the person's has a right to it. bundled holds the run, so what
  is wrong or missing on any other way leaves it with nothing.
- **An app whose arguments reach its data** says so with
  `arguments_reach_data` (ADR 1044). When a program runs it with arguments,
  bundled holds the run in the same way until the person allowed them. That
  yes holds for the app and that program until the program ends, since a
  script that calls an app a hundred times is one thing to a person. A line
  that nukesh vouches for as typed needs no card: it says itself what the
  card would. Root's runs are not asked about, and the desktop's are no
  program's.
- **Where no card can show, both are refused:** in a session outside the
  desktop, also where the person lets AI clients in from there, in a job,
  and without the service. The message names `elevate`.
- **What is in the homes moves.** bundled moves an account's data as it
  starts, as the person signs in, which authd tells it of (`home`), for a
  home that is there only then, and an app's as it first runs, for a system
  installed again over homes it found. It opens each folder one part at a
  time, never through a link, and takes only the person's own. It is a
  rename within one subvolume, to a name of its own beside the apps' folders,
  where the person's programs cannot open it any more. Only then does bundled
  look for what a rename leaves a way to the data by: a program of the
  person's that runs, which may have a file of it open, or a second name of a
  file. With neither, the folder gets the app's name. With one, a copy does,
  and the folder is removed. When the home is on another disk the folder is
  copied, and the one in the home removed after the whole copy is on the disk.
  A copy keeps links byte for byte, access lists and extended attributes, but
  for file capabilities. What stands in the new place already is the app's,
  and is kept, with what the home had set aside beside it. No sign-in waits
  for a move, and a run waits for its own app's alone.
- **`~/app-data/linux` stays,** with whatever else in `~/app-data` is no
  app's. The programs that `linux run` starts are no bundles, and nothing
  proves which one asks. A home has no `app-data` of its own from the start
  any more.
- **No app puts a folder there for another's first run.** bundled takes what
  the home has at an app's name for that app's data, so whoever makes that
  folder chooses what the app starts with. In the view of an app with
  `files.home`, and in a box, `~/app-data` is therefore a place of ADR 1214, to
  read alone, with the app's own folder on top. docd holds it too in a folder
  that the person hands an app. The person's own programs outside a sandbox
  still can, as they can change all else that is the person's.
- **Under the two-version rule** (ADR 0454). A release before this one finds
  data in the homes alone, and an update may go back to it (ADR 0450). So
  bundled moves data only when the system in the other slot ships the mark
  `resources/bundled/app-data`, or there is none. Until then it hands each
  app its folder in the home. An account whose data is out keeps it there.
  The answer is given once for each start of the machine and kept in
  `/system/live`. An update changes it, and apps outlive bundled: decided
  anew as bundled starts again, it would move a folder out from under an app
  that writes to it. An answer that is lost means the homes, where nothing
  moves.
- **Going back to an older version is noted before it is done.** The copy of
  that version and the data change places (ADR 0384) by two renames. The
  version that comes back is written to `.exchange` beside the copies first,
  and that file becomes `.ran` last, so that a full disk stops an exchange
  before it begins and never in the middle. While it is there no copy is
  removed, and the next run finishes the exchange or takes it back. When it
  fails, the app does not start on the data of the newer version.
- **With its account.** Removing an account archives or deletes its apps'
  data with its home, or keeps both. A guest's is renamed out of the way and
  erased with the guest's home. A system installed again does not know which
  numbers were removed accounts', so before authd gives a new account a
  number whose folder is there, it renames that folder for an administrator
  to see to.
- **Root's apps and the system accounts'** run without authd, and keep their
  data in their own homes as before. Their homes hold nothing of a person's.

## Alternatives

- **A card on each open** of a file in `~/app-data`, which the service would
  show. `find ~`, `du` and any search over a home would raise a card for
  every app, and hold the program at each until the person answers. A person
  who is asked that often says yes.
- **A rule in the kernel** that ties a folder to the app that may open it.
  The kernel knows accounts and capabilities, not bundles, and would have to
  learn which process is which app's. It would hold a second policy beside
  owners and modes, for each filesystem and each way to a file. Two folders
  of root's refuse the same programs with the modes there are.
- **The folder handed back to `bundle`,** through the connection it asked
  the service on. It is less to build, and the program that ran `bundle`
  could take the descriptor from it, or have it run another command after
  the yes.
- **A yes that is kept for a command,** such as a nightly copy. The words
  stay and what they do changes with the files they name, and any program
  could run them again. An administrator's own job has the way for it.
- **An account for each app**, as the services have. The files an app makes
  in the folders its person gives it would be another account's, and every
  tool that shows, shares, backs up or limits files by their owner would have
  to know which accounts are one person's.
- **A subvolume for each app.** Each snapshot and backup of `/users` would
  leave them out, or have to name every one.

## Consequences

- An app reaches its data as before, and none is lost. A person who edited
  an app's files by hand uses `elevate`: `elevate ls /users/.app-data/1000`,
  `elevate snap restore`.
- A program may still run an app and read what it writes. An app that prints
  its data when it is run with no arguments, or at what it reads on its
  standard input, prints it for every program of the person's: the card is
  for arguments, and the review of a catalog looks for the rest.
- The card shows a command's words and not what they lead to: what is in a
  script that the command names, or comes on its standard input, is not on
  it, and may change until it runs. The command keeps the folder as long as
  it runs and may give what it reads to anyone.
- A command of `bundle data` has the environment of a new session and no
  desktop, so one that opens windows does not run
  (`docs/deferred.md`).
- Until its data has moved, an app's folder is in the home, where any
  program can read it, and one can be put there for the first run of an app
  that has none. A snapshot or a backup made before the move holds the data
  with the person's modes until it is pruned.
- A home on another disk no longer holds the data of its person's apps,
  which is on the disk of `/users`.
- Folders more than 128 deep stop a copy. The data then stays in the home
  whole, the log says why, and the app does not start until it is seen to.
- An update that lets data leave the homes has it leave at the next start of
  the machine, not as bundled is started again.
- A run costs one more question to bundled, and a second folder attached in
  the app's view.
- `reach` names the app that a file there is kept by, `ls --app` shows its
  data and copies, and `bundle info` its size, which bundled measures for a
  person who cannot.
- An app of DukUI's that a developer runs with no bundle keeps its files in
  `~/.local/share/ID`, since it is no app to bundled.
- The boot test `app-data` moves what a home had, with its copies and what
  was set aside, keeps what is no app's, and tries each way round as a
  program of the person's: the home, the place, a view of its own, `..` from
  a folder it was given, a snapshot made after the move, the app's `/tmp`,
  an app with all of the person's files, and a runner of its own. On the
  desktop it answers the cards of `bundle data`, and tries the folder from
  the program that asked while the command has it.
  `bundle-run` and `bundles` follow a run's folder and its removal, and
  `bundle-folder-move` a machine whose other slot had an older release.
