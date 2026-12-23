files.json(5) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

files.json - how files are shown, the Trash and drives for everyone

# SYNOPSIS

_/system/settings/files.json_

_~/.config/files.json_

# DESCRIPTION

How Atlas and the desktop show files is set in these two files: the
system's, for everyone who uses the machine, and then the person's own,
which is laid over it key by key. A key the person's file does not have keeps
what the system's says, and a key neither has is as built. Neither file has
to be there. *Settings* writes the person's.

Each is one JSON object, which has no comments:

```
{
  "open_at": "home",
  "new_in": "tab",
  "one_press": false,
  "tab_row": false,
  "view": {"default": "details", "same": false},
  "folders_first": true,
  "hidden": false,
  "endings": true,
  "check_boxes": "auto",
  "folder_sizes": "here",
  "units": 1000,
  "ask_trash": false,
  "sidebar": {
    "join": true,
    "favorites": [{"path": "/shared/recipes", "name": "Recipes"}],
    "order": [],
    "hidden": []
  },
  "trash": {"days": 30}
}
```

The example has each key with the value it has as built, but for
*sidebar.favorites*, which has none, and *drives.everyone*, below.

# WINDOWS

*open_at*
	What a new window of Atlas opens on: *"home"*, *"computer"*, the list of
	drives, *"recent"*, the files opened lately, or a folder by its whole
	path.

*new_in*
	Where a folder opens that another program shows: *"tab"*, in a window
	that is open, or *"window"*, in one of its own.

*one_press*
	Whether one press opens a file, and not two.

*tab_row*
	Whether the row of tabs shows with one tab, too.

# LISTS

*view.default*
	The view of a folder that was given none of its own:
	*"extra-large-icons"*, *"large-icons"*, *"medium-icons"*,
	*"small-icons"*, *"list"*, *"details"*, *"tiles"*, *"content"* or
	*"columns"*.

*view.same*
	Whether every folder has that view, whatever it was given.

*folders_first*
	Whether folders stand before files.

*hidden*
	Whether hidden files are shown: those whose name begins with a full stop.

*endings*
	Whether a name is shown with its ending, as _.txt_. Without them a
	program still shows its own.

*check_boxes*
	Whether each file has a box to tick: *"auto"*, on a touch screen,
	*"always"* or *"never"*.

*folder_sizes*
	Whether what is in a folder is counted for its size: *"here"*, on the
	drives of this computer, *"always"*, also on another computer's, or
	*"never"*.

*units*
	Whether a kilobyte is *1000* bytes or *1024*.

# SIDEBAR

*sidebar.join*
	Whether a new folder in the home folder joins the sidebar by itself.

*sidebar.favorites*
	The favorites in their order, 256 at the most, each a *path* and, if the
	person gave it one, a *name*.

*sidebar.order*
	The paths of the home folder's folders in the person's order. Those that
	are not in it come after them, by name.

*sidebar.hidden*
	The paths of what the sidebar leaves out.

# THE TRASH AND DRIVES

*ask_trash*
	Whether a question comes before files are moved to the Trash.

*trash.days*
	After how many days in the Trash a file goes for good, from 1 to 3650,
	or *"never"*. *docd*(8) counts them.

*drives.everyone*
	The drives that everyone with an account here may read and write
	(ADR 1223), 256 at the most, each by the number its filesystem was
	made with, which *blkid*(8) prints as its UUID: *["2612-2301"]*. Only
	the system's file counts for this key. *volumed*(8) reads it as it
	mounts a drive.

# WHAT AN ADMINISTRATOR FIXES

In the system's file, *fixed* lists keys the person's file does not change, as
*["trash.days"]*. Settings shows such a key and says who set it.

A file with a mistake in it still counts for the rest: the key that is wrong
is left out, and the program that read it says so in the log.

# SEE ALSO

*docd*(8), *volumed*(8), *label*(1), *desktop.json*(5), *windowd.json*(5)
