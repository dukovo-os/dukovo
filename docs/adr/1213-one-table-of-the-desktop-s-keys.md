<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1213. One table has every key of the desktop's, and a person's changes are laid over it

- Status: Accepted; after Super+Esc a program gets the desktop's keys again
  when the person comes back to it, and no longer when it asks anew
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
  taskbar are a row of nine keys, which on many layouts types signs. The key
  above Tab, which goes through the windows of one app, is known by its place
  too, and is written `` ` `` as on the `us` layout. A letter that the layout
  does not type is at its place on that layout.
- **Changes are the person's settings,** `keys` in windowd.json(5): `changed`,
  from a row's ID to its keys or to none, and `own`, a list of at most 64 keys
  that open an app or one of its tasks.
- **Four rows cannot be changed:** the secure key, the consoles,
  Super+Esc, which turns the magnifier off, and Ctrl+Alt+Shift+R, which puts
  the screens back. A person who has lost their way, or whose screen shows
  nothing they can read, gets out with them. The screen reader's keys are the
  reader's and in no row, and none may be taken. Super alone can be turned off
  and is given to nothing else.
- **Keys that type are not given away.** A shortcut has Ctrl, Alt or Super, or
  is Print, a function key or a media key. Delete with Ctrl and Alt is the
  secure key's, whatever else is held with it.
- **Of two that clash the first has the keys:** what cannot be changed, then
  the table's order, then the person's own in theirs. The other has none, and
  the file's mistake is said as any other.
- **Apps come after the desktop.** An app's global shortcut cannot have keys
  that a change gave to the desktop, and can have those that one freed.
- **desktopd starts what a key of the person's own opens.** windowd sends it
  the kind `own` with the key's place in the list, so that an app opened by a
  key is one opened by its button: the same launch, the same mark on the
  taskbar, the same entry among the recent ones. Both read the same file.
- **A program outside a sandbox may have every key at its own window.** The
  page that asks for new keys has to hear Super+E, and so does a window that
  shows another computer. Such a program asks with
  `zwp_keyboard_shortcuts_inhibit_manager_v1`, and has the desktop's keys and
  the apps' while the surface it asked for has the keyboard. The four rows
  above, the screen reader's keys while it is on and every key on the lock
  screen are never among them. No card asks the person, since a program outside
  a sandbox can read what is typed at its own window anyway, and a question
  that is always answered with yes teaches a person to say yes. The person
  leaves by the pointer, or by Super+Esc, which gives the desktop its keys back
  until the person comes to the program again: from another window, or by a
  press of the pointer in one of the program's. What the program asks for in
  the meantime waits until then, so that one which asks again as soon as it is
  told keeps nobody in its window. A program in a sandbox is not offered the
  protocol: which keys of the desktop's an app has is for the person to say
  (ADR 1087).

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
- The desktop's menus and tips name the keys as they are, and none where the
  person left none. DukUI's menus take the text of a line's keys as the
  program runs for this, beside the keys a command is built with.
- One page of Settings, Shortcuts, shows every key and changes it. It asks the
  table whether keys may be had and what has them, so it has no rule of its
  own.
- windowd and desktopd each read the file when it changes. A key pressed in the
  moment between the two can open what stood at that place before.
