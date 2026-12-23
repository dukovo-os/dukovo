<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1213. One table has every key of the desktop's, and a person's changes are laid over it

- Status: Accepted
- Date: 2026-12-23

## Context

The window server had its keys as conditions in its code, matched by the codes
of the keys. The manual's list of them (desktop(1)), the keys that the
desktop's menus name and the keys that an app may not ask for (ADR 1087) each
said the same again by hand. A person who wants other keys, or a key that opens
an app of theirs, had nowhere to say so, and a page of Settings that shows the
keys would have been one more list.

## Decision

- **One table, in the crate `desktop-keys`.** A row has an ID (`clear`), the
  group it is shown in, its keys as built, who does it (the window server, or
  desktopd by a kind of `dukovo_shell_keys_v1`) and whether it can be changed.
  windowd, desktopd, Settings and a test of desktop(1) read it. A row is the
  one thing that a new key needs, with an arm in windowd where windowd does it.
- **One way to write keys,** that of ADR 1087: `Super+Shift+N`. The table
  is text, and windowd makes codes of it by the person's layout.
- **A letter is the key that types it, and a digit the key of its place.**
  A person who reads "Super+A" presses the key that has an A. The digits of the
  taskbar are a row of nine keys, which on many layouts types signs. A letter
  that the layout does not type is at its place on the `us` layout.
- **Changes are the person's settings,** `keys` in windowd.json(5): `changed`,
  from a row's ID to its keys or to none, and `own`, a list of at most 64 keys
  that open an app or one of its tasks.
- **Three rows cannot be changed:** the secure key, the consoles and
  Super+Esc, which turns the magnifier off. A person who has lost their way,
  or whose screen shows nothing they can read, gets out with them. The screen
  reader's keys are the reader's and in no row, and none may be taken. Super
  alone can be turned off and is given to nothing else.
- **Keys that type are not given away.** A shortcut has Ctrl, Alt or Super, or
  is Print, a function key or a media key.
- **Of two that clash the first has the keys:** what cannot be changed, then
  the table's order, then the person's own in theirs. The other has none, and
  the file's mistake is said as any other.
- **Apps come after the desktop.** An app's global shortcut cannot have keys
  that a change gave to the desktop, and can have those that one freed.
- **desktopd starts what a key of the person's own opens.** windowd sends it
  the kind `own` with the key's place in the list, so that an app opened by a
  key is one opened by its button: the same launch, the same mark on the
  taskbar, the same entry among the recent ones. Both read the same file.

## Alternatives

- **The table in `window-protocols`.** That crate stands in the source trees of
  ports that have no use for keys, and the shortcut's reader is DukUI's.
- **A table of codes.** It cannot be shown to a person, and it has to be made
  again for every layout.
- **windowd starting the person's own apps.** It has the launch path, and would
  have had to tell desktopd of each start for the taskbar and the search.
- **Refusing a file with a clash.** One mistake would take away every other
  change in it.

## Consequences

- A letter of the desktop's moves with the layout: on a French keyboard Super+A
  is where a US keyboard has Q. Before, it was the place of the `us` layout.
- While desktopd does not run a key of the person's own does nothing, and no
  program hears it. The other keys of desktopd's are a program's then.
- A menu of the desktop's names the keys of a line only while they are as
  built, since DukUI has a command's keys as text the program is built with.
  The tips name the keys as they are.
- windowd and desktopd each read the file when it changes. A key pressed in the
  moment between the two can open what stood at that place before.
