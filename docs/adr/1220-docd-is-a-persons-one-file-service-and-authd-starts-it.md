<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1220. docd is a person's one file service, and authd starts it

- Status: Accepted
- Date: 2026-12-23

## Context

A file manager that copies files itself has the copy end with its window. The
desktop, which shows files too, needs the same code again; an undo in one
window knows nothing of what another did; and a crash leaves half a folder.

A service does away with that, but one more program with a person's rights
raises two questions: how the person's programs know that they talk to the
real one, and who has it end.

## Decision

- **docd(8) is the file service of one person**, for as long as they are
  signed in anywhere. Atlas, the desktop and Settings ask it for each piece of
  work, in one JSON object a line (`file_work::ask`). There is one list of what
  runs and one history to undo, whichever window asked.
- **authd makes its socket and starts it at the first connection**, at
  `/system/live/authd/files/NUMBER/files`, in a folder of root's and with the
  mode 0600: no program of the person's can take docd's place, and no other
  person reaches it. The desktop follows the work and so has docd run from the
  sign-in on; at a console, a person who never touches a file has none.
- **docd ends with the person's last session.** authd tells it, it has its
  jobs stop between two files, writes down how far each is, and is gone within
  10 seconds. Before that the sign-out names what runs, so that the
  person can wait for it.
- **authd may be started again while docd works.** It finds the docds that run
  by their process numbers in the same folder, and starts no second beside one.
- **The service waits for nothing.** One thread has the state and is told one
  thing at a time; reading a drive, writing a record and each connection have
  threads of their own. A program that does not read its answers is let go
  once 32 MiB wait for it, and one that asks without end gets its turn after
  the others'.
- **Each job is a process of its own**, file-job(8) (ADR 1224), so that a
  drive that hangs holds up its own job alone. Jobs on different disks run side
  by side. Of those on one disk the first goes first, but each begins at once
  and is paused only after a second, so that a small one never waits for a large
  one.
- **What was done last can be undone**: the last 100 acts, in the order they
  were done, and kept in memory. Undoing what an administrator allowed takes
  an administrator again.
- **A job that runs for more than 5 seconds has a record** in
  `~/.local/state/files/jobs`. After a crash or a power cut the person is
  offered to go on with it.
- **The desktop tells of the work**, not docd: that a long job ended, waits for
  the person or was cut off, and how far the work is, on Atlas's button. Only
  the desktop knows whether Atlas is in front and shows it already, and
  notifyd(8) takes from a desktop what is said to its own person alone.
- **Files leave the Trash 30 days after docd first saw them there**, or as
  files.json(5) says, and both days are by a clock that timed(8) had set. A
  computer whose battery is empty starts in another year, and deletes nothing.

## Alternatives

- **One service as root for all.** It would have to act as each person in
  turn, and a fault in it would be a fault in everybody's files.
- **The work in Atlas, and in a library for the rest.** The library is there
  (`file-job`), but the list, the history and what goes on after a window is
  closed need one place.
- **Spark starts it.** Spark's services are the computer's, with settings of
  the administrator's. authd has the people's sessions, and knows when the
  last of them ends.

## Consequences

- Confined apps cannot reach docd by this socket: it is in no app's view. They
  have one of their own, by which they can ask for less (ADR 1221).
- `rm`, `cp` and `mv` do not go through docd, as on every other system, and
  have no undo.
- What was done before a sign-out cannot be undone after it, but what is in
  the Trash can be put back.
