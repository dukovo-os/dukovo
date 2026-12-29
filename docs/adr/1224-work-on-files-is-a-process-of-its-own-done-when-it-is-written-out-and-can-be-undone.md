<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1224. Work on files is a process of its own, done when it is written out, and can be undone

- Status: Accepted
- Date: 2026-12-23

## Context

Files are lost where nothing seems to go wrong: a stick is pulled out when the
bar is at its end but the kernel still holds what was copied; a move takes the
old file away before the new one is on the disk; another program saves a file
while it is copied; a copy that was cut off has the name of the whole file.
And people wait where they need not, as when a delete counts a hundred thousand
files before it takes the first away.

## Decision

- **file-job(8) does one piece of work and ends.** The plan comes on a pipe,
  and what it did, what it left out and the steps that undo it go out on
  another. The same program does it for a person and, after an administrator's
  yes, as root (ADR 1222).
- **A name stands for a whole file.** A copy is written beside its place as
  `.NAME.part-XXXXXXXXXX` and gets its name at the end, with a rename that
  replaces nothing (ADR 1236).
- **Done means done.** On a drive that can be taken out, and on another
  computer's, a copy gets its name only once it is written out, and only then
  counts. With "Check it after" it is read back from the drive itself (ADR 1237).
- **A move takes the old file away last**: once the copy is written out, is
  seen in its place, and the old file is as it was when it was read. A file that
  somebody changed meanwhile stays, and is named at the end.
- **A delete counts nothing first.** It takes one call for a file and begins
  at once. A folder goes last, once all in it is gone, so whoever sees it
  knows that the delete is not done. What goes to the Trash goes with one
  rename, however much is in it.
- **The job never leaves its ground.** Every folder is reached from one that is
  held open, a part of the path at a time and never through a link. It does
  not go on into another drive when it deletes.
- **Trouble with one file does not end the job.** The file is left out and
  named at the end. What stops everything, a full drive or one that was taken
  out, holds the job until it is gone.
- **A job notes the steps it took**, each file with its number on its drive,
  its size and its time. An undo is a job that goes through them backwards and
  leaves alone what is another file by now, or was changed, and a folder in
  which something was; it notes steps too, which is the redo. The steps of what
  is finished go out every few seconds, so that an undo has them after a crash,
  too. A job that was cut off finds by them, and by the parts that bear its
  mark, what is done already. docd keeps in memory what it cannot write down
  yet, and writes it once it can.
- **As root it touches only what was there at the yes.** The kernel sets the time
  at which anything of a file was changed last. A file with a later one is left
  out, looked at right before it is taken, with no wait in between.

The order of a move's steps was checked first with a model in TLA+
(`file-job/tla/FileMove.tla`), with the power cut at every moment and another
program changing either file; each rule above that is taken out of it loses a
file. The program itself runs on a model of a computer's files in its tests:
25,000 jobs by chance each with an error at any call, a power cut, a drive that
goes, a stop, or a change by somebody else, and with an undo and a redo after
them.

## Alternatives

- **A thread of docd's.** A call to a drive that does not answer cannot be
  taken back, and a program with a thread that hangs cannot end.
- **Copying onto the final name, as cp does.** Half a film then looks like
  a film.
- **Counting first, to show a true bar.** The count of a large folder takes as
  long as its delete. A copy is counted while it runs, and its bar begins
  without an end.
- **The kernel moves a file and takes the old one away only if it is still
  the same.** There is no such call on any system, and a file that a program
  holds open could still be written a moment later. The look right before is
  what remains.

## Consequences

- A copy to a stick seems slower than elsewhere, by the time in which other
  systems say that it is done and it is not.
- A folder with a hundred thousand files takes a moment to be deleted for good
  and is seen for that long. To the Trash it goes at once.
- Between the last look at a file and its going away is one call of the
  kernel's, in which another program can still write to it.
- FAT and exFAT keep times to two seconds and none that only the kernel sets.
  There a job as root goes by the time that anyone who may write the drive can
  set; since ADR 1223 that is its owner alone.
