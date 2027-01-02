code-parser(8) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

code-parser - read the code of one app for its colors

# SYNOPSIS

*code-parser*

# DESCRIPTION

code-parser reads the texts that one app shows and says of them what the words
are, what can be folded, and which bracket belongs to which (ADR 1358). It is not
started by hand: *coded*(8) starts it with a socket as its standard input, whose
other end the app has.

The app sends a text once, in a memory file, and after that only what changes.
code-parser keeps a tree of each text and brings it up to date with each change.
It answers for the part that shows.

An app that brings versions of a text together (ADR 1473) asks about all of it:
which lists it has and whether their order has a meaning, which names it defines
and uses, and how many errors the grammar finds in it.

A text may come from anybody, and the library that reads it, tree-sitter, is
written in C. So the process is made without a root for a path to begin at,
without a network and without a log, and lets go of all it has by itself before
the first byte comes. What is left to it is its thread, its memory, random
numbers and the socket. It can open no file, start no program and signal nobody,
whatever is in the text.

# LANGUAGES

Markdown, with the code in its blocks and the settings at its head, JSON, also
with comments and one to a line, TOML, YAML, INI, shell, diffs, HTML, CSS, Python
and Rust. In a log it finds the time, the level and the addresses of a line.

# LIMITS

*Memory*
	1.5 GiB, by the resource domain it runs in. When the trees of an app's
	texts would take more than 1 GiB, one more is read only where it shows,
	and has no folds. YAML with more than 32000 lines is read like that too.

*Texts*
	256 at a time, each up to 200 MiB and all up to 256 MiB.

*Time*
	30 seconds for one reading of a text. One that takes longer has no
	colors. While it is read, what is typed is still heard. 2 seconds for a
	look through all of it. One that takes longer has no lists and no names.

*Lists and names*
	65536 items in the lists of a text, and 131072 names. A text with more,
	or whose parts lie more than 1024 deep in each other, has none.

A parser that comes to any other end is gone with its trees. The app asks for
another and sends its texts again. After a text ended two of them the app leaves
it without colors.

# EXIT STATUS

2 when it was started without a socket or could not let go of what it had.
Otherwise it ends when its app is gone.

# SEE ALSO

*coded*(8), *file-worker*(8)
