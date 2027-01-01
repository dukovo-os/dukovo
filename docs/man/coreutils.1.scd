coreutils(1) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

coreutils - the core utilities, in one program

# SYNOPSIS

_utility_ [_argument_ ...]

*coreutils* _utility_ [_argument_ ...]

*coreutils* *--list* | *--version* | *--help*

# DESCRIPTION

coreutils is the uutils project's core utilities, written in Rust,
built for Radix as one program: *ls*(1), *cp*(1), *cat*(1), *sort*(1),
*date*(1), *test*(1) and the rest of the utilities POSIX names and GNU's
core utilities have, with GNU's options. Each is a link to
_/system/commands/coreutils_ by its name, and coreutils runs the utility its
name says; *coreutils* _utility_ runs one by name. Each utility has its
own manual page.

On Dukovo, *ls*(1) also leaves out of a directory's listing the names
its _.hidden_ file lists, one a line, unless *-a* or *-A* is given: the
root's lists the links with Unix's names, such as _/dev_ and _/etc_
(*radix-files*(7)), so that *ls /* shows the folders by their plain
names.

Dukovo's *ls* also takes these options, none of which changes its output
unless it is given or, for *--subvolumes*, on a terminal (ADRs 0440 to
0443):

*--header*
	With *-l*, a line of column titles over the listing.

*--octal*
	With *-l*, each mode as four octal digits, as *0755*, before its
	letters.

*--field-colors*[=_when_]
	With *-l*, the permission letters, sizes and times in colours that
	say what they are: *r* yellow, *w* red, *x* green; small sizes faint
	and big ones yellow or red; times of the last day bold and of over
	a week ago faint. _when_ is *always*, *never*, or *auto*, the
	default: when the names are coloured and standard output is a
	terminal, so that *--color=always* into a pipe is as GNU's. The
	colours come from *LS_FIELD_COLORS*, as *read=33:write=31*, with the
	keys *read*, *write*, *run*, *special*, *none*, *directory*, *link*,
	*device*, *octal*, *small*, *big*, *huge*, *today*, *old*, *header*,
	*git-new*, *git-modified*, *git-deleted*, *git-renamed*,
	*git-ignored*, *git-conflict*, *tree*, *app-sealed*, *app-unsealed*,
	*app-data* and *subvolume*; set empty, it turns them off. Nukesh makes it from *colors.toml*(5).

*--icons*[=_when_]
	A Nerd Font icon before each name, by its type, name or ending.
	_when_ is *always*, *auto* (on a terminal, and what *--icons* alone
	means) or *never*, the default. The terminal must use a Nerd Font.

*--tree*
	Each folder named, with everything beneath it drawn as a tree under
	it, a name a line, and a last line counting its folders and files.
	With *-l*, each line keeps its columns. The names in each folder are
	those *ls* would list there, in the same order; *-a* adds the hidden
	ones but not *.* and *..*. A link to a folder is followed only with
	*-L*.

*--level*=_depth_
	With *--tree*, go no more than _depth_ folders down, from *1*, the
	folder's own names. On its own, it means *--tree* too.

*--git*
	With *-l*, in a git repository, a column of two letters for each
	file, as *git status --short* gives them: what is staged, then what
	is changed and not staged. *N* new, *M* modified, *D* deleted, *R*
	renamed, *T* its type changed, *U* in conflict, *I* ignored, *-*
	unchanged. A folder shows the most telling of what it holds. A
	listing with nothing in a repository has no column. *ls* runs
	*git*(1) for this, once a repository, with the programs that
	settings name turned off: *core.fsmonitor* and the filters
	(*gitattributes*(5)). A file that only a filter would find
	unchanged, as a new one of Git LFS's, has an *M* until you run
	*git status*, and a submodule has one only when it is at another
	commit.

*--total-size*
	With *-l*, a folder's size is what it holds: the lengths of all the
	files beneath it, each counted once and only on the folder's
	filesystem; *du -s -x --apparent-size* gives a little more, as it
	also counts each folder's own entry. *-S* sorts by it. *.* and *..*
	keep their own sizes.

*--app*
	With *-l*, a column with the app each file belongs to, before its
	name: *sealed* inside an installed bundle, in _/applications_ or a
	person's _applications_ folder, that is root's and read-only;
	*not sealed* inside one that is not, which *bundle*(1) will not
	start; *data* in the folder the app keeps a person's data in, or a
	copy of it; *temp* in its own _/tmp_, both of which *bundle*(1) says
	the place of and an administrator lists; *-* for a file of no app. A
	listing with no file of an app has no column. A folder is an app's by
	the app's short name (_applications/notes_,
	_/users/.app-data/NUMBER/notes_) or, for one from before names, by its ID, and a
	link of root's that *bundled*(8) left at an ID is followed. The app
	is named as its sealed manifest names it, otherwise by its folder's
	name.

*--subvolumes*[=_when_]
	With *-l*, *[subvolume]* after each folder that is the top of a
	Btrfs subvolume, or *[subvolume, read-only]* when nothing in it can
	be changed, as _/system_; *[snapshot]* or *[snapshot, read-only]*
	for one made as a snapshot of another, as each in _/snapshots_
	(*snap*(1), ADR 0461). _when_ is *always*, *never*, or *auto*, the
	default: when standard output is a terminal.

*--grants*
	Instead of listing each _file_, or the current folder, say who can
	reach it: each account that may read or change it, by the owners,
	modes and access lists on the way to it, and each of your apps that
	would when you run it, by what you allowed it. *reach*(1) answers,
	and its output and exit status are *ls*'s; the other options do
	not count.

# OPTIONS

*--list*
	List the utilities, one per line.

*-V*, *--version*
	Print coreutils' version.

*-h*, *--help*
	Print how to run it, and the utilities.

# EXIT STATUS

The utility's, or 1 when there is no utility by that name.

# FILES

_/system/commands/coreutils_, and a link by each utility's name.

# SEE ALSO

*systools*(1), for the administration tools, *reach*(1), *colors.toml*(5),
and *radix-posix*(7).

uutils coreutils, by the uutils contributors, under the MIT licence:
https://github.com/uutils/coreutils
