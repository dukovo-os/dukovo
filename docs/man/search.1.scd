search(1) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

search - find files by name and by what is inside

# SYNOPSIS

*search* [_option_ ...] _word_ ...

*search* *--status* [*--json*]

*search* *--again* _folder_

# DESCRIPTION

search lists the files and folders of the person who asks that have all the
_words_, in their names or inside, the best first: those whose names begin
with them, those with a word in the name that does, those that have them
anywhere in the name, and then those that have them inside. Among equals the
ones that were opened often and lately come first. Capital letters and accents
do not matter. When nothing has the words, names that differ from them in one
letter are shown, and search says so.

*findd*(8) answers from its index, which has the home folder and the folders
that the person added in *files.json*(5). Another folder that *--in* names is
looked through then and there, which takes longer; search says so on standard
error, and that it went by names alone unless *--inside* was given. It says
there, too, how many folders could not be read, with the first of them, and for
words in quotes how many files were not read for them: 500 files are read for
them at the most.

# WORDS

Each word has to be there. What else can be said is typed among them, as in
Atlas's search box. The shell has uses of its own for _<_, _>_ and quotation
marks, so a word with one of them goes into single quotes:

*"*_words_*"*
	These very words, one after the other. The shell takes such quotes
	away, so they go into single ones: *search '"due in april"'*.

*-*_word_
	Without this word. It goes after a *--*, so that it is not taken for
	an option. *-kind:*_kind_ leaves a kind out.

*kind:*_kind_
	Files of a kind: *picture*, *video*, *song*, *document*, *text*,
	*archive*, *program*, *folder* or *other*, or those with an ending,
	such as *kind:pdf*. Several kinds, with commas between them or each
	with its *kind:*, find files of any.

*changed:*_when_
	Files that were changed *today*, *yesterday*, in the last 7 days
	(*week*), 30 days (*month*) or 365 days (*year*), or on a day
	(*2026-12-24*), in a month (*2026-12*) or a year (*2026*). A *>*
	before the day is for after it and a *<* for before it, and
	*2026-01..2026-03* goes from the one through the other.

*size:*_size_
	Files larger than *size:>10mb* or smaller than *size:<2gb*, or
	between two sizes, *size:1mb..5mb*. *kb*, *mb*, *gb* and *tb* are
	powers of 1000, and *kib*, *mib*, *gib* and *tib* of 1024. With no
	words beside it, *size:>10mb* lists the largest first.

What only looks like one of these is a word.

# OPTIONS

*--in* _folder_
	Only what is in this folder, or in one of several.

*--kind* _kind_; *--changed* _when_
	The same as *kind:* and *changed:* among the words.

*--inside*
	Reads what is inside files in the folders of *--in* that are not in the
	index, too, and in those that it knows only the names of.

*--names*
	Goes by names alone.

*--json*
	Writes a JSON document: *files*, each with its *path*, *kind*,
	*size*, when it was *changed* and what it was *found_by*; how many
	were *found*; the folders *not_indexed*, which were looked through;
	those that the index knows *names_only* of, though words inside were
	looked for; how many files are *unread* so far; whether
	*names_missing* is true, while the index does not have all names yet;
	how many *folders_unread* could not be read, with the path of the
	*first_folder_unread*; and how many files are *unchecked_for_quotes*,
	not read for the words in quotes.

*-0*, *--null*
	Ends each path with a null byte and not with a new line, for
	*xargs -0*.

*--status*
	How far the index is, how large, and what is in it.

*--again* _folder_
	Has the folder, one that is in the index, looked through and its files
	read anew.

Without *--json* there is one path on each line. At most 10,000 are listed, and
the number of the others is said on standard error, as is all that is no path.

# EXIT STATUS

0 when something was found, 1 when nothing was, and 2 when something kept
search from looking or for a mistake in the command line.

# EXAMPLES

The documents about a tax return that were changed this year:

```
search tax return --kind document --changed year
```

Everything over 100 MB in a folder:

```
search 'size:>100mb' --in ~/downloads
```

# SEE ALSO

*findd*(8), *files.json*(5), *atlas*(1), *find*(1), *grep*(1)
