<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1225. An app finds what it was handed under /documents, and it can be taken back

- Status: Accepted
- Date: 2026-12-24

## Context

A confined app is to work with the files that the person chose for it, and
with no others. It should read them at the disk's own speed, save them as
programs do, find them again the next day, and lose them when the person says
so. Programs that were written for other systems know nothing of docd and take
paths.

A file descriptor passed through a socket gives all of that but one: on Radix
it cannot be taken back once the program has it, and what is opened to be
written can be written until the program ends.

## Decision

- **Each file has a number of the app's own**, and the app finds it at
  `/documents/7/NAME`. docd serves that folder with FUSE (ADR 0619), a tree
  for each run, which has nothing of any other app. A number is no secret: who
  asks is known before (ADR 1221), and only that app's list is looked at. It
  is never given out twice.
- **To read, an app gets a descriptor** beside the path, open for reading
  alone, so that a film or a large picture goes past docd.
- **To change, it goes through `/documents`**, and gets no descriptor of the
  real file that could be written. docd looks at each step whether the number
  is still in the app's hands. So "Take back" in Settings > Apps > Default
  apps works at once for all that would change a file; only what the app has
  open to read stays readable until it is closed, and the question says so.
- **Saving is whole.** A program that writes another file beside the old one
  and renames it over does so here: the other file lies in docd's own folder
  until the rename, is then copied beside the real one, given its rights,
  attributes and mark of origin, written out, and renamed over it. The app needs
  nothing of the folder. Where the new file could not have the owner and group
  of the old one, that one is written in place, and docd keeps what it held
  until all of the new is on the disk. After a write that failed, or that a crash
  cut off, the file gets back what it held, unless somebody has changed it since.
  While that cannot be done, as on a drive that was pulled out, docd keeps what it
  held and tries again, and a later docd does too. Just before the new file takes
  the place of the old one docd looks at that again: what another program made of
  it meanwhile stays, and the app hears EBUSY. An error of the last step, which
  writes out the name, is the app's to hear too. The new file has the time of
  what the app wrote, so that the app knows it again.
- **What an app makes beside a file goes with the run.** Under any other name
  than the file's own it lies in docd's folder, since the app was handed the file
  and not the folder it is in. docd cannot tell such a file from the ones that
  programs write on the way to a whole save, so it neither puts it into the
  person's folder nor asks them about it. An app that saves under another name
  asks for a place by the chooser (ADR 1226).
- **docd says when to look at a file again.** The kernel's notices come for what
  is done through the mount that a program watches. What other programs do to
  the file on its drive is done elsewhere, so an app asks docd to follow the
  file, and docd follows it and its folder there. It says only that there may be
  something new: what that is the app sees at `/documents`, by the same rules as
  ever. It tells of no other file in the folder, and ends with "Take back".
- **The place counts, not the file.** What is put at the same place is the same
  document. A file that the person moved elsewhere is no longer in the app's
  hands.
- **A folder that was handed over is handed whole**, but does not show what
  programs keep in the person's home, such as `~/.ssh`, unless that very folder
  was chosen. The way to a file goes through folders alone and never through a
  link, and no link can be made there. A job for an app goes through none either:
  its order says so, and file-job holds to it as it works. docd looks at a file
  that is to be moved once more when nobody changes it any longer.
- **The versions that docd keeps are shown to no app**, by whatever name a drive
  finds their folder. One function says so for all that an app names by its path.
- **What the desktop runs or goes by stays as it is** (ADR 1214), and so does
  the folder of docd, in whatever folder they were handed over: docd follows the
  links on the way to them, for a person who keeps their settings elsewhere.
  Only a settings file that the person chose itself is the app's to change. That
  holds for what an app has docd do as well: such a file is not moved, nothing is
  moved or put back to where one would be, and an app that offers or opens one
  gives nobody the right to change it. Capitals do not count in these names, and
  a folder is guarded by whatever name its drive finds it.
- **An app can say in its manifest what goes along with a file**: a film's
  subtitles by the same name, or the folder that a project lies in, if that is a
  folder of its own. The chooser says that it comes too. When an app opens a
  file, with itself or another, nobody chooses: along goes only what that app
  has already.
- **docd keeps the list**, in `~/.local/state/files/handed`, so an app finds its
  files again after a restart, and after it was removed and installed again. A
  file that has no place of its own is a copy that docd made, and is in the list
  until the app ends, so that it outlives a docd that ends first. What was taken
  back counts as that only once the list on the disk says so.
- **The files used last are one list of docd's too**, whichever program opened
  or saved them. Atlas, the Super menu and the menus of apps' buttons show it,
  and `super_menu.show_recent` turns it off.

## Alternatives

- **Bind mounts into the app's view.** Each would need a change of the view
  of a program that runs, a file that is renamed over stays the old one in a
  bind mount, and most saves are renames.
- **Descriptors that can be written.** Fast, and out of the person's hands from
  then on.
- **Notices from docd's own mount.** FUSE can tell the kernel that what it keeps
  of a file is out of date, which makes no notice for a program that watches.
- **Words of docd's own to save with.** DukUI's apps could use them, others
  could not, and one way that suits both is less to get wrong.

## Consequences

- Writing through `/documents` costs a copy through docd. Reading does not.
- docd serves apps from its start and puts back what was half written beside
  that, since a drive or another computer may not answer for long.
- When docd ends, what an app does under `/documents` waits until the next docd
  took over: the runner of the app keeps the connection to the kernel and brings
  it along.
- The list of an app that is gone shows in Settings until its files are taken
  back.
