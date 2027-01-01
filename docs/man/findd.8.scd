findd(8) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

findd - finds a person's files and keeps their index

# SYNOPSIS

*findd*

# DESCRIPTION

findd answers *search*(1) and Atlas when they look for files, by name and by
what is inside (ADR 1230). It keeps an index of one person's files, and looks
through folders that are not in it when it is asked to.

*docd*(8) starts it as the person: two minutes after its own start, or as soon
as one of their programs connects to _/system/live/authd/files/NUMBER/find_,
where NUMBER is their account's. It ends with docd. It is not started by hand.

Apps in a sandbox do not see that socket, and so cannot ask what files there
are.

# WHAT IS IN THE INDEX

The names of the files and folders in the home folder, and the words inside
the files, except for:

- what is hidden, with a name that begins with a dot, and all that is in it;
- what is in an app of _~/applications_;
- *target*, *node_modules* and *build* in _~/development_, unless
  *search.built* is on in *files.json*(5);
- the words inside files in the folders of a Git repository. The names are
  there, and so are the words of the files at its top;
- the words inside files over 16 MB, pictures, videos and archives. Of a very
  long text the first 2 MiB count, and at most 50,000 different words.

A link to a folder is there by its name, and nothing behind it is: what it
leads to is found where it is, if that is in the index. A search in the link
itself looks through it then and there.

The folders of *search.add* in *files.json*(5) are in it as the home is, if the
person may read them, and those of *search.skip* are not. Drives that can be
taken out, other computers and phones are never in it: _/volumes_, _/network_
and _/phones_ are looked through at each question about them.

The index has names, dates, sizes, and for each word the files it is in. It has
no text that could be read. So for words in quotes the files that have all of
them are read at the question, 500 of them at the most, the best first, and the
answer says how many were not. It grows to 400 MB at the most, and after that no
more files are read: one that changes then is not found by the words it
had, and is counted as not read. It is the person's own, stays on this computer, is in no
snapshot and no backup, and goes with the account. A guest has none.

# KEEPING IT

findd watches the folders and notes a change once it was quiet for a moment.
It watches 32,000 folders at the most, and looks at the others again 15
minutes after the last time, but not on a battery. At its start it looks for
what changed while it did not run.

It takes names first and what is inside files after that, the files that were
changed last first, all of it at the lowest priority on one processor. After
each file it rests nine times as long as reading it took, so that it uses a
tenth of that processor at the most. What is more than text is read by a
*file-worker*(8) of its own each. findd reads no files, and looks for no
changes that no folder told of, while a battery that runs down is below 40
percent or the computer saves power (*tune*(8)). With *search.battery* off it
reads none on a battery at all. Names in watched folders are always kept up.

*search --status* says how far it is.

A damaged index is thrown away and made again, and what it did then is in the
log. When a second one is damaged within five minutes, the drive is likely at
fault, and findd waits that long before it makes another.

# FILES

_/system/state/files/NUMBER/_
	The person's folder for what can be made again, theirs and mode 0700,
	which *authd*(8) makes at the sign-in: *index* and the files beside
	it are findd's.

_/system/live/authd/files/NUMBER/find_
	The socket it answers at, the person's, mode 0600.

# EXIT STATUS

0 when docd ended, 1 when it cannot serve, with the reason in the log, and 2
for a mistake in the command line.

# SEE ALSO

*search*(1), *docd*(8), *files.json*(5), *atlas*(1)
