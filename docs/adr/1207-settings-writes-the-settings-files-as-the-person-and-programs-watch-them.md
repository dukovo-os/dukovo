<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1207. Settings writes the settings files as the person, and programs watch them

- Status: Accepted
- Date: 2026-12-23

## Context

The desktop's settings are two JSON files, the system's and the person's,
laid one over the other key by key (ADR 0722). A person edits theirs, the
window server writes into it when they choose something in a window's menu or
by a key, and the Settings program writes most of it. The taskbar, the Super
menu and the wallpaper have settings of the same kind, which another program
reads.

A file with several writers can lose a change: each reads the file, changes a
key and puts the whole back. It can lose more than that: a writer that parses
and prints the file sorts its keys and drops the person's spacing, and a file
beside the real one with a name that everybody knows can be opened by another
program before it becomes the settings.

The window server read the files again at SIGUSR1. Several programs read them
now and more may, so that a writer would have to know each of them to signal
it, and a person who edits a file does not expect to have to.

## Decision

- **The files are the interface.** Settings writes the person's file as the
  person, with the rights any program of theirs has, and asks no service to do
  it. There is no settings daemon and no protocol beside the files.
- **`desktop.json`(5)** holds the taskbar, the Super menu and the wallpaper, in
  `/system/settings` and in `~/.config`, read as `windowd.json`(5) is.
  `windowd.json` keeps the look, the tint and the aids. In both, the system's
  file has one key more, `fixed`, the keys the person's file does not change.
- **One crate, `settings-file`,** reads, changes and watches both, for every
  program that does. The types of `desktop.json` are in it, with one table of
  the keys, in which a key more is one line.
- **A change is of one key and of nothing else.** The new value is put into
  the file's text where the old one is, and a new key goes last in its object,
  written as its neighbors are. Order, white space and keys that no program of
  this version knows stay. The files are plain JSON, so there are no comments
  to keep: one makes the file no JSON, and a file that is none is refused, not
  written over.
- **A change is a read, an edit and a rename under a lock,** flock(2) on
  `.NAME.lock` beside the file, held for the one change. The settings file
  itself cannot be the lock, as each change puts another file in its place.
  A writer that waits longer than a second gives up and says so.
- **The new version is written in a folder of its own beside the old,**
  `.NAME.new`, which only its maker may enter and which is gone again after the
  change. The file has the old one's owner and mode, reaches the disk, and only
  then takes the old one's place. A write that is cut leaves the old file
  whole. The folder has that one name so that an app's view of the home can
  hold it (ADR 1214): the app runs as the person, whom a file's mode does not
  keep out, and one that it opened before the rename would stay open for
  writing after it. A symbolic link in the
  file's place is followed first and stays a link; a folder that is missing is
  made for the person alone.
- **Programs watch the files** with inotify (ADR 0615): the folders for the
  names, which a rename puts another file under, the files for writes in place,
  both ends of a link, and the nearest folder there is for one that is
  missing. An event only says when to look: a look waits until 50 ms have
  passed without another, half a second at the most, and compares what the
  files hold with what they held. A file that was written as it was, and one
  the program wrote itself, lays nothing.
- **SIGUSR1 stays** for the files a setting only names, a theme's and a set of
  pointers', and for scripts that send it.
- **A mistake is said once,** when it is first read, and again only after it
  was put right in between: with a watch, each change of another key would
  repeat it.

## Alternatives

- **A settings service that owns the values.** It would have to run before the
  desktop, be asked for every value, and hold a protocol for what a file does.
  A person could no longer edit, copy or keep their settings in version
  control without it.
- **JSON with comments.** Every program that reads the files would need the
  same reader for a form that has no standard, and the standard tools refuse
  such a file.
- **Parsing the file and printing it again.** Simple, and what the window
  server did; it sorts a person's file at the first key press that is kept.
- **A lock on the file itself.** A writer that waited would hold the lock of
  a file that is no longer there.
- **Polling the files' times.** It wakes a desktop at rest, or is late.

## Consequences

- A folder `.NAME.new` that a writer cut short left behind is removed by the
  next change, which holds the lock.
- `.windowd.json.lock` and `.desktop.json.lock` stay in the folder once a
  program has written there. They are empty, and removing one while a program
  holds it would give two writers a lock each.
- The lock is between programs that use the crate. An editor takes none: what
  it saves over a change made since it opened the file is lost, as with any
  file.
- A writer waits for the lock on its own thread. In the window server that is
  the thread that draws, which stands still for a second in the worst case,
  while another program holds a lock that is meant for milliseconds.
- Radix's inotify is above the file systems, so the watch works on the image's
  `/system/settings`, on Btrfs and on a home folder alike. A change made by
  another machine on a network home is not heard; the settings are read at the
  next start or at SIGUSR1.
