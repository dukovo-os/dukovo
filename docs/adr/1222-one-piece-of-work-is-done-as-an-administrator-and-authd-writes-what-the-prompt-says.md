<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1222. One piece of work is done as an administrator, and authd writes what the prompt says

- Status: Accepted
- Date: 2026-12-23

## Context

Now and then a person has to change a file that is not theirs: a setting
under `/system/settings`, what another account left in a shared folder, a
backup of root's. File managers elsewhere solve this in one of two ways.
Some can be started as root, and then a program with a large window, with
previews and with everything it draws from strangers' files has every right
on the machine. Others ask for a password for "an operation", and the words
of the question come from the program that wants the right.

Dukovo's trusted prompt (ADR 1123) is drawn by sessiond on a screen that no
program of the person's reads or draws on. For `elevate` it shows a command
line, which means something to whoever typed it. A copy of 200 files that a
person made with the mouse has no such line, and what a program says that it
is about to do is worth nothing.

A drive raises the same question twice more: who may say that a stick is for
everyone here (ADR 1223), and where the password of a drive that BitLocker
locked is typed.

## Decision

- **The file manager never runs as root, and there is no way to start it so.**
  What needs an administrator is one job: a copy, a move, a change of
  rights. docd, the person's file service (ADR 1220), sends its plan to
  authd, authd asks, and `file-job` does that one plan as root and ends. The
  next job is asked for anew. Looking into a closed folder is such a job too:
  it lists names, sizes and dates in that folder and those inside for the one
  connection that asked, for five minutes at the most, and opens no file.
- **authd takes the question from a docd that it started itself**, which it
  knows by the process at the other end of the connection, and only for an
  administrator who sits at a screen session of theirs. The prompt opens on
  the screen that the program was started from. Over SSH there is no such
  screen, and `elevate` is there.
- **authd writes every word of the prompt from the plan**: what is done, with
  how many files, their names, from where to where. Then it says what else it
  means: that it changes the system for everyone, that everyone may change the
  files from then on, that something is closed to the person and may be open to
  others where it goes, that a name is in use already, that nothing brings a
  deleted file back. What belongs to the system and what is closed to the
  person is listed first, whatever is done with it. Only names are anyone
  else's. They are cut to a length, and a character that shows nothing, turns
  the text around or closes a quotation mark is written out, so that no name
  can carry on authd's sentence.
- **Every right that a job gives is said**: whom the files belong to
  afterwards, which people and groups may do what, that a program runs as its
  owner or its group, that what is in a folder is closed to others. Ownership
  and the right to change come first, and of these what is the system's. The
  group that everyone here is in counts as everyone. An undo is said in the
  same way: that a file had such rights before is only docd's word, and the
  prompt does not repeat it. A plan with more kinds of rights than fit in two
  lines of the prompt is refused, since nobody can say yes to what they are
  not told.
- **What comes out of a Trash lies in one**, the person's or somebody else's,
  in a home or on a drive, by its path. The prompt says whose it is. Anything
  else that a plan calls so is refused, by docd and by authd.
- **A child of authd's reads the plan, not authd.** authd has everyone's keys
  in its memory and answers every sign-in, so it neither waits for docd to
  write nor opens one of the files. The child is root with the tree alone: no
  network, no clock, nothing of the asker's but the three descriptors of the
  question. It refuses what no plan may ask, looks at the files, tells authd
  the words, and waits. On authd's word it hands the same plan to `file-job`
  and becomes it. The plan is read once, so what the prompt said and what is
  done cannot differ. Without a yes authd lets go of it and it ends.
- **The child notes what each file is, and the job leaves out what is
  something else by then.** The drive, the number, the times and the size of
  each file go into the plan before the prompt opens. Whoever swaps a file
  while the prompt is open gets nothing done with the new one, and the job
  says that it left it out. The times that docd wrote are thrown away. The
  job walks by descriptor, one part of a path at a time, and follows no link.
  An item that is in all of this as it was noted is the one that was shown,
  also when its time is after the yes, as with the files of a camera whose
  clock is ahead. For what is in a folder the time of change tells: whatever
  has one after the yes is left out. A time that this computer's clock has not
  come to yet was set before, by another clock, and says nothing against the
  file; only in the folder of another computer, which has a clock of its own,
  that file is left out too.
- **A refusal before the yes says nothing about the disk.** Root sees into
  folders that are closed to the person. If authd refused a plan because a
  file is not there, any program of the person's could ask what is in them.
  So a plan is refused for its own words only, the prompt opens for a file
  that is gone too, and the job says afterwards what it did not find.
- **What nobody may do, no password allows**: a place that belongs to the
  system (ADR 1235), more than 10,000 items, a path that is not whole.
- **What a job makes belongs to the owner of the folder** it is made in, so a
  person's own folders do not fill with files of root's. Nobody else may write
  to it: a copy takes no access list with it, and no right of a group or of
  everyone to write, as with root's `cp`. Such rights were for the place that
  the file was in, and the prompt does not name them.
- **A move is a rename only where that opens nothing.** A renamed file keeps
  its owner, its rights and whoever has it open. That is right between folders
  of one owner in which nobody else writes, and in a folder in which everyone
  writes. Everywhere else, and always on the way into the system's settings or
  out of them, the file is copied and the old one deleted. The prompt says of a
  link that goes to the settings that whoever can change what it leads to
  changes them.
- **Three wrong passwords close the prompt**, and each waits as anywhere else.
  A member of `elevate-without-password` is not asked, and the audit log has a
  line all the same, as it has for every job: who allowed it and how, and the
  words of the prompt.
- **An administrator's job that was cut off can be gone on with**, with a
  prompt of its own that says so. Clearing what a job left behind never needs
  root: the job that is gone on with does it, by the mark that its own
  half-made files have in their names.
- **The same prompt has two questions about drives.** Whether a drive is for
  everyone here is an administrator's to say, in authd's words, with the
  drive's name, size and format. The password or recovery key of a locked
  drive is asked for in a prompt of its own, so that the program that wants
  the drive open never has it. A drive holds what a stranger wrote, and so
  another child of authd's reads it and tries the keys. A person may have a
  key kept in their keyring (ADR 0393), under the number that BitLocker gave
  the drive and not under its name; it is tried before anything is asked, and
  kept only after it opened the drive. The yes is for the drive that the prompt
  showed: another one with its name or its device by then is left alone.

## Alternatives

- **The file manager as root, on request.** One fault in a preview is then
  the whole machine, and a window left open is an administrator's for the
  next who sits down.
- **`elevate` with a command line for each job.** Two hundred files do not fit
  in a line that anybody reads, and a name can be made to look like an option.
- **A right that lasts**, as `elevate` gives a terminal pane for 15 minutes.
  In a terminal the person types what is done. In a window any program of
  theirs could have docd do the next thing without a word.
- **A prompt whose words docd writes.** docd runs with the person's rights, and
  what can change a program of theirs could change its words.
- **authd does the work itself.** A copy takes minutes, and a fault in it
  would be a fault in the program that keeps the accounts.
- **Files as they are when the yes comes.** The prompt would then be about
  names, and what has a name can be swapped while the person reads.

## Consequences

- One job, one password. Someone who changes twenty settings by hand works in
  a terminal with `elevate`, and that is meant so.
- A file that a service rewrites every second is left out of an
  administrator's job, since it is another by the time of the yes. The job
  names it, and it can be tried again.
- FAT and exFAT keep no time that only the kernel sets, and number a file by
  its place in the folder. So a file there is known by its place, its size and
  its date alone, and what lies in a folder there by its date.
- A job that needs an administrator cannot be started from an SSH session
  through docd.
- `file-job` is a program that runs as root on a plan that began in a
  program of the person's. Its reader takes a plan of 16 MiB at the most,
  and its walk is held against links and swaps by its own tests.
