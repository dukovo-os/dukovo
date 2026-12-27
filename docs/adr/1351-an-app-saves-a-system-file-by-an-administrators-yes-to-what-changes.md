<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1351. An app saves a system file by an administrator's yes to what changes

- Status: Accepted
- Date: 2026-12-26

## Context

The Text editor opens files of the system's, such as a service's, and an
administrator wants to save them there. So does an app from the Store, which is in a
sandbox and has the files it was handed. Neither has a way to root, and none should
have one: a file that gets the better of an editor would have the way too.

ADR 1222 has one job run as root for a person's files, behind a prompt in
authd's own words. A save looks like such a job, and differs in three things. Its
rights come from the file it replaces, not from the folder. What matters in it is
not the name of a file but what changes in it. And who asks is an app, which
anybody may have written.

A mistake in such a file can keep a service, or SSH, from starting. The programs
that read these files know best what is a mistake.

## Decision

- **An app in a sandbox names no path.** It says to docd which of the files in its hands it
  means, and what that held when it read it, as a SHA-256, and sends the text in a
  sealed memory file of 20 MB at most. docd looks at the file with the person's own
  rights. So an app gets nothing asked about a file that it was not handed, or that
  the person cannot read.

- **The write is a path of its own, and not a job.** A plan of ADR 1222 can hold
  10,000 items, goes on after a mistake and can be resumed. One text over one file
  does none of that. A message with one file in it, and a child that can do nothing
  else, is less to get wrong as root.

- **Each side looks again.** docd says which file it found: its number, size,
  time and hash. authd's child, *authd --file-write*, opens it itself and believes
  none of that. It copies the text into its own memory before it reads it, since
  whoever made a memory file may still have it mapped.

- **What was looked at is what is written.** The child holds the folder and the old
  file as descriptors and both texts in its memory, from before the prompt to the
  rename. It becomes no other program after the yes. A path that leads elsewhere by
  then changes nothing, and a file that has changed by then is left as it is.

- **The prompt says what changes, in authd's words:** the name, the folder, how many
  lines are changed, added and removed, which app asks, as authd knows it, and that
  it changes Dukovo for everyone where that is so. Nothing in it is the app's to
  say. The text is not in it: 200 lines in a prompt are read by nobody.

- **The file keeps all it had beside its text:** owner, group, rights, access list
  and extended attributes. When one of them cannot be kept, nothing is written. The
  new file is beside the old one, readable by root alone until it has its rights,
  and is synced before it is renamed. After a power cut there is the old file or the
  new one.

- **Some files nobody saves so:** places that are Dukovo's own (ADR 1235), what is
  no regular file, a program that runs as its owner, a file with other names (hard
  links), and a link. The app hears which of them it is and where a link leads,
  before it asks.

- **Who is no administrator is told so before any prompt.** A password prompt that
  they cannot answer would only teach them to look for somebody else's.

- **A prompt is not to be had for the asking.** One question is open for a person at
  a time. An app whose questions the person closed three times in 10 minutes opens
  none until those are over. A question goes away with the app that asked it, or
  when it no longer waits, and counts as closed too: else an app could have prompts
  come and go without an end.

- **Nothing but the person's own doing opens one.** DukUI refuses a save as an
  administrator in all that an AI client or a web page set going. AI clients cannot
  save so at all.

- **Undo asks again.** docd keeps what the last 20 saves replaced, 60 MB at most, in
  its memory. It writes none of it down, since the text is the system's and the
  person's home is not the place for it. It is apart from the acts that Undo in Atlas
  goes through, where it would open a prompt for something that was done elsewhere.

- **The program that reads a file checks it first.** docd has a sealed list: *service
  check --input NAME* and *sshd -t -f -*. An app names the check and never a
  command. The program reads the text from its standard input, after it let go of
  everything but its output (`sysapi::walls`): of files, of the network and of the
  right to start or signal anything. It has 5 seconds and 64 KB to answer. A process
  that let go of itself cannot say how it ended, so its last line is *checked*, and
  without that line there was no check.

- **A check tells, and refuses nothing.** The app decides what to do with a mistake.
  An administrator may have a reason to save a file that is not done, and can do so
  by a terminal anyway.

## Alternatives

- **An act of file-job's plans.** Undo, resuming, a log and the ledger would come
  along, and each would need an exception for a text of the system's.
- **The child becomes file-job after the yes**, as for a job. Then descriptors and
  texts pass to another program, or it looks at everything again, and what the prompt
  said is what was there before.
- **The app gets a descriptor to write to.** What it writes then is not what the
  prompt counted, and a half-written file is there after a crash.
- **The whole difference in the prompt.** It needs a window to scroll and read in, on
  the screen that has to be the plainest of all. The app shows the difference in its
  own window.
- **The checks run in the app.** It would need both readers, in the version of the
  system that is there, and sshd's is not a library.

## Consequences

- An app can bring an administrator to save a file that does harm, when the file was
  handed to it and the administrator says yes. The prompt says how much changes, and
  the app says what.
- A program outside a sandbox can ask as well, by a path, for a file that the person
  cannot write to: the Text editor that Dukovo comes with is such a program. It gets
  no more by it than by a job of ADR 1222, whose prompt it could have too. All such
  programs count as one for the questions that were closed, since each could start
  another.
- The way back is gone when docd ends, which it does when the person has signed out.
- A file larger than 20 MB, or with a hard link, is changed in a terminal.
- A program that is to check its file needs a way to read it from its standard input,
  with nothing else at hand, and a line in docd's list.
