file-job(8) "Dukovo" "Dukovo Manual"

; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

# NAME

file-job - do one piece of work on files

# SYNOPSIS

*file-job* [_descriptor_]

# DESCRIPTION

file-job copies, moves, links, throws away, puts back, deletes or makes files,
changes who may use them, packs them into an archive or unpacks one, or undoes
what another file-job did (ADR 1224). It
does one plan and ends. *docd*(8) starts it for the person's programs, and
*authd*(8) as root for what an administrator allowed; on a console, *cp*(1),
*mv*(1) and *rm*(1) do the like.

It reads one JSON object a line on standard input: the plan, what the plan is
about, the word to begin, and then what the person says while it runs: to
pause, to go on, to stop, and what to do where a name is taken. On standard
output it writes, a line each, how far it is, what it asks, what it left out
and the steps to undo it. If standard output closes, it stops as if it were
told to.

With a _descriptor_, the number of one that was left open for it, the plan alone
comes on standard input, and what is said while it runs on that descriptor.
A job as root is only done this way: its plan comes from authd, which checked
it, and the person's docd says only the rest.

# WHAT IT PROMISES

A copy is written beside its place as _.NAME.part-XXXXXXXXXX_ and gets its
name once it is whole; on a drive that can be taken out, once it is written
out. Nothing is replaced that the person did not choose to replace, and that
goes to the Trash first. A move takes the old file away last, and only if
nobody changed it since it was read.

Only what the person was shown is touched: another file that has the name by
then stays, and is named at the end. A folder counts as the one that was shown
whatever came into it since, and so does a file that a program writes to,
unless it is to be deleted for good or replaced.

It follows no links, and a delete does not go into another drive that is
attached in the folder. A file it cannot read or write is left out and named
at the end; a drive that is full or was taken out holds the job until there is
room or the drive is back. It looks every second for the one that was taken out
and knows it by its number (_/system/live/disk/drives.json_), so another drive
of the same name gets nothing unless it is told to go on.

A job can be told to write down what came to its place, as "Bring in photos"
is: a line for each file in a ledger, once the file is written out and, if
copies are checked, was read back. A move takes the old file away after that.
A job as root writes none down.

A stop keeps what is whole and takes away what is not. After a power cut, what
is half copied stays with its _.part-_ name until docd has the job go on or be
cleared.

# ARCHIVES

file-job packs files into a ZIP, 7Z or TAR.ZST by itself, since a packer reads
no meaning into what it packs. It reads no archive: *file-worker*(8) does that,
and says one thing after another with its name, its size and what is in it.
file-job makes the files, below the folder it was told and nowhere else: it
follows no link that the archive or anybody else puts in the way, and leaves out
devices and what lies outside. A password never stands in the plan; docd
answers it when file-job asks.

# EXIT STATUS

0 when it did the plan, also if some files were left out or it was stopped;
1 when the plan cannot be read or not begun, with the reason on standard
error; 2 for a mistake in the command line.

# SEE ALSO

*docd*(8), *file-worker*(8), *authd*(8), *cp*(1), *mv*(1), *rm*(1)
