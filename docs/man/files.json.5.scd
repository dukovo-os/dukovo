files.json(5) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

files.json - how files are shown and found, the Trash, and drives for everyone

# SYNOPSIS

_/system/settings/files.json_

_~/.config/files.json_

# DESCRIPTION

How Atlas and the desktop show files, which files are found, how long the Trash
keeps them, and which drives everyone may use is set in these two files: the system's, for
everyone who uses the machine, and then the person's own, which is laid over
it key by key, as *desktop.json*(5) is. A key the person's file does not have
keeps what the system's says, and a key neither has is as built. Neither file
has to be there.

Each is one JSON object, which has no comments:

```
{
  "open_at": "home",
  "new_in": "tab",
  "tab_row": false,
  "view": {
    "default": "details",
    "same": false
  },
  "folders_first": true,
  "hidden": false,
  "endings": true,
  "check_boxes": "auto",
  "folder_sizes": "here",
  "pictures": "here",
  "branches": "here",
  "units": 1000,
  "ask_trash": false,
  "sidebar": {
    "join": true,
    "favorites": ["/shared/plans", {"path": "/users/ada/work", "name": "Work"}],
    "order": ["/users/ada/documents", "/users/ada/music"],
    "hidden": ["/users/ada/videos"]
  },
  "trash": {
    "days": 30
  },
  "search": {
    "files": true,
    "inside": true,
    "battery": true,
    "add": ["/shared/plans"],
    "skip": ["/users/ada/documents/old"],
    "built": false,
    "remember": false,
    "kept": [{ "name": "Big videos", "looks_for": "kind:video size:>1gb" }]
  }
}
```

The example has each key of the person's with the value it has as built, but
for the lists of *sidebar* and *search*, which are empty then.

Which view a folder has of its own, and which folders were opened last, are
no settings. Atlas keeps them in _~/.local/state/files/_.

# WINDOWS

*open_at*
	What a new window opens on: *"home"*, *"computer"*, the list of
	drives, *"last"*, the folder that was opened last, or the whole path
	of a folder. *"home"* as built.

*new_in*
	Where a folder opens that another program shows: *"tab"*, in a tab
	of the window that is open, or *"window"*, in one of its own.
	*"tab"* as built.

*tab_row*
	Whether the row of tabs shows with a single tab, too. *false* as
	built.

# HOW FILES ARE SHOWN

*view.default*
	The view of a folder that has none of its own: *"extra-large-icons"*,
	*"large-icons"*, *"medium-icons"*, *"small-icons"*, *"list"*,
	*"details"*, *"tiles"*, *"content"* or *"columns"*. *"details"* as
	built.

*view.same*
	Whether every folder has that view, whatever it had of its own. The
	Trash keeps its columns. *false* as built.

*folders_first*
	Whether folders stand before files in every order. *true* as built.

*hidden*
	Whether files whose names begin with a dot are shown. *false* as
	built.

*endings*
	Whether a name is shown with its ending, such as *.odt*. A name that
	would still end like a file of another kind keeps it in any case:
	_invoice.pdf.sh_ is a script and no PDF. *true* as built.

*check_boxes*
	Whether each file has a box to tick: *"always"*, *"never"*, or
	*"auto"*, on a computer with a touch screen. *"auto"* as built.

*folder_sizes*
	Whether what each folder holds is counted for its size: *"always"*,
	*"never"*, or *"here"*, on the drives of this computer and on none
	that is reached over a network. *"here"* as built.

*pictures*
	Whether a file shows a small picture of what is in it, as a photo
	does, in place of its kind's icon: *"always"*, *"never"*, or *"here"*,
	on the drives of this computer and on none that is reached over a
	network. With *"here"* a photo on a phone or a camera shows the small
	picture that is there with it. *"here"* as built.

*branches*
	Whether a folder that Git keeps the history of shows its branch beside
	its name: *"always"*, *"never"*, or *"here"*, on the drives of this
	computer and on none that is reached over a network. Only the first
	line of its _.git/HEAD_ is read, and no program is started. *"here"* as
	built.

*units*
	How many bytes a kilobyte is where a size is shown: *1000*, as the
	makers of drives count, or *1024*. *1000* as built. Every app built
	with DukUI follows it.

# THE SIDEBAR

*sidebar.join*
	Whether a new folder in the home folder joins the sidebar by itself.
	*true* as built. With *false* the sidebar has the folders that every
	home is made with, and those that *sidebar.order* names.

*sidebar.favorites*
	The folders and files kept at hand, in their order: each a whole
	path, or an object with the *path* and the person's own *name* for
	it, of 255 bytes at the most.

*sidebar.order*
	The paths of the home folder's folders in the person's order. Those
	that are not named come after them: first the ones that every home is
	made with, then the others by name.

*sidebar.hidden*
	The paths of what the sidebar leaves out.

Each list has 256 entries at the most, and each path 4096 bytes.

# THE TRASH

*ask_trash*
	Whether a question comes before a file is moved to the Trash. *false*
	as built, since a file in the Trash can be put back.

*trash.days*
	After how many days in the Trash a file is deleted for good: a whole
	number from 1 to 3650, or *"never"*. *30* as built.

# FINDING FILES

*findd*(8) goes by these. What is in the index in any case, and what never is,
is said there.

*search.files*
	Whether there is an index of the person's files. Without one, folders
	are looked through at each question, by name. *true* as built.

*search.inside*
	Whether the words inside files are in the index, and not only their
	names. *true* as built.

*search.battery*
	Whether files are read for it while a battery runs down that is at 40
	percent or more. Below that none are read. *true* as built.

*search.add*
	Folders beside the home that are in the index too, such as one in
	_/shared_: a list of whole paths. No folder in _/volumes_, _/network_
	or _/phones_ is.

*search.skip*
	Folders that are left out, with all that is in them: a list of whole
	paths.

*search.built*
	Whether the folders *target*, *node_modules* and *build* in
	_~/development_ are in the index. What is in them is made again by
	programs. *false* as built.

*search.remember*
	Whether Atlas offers what was looked for before. *false* as built, and
	then it keeps none of it.

*search.kept*
	The searches that stand among the favorites of Atlas: a list of objects,
	each with its *name*, what it *looks_for* as it can be typed (see
	*search*(1)), and *in*, the whole path of the folder it looks in, without
	which it looks everywhere. With *names_alone* *true* it does not look
	inside files, and with *hidden* *true* it looks at hidden ones, too.

Each list has 256 entries at the most.

# DRIVES AND PHONES

*drives.stick*
	What the desktop does when a stick, a card or a disk is plugged in:
	*"notice"* says so in a notification, *"open"* opens it in Atlas, and
	*"nothing"* does neither. *"notice"* as built. Nothing on it is ever
	run by itself, whatever is set. While the person is away from the
	screen, or it is locked, nothing opens, and the notification waits.

*drives.disc*
	The same for a disc that is put in.

*drives.phone*
	The same for a phone, a camera or a music player, which has one
	choice more: *"photos"* has Atlas ask which photos to bring in. A
	music player has none and is told of as with *"notice"*. A phone that
	has to be unlocked first is told of, but with *"nothing"*.

*drives.everyone*
	The numbers of the drives that everyone here may use, and not only
	the person who has them plugged in, 256 at the most: a list of the
	numbers their filesystems have, as *blkid*(8) says them. It has none
	as built. It counts in the system's file alone, and *authd*(8) writes
	it when an administrator allows it in Atlas.

# KEYS THE SYSTEM FIXES

*fixed*
	A list of keys that the person's file does not change, for a machine
	whose administrator decides them, as *["trash.days", "hidden"]*. It
	counts in the system's file alone. Such a key in the person's file is
	said and passed over, and Atlas offers no change of it.

# CHANGING THE SETTINGS

Every program that goes by the files follows them while it runs. What a
person sets in Atlas is written to their own file.

A program that changes a key writes the whole file beside the old one, which
the new one then replaces, under a lock on _.files.json.lock_ in the same
folder, as *desktop.json*(5) is changed. Everything but the key stays as it
was written, a key that no program of this version knows among it.

# MISTAKES

A value of the wrong kind, a key that is not known and a key the system fixes
are each said by the file and the key, and the key keeps what it had from
before:

```
/users/ada/.config/files.json: `units` is 1023, not 1000 or 1024
/users/ada/.config/files.json: `hiden` is not a setting Atlas knows
```

An entry of a list that is written wrongly is left out, and the others stay.
A file that is not JSON is said so and is as if it were not there, and no
program writes into it.

# FILES

_/system/settings/files.json_
	The system's settings, an administrator's to write.

_~/.config/files.json_
	The person's own.

_~/.local/state/files/views.json_
	The view of each folder that the person gave one, the 2000 last
	changed.

_~/.local/state/files/folders.json_
	The folders that were opened last, the newest first.

# SEE ALSO

*desktop*(1), *desktop.json*(5), *findd*(8), *volumed*(8), *authd*(8),
*blkid*(8)
