<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1214. A file shown for reading alone gets no other name

- Status: Accepted; extended with the places of the home that an app with
  `files.home` only reads, the locks of the settings files, links that lead
  out of what an app is given, and files that have a second name already; the
  window server's state is one of the places since
  [1219](1219-a-change-of-the-screens-is-on-trial-until-the-person-keeps-it.md)
- Date: 2026-12-23

## Context

An app's view may hold a folder of the person's for reading alone, beside
one of the app's own that it writes. Both can lie on one filesystem. Linux
makes each attached place a mount of its own, and refuses a hard link from
one mount to another, so a file seen for reading alone cannot get a second
name in the folder that is written. Dukovo's views keep the filesystem's
mount and mark the place read-only, and `link` compared the mounts alone:
an app could give the file a name in its own folder, and write it there.

The desktop's settings make this matter more. Once a file of the person's
can name a command that the desktop starts, an app with `files.home` has to
see it for reading alone, since the command starts outside the app's
sandbox (ADR 1203).

## Decision

**`link` refuses a file reached through a read-only place** with EXDEV, the
error Linux gives for a bind mount, whatever filesystem the new name is on.

**`rename` asks both sides,** the folder the name leaves and the one it goes to,
and fails with EROFS where either is for reading alone.

**An app with the whole home reads there what the desktop goes by, and does not
write it:** `.config/desktop.json` and `.config/windowd.json`, the folder
`.local/share/launchers`, and the state of the desktop and of the window server,
`.local/state/desktopd` and `.local/state/windowd`. The last holds the screens
that the window server's next start goes back to (ADR 1219). The folder
`.local/state/settings-file` is such a place too: Put back writes into the first
two files what its notes say was there (ADR 1271), and so is `~/app-data`, whose
folders bundled takes for the data of apps that first run (ADR 1099). The rest of
the home is as it is. Each of these places is held by the app's view (ADR 0640), in every folder
through which the app reaches it:

- The names are the view's, so the app removes, renames and replaces none of
  them. The folders on the way, `.config` and `.local` among them, are the
  view's own folders, which hold their real folder's other files, so that
  `mv .config .other` is refused and no other folder gets their name.
- A name that has nothing yet is held as well, with an empty file, and a
  folder that is not there is made first. An app cannot be there before the
  person.
- A file is attached as the file that has the name when the app starts.
  Settings puts another file there with each change (ADR 1207), and the app
  goes on reading the old one: the name stays the view's, so what it writes
  is never what the desktop reads. The folder in which Settings writes the
  next version is held the same way.
- So is the file whose lock each writer of a settings file holds. An app that
  had it could hold the lock for good or put a link in its place, and no
  setting could be changed any more, also after the app was removed.
- The places are locked, so that a program of the app's that makes a view of
  its own from this one cannot take them off and find the real file below.
- A link in a place's way is followed as the app starts, and where it leads is
  held too, if the app has that. A folder the app was given beside the home,
  or a shared folder, that is or holds one of the places by another path has
  them held in it as well.
- A link that leads out of what the app is given shows it an empty file. A
  `~/.config` that is a folder of `/shared` is no more given by `files.home`
  than any other link out of the home. An app that has the folder there to read
  reads it by the link too.
- A file of these places that has a second name in the home, as in a copy that
  shares its files (`cp -al`), gets a file of its own before the app starts, and
  the other name keeps the old one. The copy is made under the lock, or in a
  folder that no app writes. Where it cannot be made, as on a full disk, the app
  starts and `bundle` says which file it may change.

A bundle's Linux programs have the same places as read-only mounts. reach(1)
shows them as read only, and the permission's words say what stays: an app
with the home "can change what starts with your terminal", since a shell's
start-up files are among the files it writes, as an editor has to.

## Alternatives

- **EROFS.** The folder that is written is not read-only, and programs that
  copy when they cannot link look for EXDEV.
- **A mount for each attached place.** It is Linux's own way, and costs
  every view a mount for each of its places for what one comparison does.
- **The whole of `.config` for reading alone.** Every app that keeps its
  settings there would fail, for four names that matter.
- **A second look before the desktop starts a command,** as whether a file
  changed since the person last saw it. A person cannot tell a command that an
  app wrote from their own, and is soon used to saying yes.

## Consequences

- `cp -l` and `ln` out of a folder shown read-only fail in a sandbox, as in
  a container on Linux; `git clone` of such a folder copies.
- Everything else a view does with a read-only place is held to it too: a
  write, a removal and a new name in it, and a change of an owner, a mode or
  the times, in the folders the view makes over the place as well.
- An app sees the settings and launchers as they were when it started, but for
  a new file in the launchers' folder.
- An app that is to change the desktop's settings asks the person to, in
  Settings. A backup app with `files.home` reads these files and cannot put
  them back.
- A script in the home that a launcher runs can be written by an app with the
  home, as a shell's start-up files can. A place that the person moves while
  the app runs is held where it was until the app starts again.
- `linux run --home` and a program run without a sandbox have the person's own
  access and are held to none of this.
