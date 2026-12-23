<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 0930. An app's folders are named by the last part of its ID, bound to it for good on the machine

- Status: Accepted; `/tmp/.app-NAME`
  is `/system/live/bundled/tmp/NUMBER/NAME` since [1098](1098-authd-starts-every-app-and-every-terminal-of-a-session.md); an app's
  data is at `/users/.app-data/NUMBER/NAME` since [1099](1099-app-data-leaves-the-home-and-bundled-hands-it-to-each-app.md)
- Date: 2026-12-11

## Context

A bundle's ID is reverse DNS (ADR 0221): it keeps two publishers' apps
apart, and installing binds it to a key and a catalog (ADRs 0223, 0383,
0592). It also named every folder an app has: `/applications/ID` and
`~/applications/ID` (ADR 0223), `~/app-data/ID` and `/tmp/.app-ID` (ADR
0225), `.previous-ID` and `~/app-data/.snapshots/ID` (ADR 0384),
`add-ons/ID@LINE` (ADR 0388). A person who looks in their home sees
`app-data/org.dukovo.meander` where they would expect `meander`, and the
same goes for the paths in manuals, scripts and the handbook.

The ID's last part is the bundle's own name (manifest.json(5)): `meander`
of `org.dukovo.meander`, `ripgrep` of `io.github.burntsushi.ripgrep`. Two
publishers may both use it, and a machine may trust several catalogs and
install files from anywhere, so a short name needs a rule for a clash.

A release reads what the release after it writes (ADR 0454), and going
back always works (ADR 0450). A release before this one looks for
`PLACE/ID`, forgets a bundle whose folder is gone, and runs nothing
through a link, so a folder moved while the machine can still start that
release would lose its apps there.

## Decision

- **The name.** An ID's name on a machine is its last part, or, when that
  is another ID's name there or one of the reserved `add-ons`, `commands`
  and `linux`, the same with `-2`, `-3` and so on up to `-999`. It is
  given at the ID's first install on the machine, in any place, and kept
  in bundled's `names` file, `/system/state/bundled/names`, after the
  bundle goes, as the ID's key is: kept data is found again only by its
  own ID, and no other ID takes its name. One name for the machine, not
  one for each place, so a person's data of an app is one folder whether
  they run their own copy or everyone's. The first install takes the
  name: a person's own app may leave a later app for everyone `-2`.
  bundled names what a release before names installed at its first
  start. Names decide no check: trust, grants, holds, history and the
  keyring stay by ID, as do the catalogs and every `bundle` argument.
- **The folders.** A bundle's folder is its name, with `@LINE` for a line
  (`node@24`): `/applications/meander`, `~/applications/meander`,
  `.previous-meander`, `add-ons/node@24`, `~/app-data/meander` (its home
  when it runs), `~/app-data/.snapshots/meander`,
  `~/app-data/.set-aside/meander-YYYY-MM-DD`, `/tmp/.app-meander`. A
  service bundle's data stays `/shared/services/ID/ACCOUNT` (ADR 0385):
  those paths are written into the services' own settings, which
  administrators edit. `bundle list` shows each bundle's folder, and
  `bundle info` its folders.
- **The ID's entry first.** Everything that finds an app's folder takes
  the entry named by its ID when that is a folder, never a link, and its
  name otherwise. An ID's entry is there only where names are not in
  force or a move left it.
- **Names in force.** Names are written only once the machine cannot
  start a release that would not find them. bundled, at its start, finds
  them in force when the system has no slots (the live system), or the
  slot that runs shows its own system and the other holds none or holds
  `resources/bundled/folder-names`, a mark that every release from this
  one ships. What cannot be read keeps the IDs: a root record that
  cannot be read, a slot that cannot be searched, or a running slot whose
  system is not seen where it is looked for. Until names are in force,
  what bundled makes is named by ID as before, and the names are given
  and kept. A machine updated from an older release keeps its folders by
  ID until its next update replaces that release.
- **Moving what is there.** At each start with names in force, before it
  answers anything, bundled renames what is still by ID: each place's
  bundles and the versions kept beside them, and the add-ons of their
  lines, with a link from the old name to the new for the bundles and
  add-ons, so that paths written down elsewhere (a Python environment, a
  script's `#!` line, an inventory) still lead there; then the data and
  its copies in each home, without links, as an app's view holds its
  data at its own path and sees nothing else of `app-data`. A service
  bundle moves as an update moves it: its services stop, and its service
  files are written again and the enabled ones started. A name that is
  already there is left, the entry stays by ID, which is still found, and
  the log says so; the next start tries again. Each rename is between
  descriptors of one folder, never through a link, and the audit log
  names it. Removing a bundle removes the link at its ID.
- **What bundled says.** The bundle to run carries its folder and the name
  its new folders take, and `folders` answers the names of the apps whose
  data a program may read (`files.app-data`), of the asker's places only.
- **Found by its ID.** Podman is found for everyone at
  `/applications/io.podman.podman`, where container services run it and
  hold it in their views (ADR 0641): bundled keeps a link there to its
  folder, as a move does.
- **Programs that knew the folder.** nginx finds its prefix from its own
  program's path, the folder above `bin/`, as PHP, PostgreSQL and Python
  do, so no port depends on the folder's name; `-p` still sets it. The
  website settings read nginx's folder from bundled. The web console's
  Ansible for installing an app uses the collection's
  `dukovo.system.bundle` module, which goes by ID, in place of a test for
  the folder. `ls --app` (ADR 0442) takes a folder by ID or by name, and
  follows a link only where root made it and it leads to an app's folder
  beside it. serverbench finds a program by its ID's folder, then by its
  name's.

## Consequences

- People see `meander`, not `org.dukovo.meander`, wherever an app keeps
  its files, and the manuals and handbook say so.
- A release before this one never meets a folder it cannot find: the
  `bundle-folder-move` boot test keeps folders by ID while the other slot
  lacks the mark and moves them once it is gone, and
  `bundle-folder-names` checks the names a fresh machine gives.
- The links left by a move stay until their bundle is removed.
- An app that wrote its own home's old absolute path into its data finds
  that path gone after a move: its sandbox sees its data folder at the
  new path only.
- Python's compiled files keep the ID's path as their source's name;
  Python puts the path it loads them from in its place, so a traceback
  names the folder as it is.
- Reinstalling a release older than this one over a machine that keeps
  its data leaves the moved apps unknown to it; they are installed again.
