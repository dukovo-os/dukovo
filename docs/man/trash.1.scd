trash(1) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

trash - put files in the Trash, list what is there, and put it back

# SYNOPSIS

*trash* _file_...++
*trash* *--list* [*--json*]++
*trash* *--put-back* _file_...++
*trash* *--delete* [*-y*] _file_...++
*trash* *--empty* [*-y*] [_drive_]

# DESCRIPTION

trash puts each _file_, a folder with all that is in it, in the Trash, where
*rm*(1) deletes it. A link goes itself, not what it leads to.

```
$ trash notes.txt old/
$ trash --put-back notes.txt
```

The Trash is the one that Atlas and the desktop show. *docd*(8) does the work
for all of them, so *Undo* in Atlas takes back what trash did last. What is on
another drive goes to the Trash of that drive. Where a drive can have none,
trash says so and leaves the file, and *rm*(1) deletes it for good.

What is in the Trash is deleted after as many days as *files.json*(5) says, 30
as built.

When trash is ended by Ctrl+C, work that has begun goes on. Atlas shows it, and
can stop it.

# OPTIONS

*--list*
	List what is in the Trash of each drive, what went last first: when it
	went, when it is deleted for good, the size of a file, and the path it
	had. A folder has a slash behind it. A character that would change the
	terminal is shown as a question mark.

*--json*
	With *--list*: print one JSON object instead. See *JSON OUTPUT*.

*--put-back*
	Put each _file_ back where it was, and make the folders it was in again
	where they are gone. A _file_ is named by the path it had, by its name
	alone, or by its path in the Trash. Of several with one path the one
	that went last comes back. Where another file has the name now, the
	thing stays in the Trash.

*--delete*
	Delete each _file_, named as for *--put-back*, from the Trash for good.
	trash asks first.

*--empty*
	Delete all that is in the Trash for good, or only what is in that of
	_drive_, which is the name of a drive or the folder it is attached at.
	trash asks first.

*-y*, *--yes*
	With *--delete* and *--empty*: do not ask.

# JSON OUTPUT

*format*
	1.

*items*
	The things in the Trash, each with these fields:

	*path*
		Its path in the Trash.

	*was*
		The path it had, or null where the Trash does not say.

	*deleted*
		When it went to the Trash, or null.

	*goes*
		When it is deleted for good, or null where it is not by itself.

	*folder*
		Whether it is a folder.

	*size*
		The size of a file in bytes; null for a folder.

	*drive*
		Where the drive is attached that it is on.

# EXIT STATUS

0 when everything was done; 1 when something was left out, which trash names
with the reason while it does the rest, when the answer to its question was
no, or for a mistake in the command line. root has no Trash, and gets 1.

# SEE ALSO

*atlas*(1), *docd*(8), *rm*(1), *files.json*(5), *systools*(1)
