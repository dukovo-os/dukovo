documents.json(5) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

documents.json - how documents are saved, their earlier versions, and paper

# SYNOPSIS

_/system/settings/documents.json_

_~/.config/documents.json_

# DESCRIPTION

How the apps save what a person writes and draws, how much docd keeps of a
document's past, and the size of a new page are set in these two files: the
system's, for everyone who uses the machine, and then the person's own, which
is laid over it key by key, as *files.json*(5) is. A key the person's file does
not have keeps what the system's says, and a key neither has is as built.
Neither file has to be there.

Each is one JSON object, which has no comments:

```
{
  "saving": {
    "how": "by-itself",
    "when_leaving": false
  },
  "versions": {
    "keep": true,
    "percent": 5
  },
  "paper": "a4"
}
```

The example has each key of the person's with the value it has as built, but
for *paper*, which is that of their country then.

# SAVING

*saving.how*
	When a document is saved: *"by-itself"*, as the person works, with
	nothing for them to do, or *"when-asked"*, when they press Save.
	*"by-itself"* as built.

*saving.when_leaving*
	Whether a document that is saved when asked is also saved as the
	person goes to another window. *false* as built.

# EARLIER VERSIONS

*versions.keep*
	Whether *docd*(8) keeps earlier versions of a document. With *false*
	it keeps no new ones, and those that there are stay. *true* as built.

*versions.percent*
	How much of a drive the versions of one app may take, in percent: a
	whole number from 1 to 20. *5* as built. With less than before the
	oldest go within a day.

# PAPER

*paper*
	The size of a page in a new document: *"letter"*, 8.5 by 11 inches,
	or *"a4"*, 210 by 297 millimeters. If neither file has it, that of
	the country the computer is set to (*windowd.json*(5),
	*region.formats*).

# KEYS THE SYSTEM FIXES

*fixed*
	A list of keys that the person's file does not change, for a machine
	whose administrator decides them, as *["versions.keep"]*. It counts
	in the system's file alone. Such a key in the person's file is said
	and passed over, and Settings offers no change of it.

# CHANGING THE SETTINGS

The apps read the files when they start and follow them while they run. docd
reads them each time that it keeps a version. What a person sets in
*settings*(1) is written to their own file.

A program that changes a key writes the whole file beside the old one, which
the new one then replaces, under a lock on _.documents.json.lock_ in the same
folder, as *desktop.json*(5) is changed. Everything but the key stays as it
was written, a key that no program of this version knows among it.

# MISTAKES

A value of the wrong kind, a key that is not known and a key the system fixes
are each said by the file and the key, and the key keeps what it had from
before:

```
/users/ada/.config/documents.json: `versions.percent` is 50, not a whole number from 1 to 20
/users/ada/.config/documents.json: `papers` is not a setting DukUI knows
```

A file that is not JSON is said so and is as if it were not there, and no
program writes into it.

# FILES

_/system/settings/documents.json_
	The system's settings, an administrator's to write.

_~/.config/documents.json_
	The person's own.

# SEE ALSO

*docd*(8), *settings*(1), *files.json*(5), *desktop.json*(5), *windowd.json*(5)
