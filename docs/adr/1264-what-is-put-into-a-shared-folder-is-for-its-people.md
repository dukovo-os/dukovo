<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1264. What is put into a shared folder is for its people

- Status: Accepted
- Date: 2026-12-25

## Context

A folder is shared with somebody by its access list, and by its default
list with all that is made in it later. That list is the kernel's to hand
down, and it does so only as a file is made. A file that is moved into the
folder on the same drive keeps the rights it had, as with `mv`, and a copy
that keeps the rights of the old file, as `cp -p` does, takes them along. So
a person drags a letter into the folder that they share, and the other finds
a file there that they cannot open. Neither sees why.

The same in the other direction: a stick keeps no rights, and shows each
file as its owner's alone (ADR 1223). A file moved to a stick and back
would come back closed to everybody who had it.

## Decision

- **What a file job puts into a folder with a default list gets the rights
  of that list**, whether it is copied, moved on one drive or between two,
  unpacked, or put there by an administrator's job. What nobody could run
  stays so, and what its owner could only read is only read by all. No one
  gets more than the list says. A file that runs as its owner or its group
  loses that.
- **What moves within the same shared folder keeps what it has**, and so
  does what moves between two folders with the same list: a file that
  somebody closed inside a shared folder stays closed.
- **What leaves for a folder without such a list keeps what it had there.**
- **What comes from a drive that keeps no rights gets those of a new file.**
- **On one drive the rights are changed first, at the old place, and the
  file is renamed then.** A job that is cut off between the two does both
  again. In the other order it could not tell a file that it had renamed
  from one that was there. If the rename does not happen, the file gets its
  old rights back.
- **An undo gives the old rights and lists back**, exactly. The job says
  them before it changes any, so that this holds for a job that was cut off
  too, and it says them for a file that went to a drive that keeps none.
- **Files of somebody else are left as they are**, since only their owner may
  change their rights. An administrator's job changes only files of the
  folder's owner that have one name: another name could be anywhere.
- **The files that a person put into a shared folder stay as they are when
  that person gets other rights there or is taken out.** They have what a
  list says of its owner, whatever it says of them by name. So nobody is
  asked for an administrator over files that would be no different after it.
  Who is taken out does not reach them there, since the folder is closed.
- **The owner of a folder that is shared is named in its default list too.**
  What another puts there belongs to that other person, and would else be
  closed to the one who shares the folder. When the last person is taken
  away, so is the default list.
- **Somebody may be let through a folder without a look into it**, which is
  the right to search it alone. That is how a shared folder inside a closed
  one is reached.
- **A folder that lets somebody through for the first time closes all that
  lies directly in it.** A home is closed and what is in it is not: `~/work`
  is open to everybody by its own mode, as nobody came as far. So the first
  passage takes the rights of everybody else off each file and folder there,
  and gives the folder a default list with none for them, so that what is
  made there later is closed too. What lies deeper is reached through these
  alone. If the shared folder lies deeper, the next folder on the way is one
  of those that are closed, and gives passage and closes in its turn. A file
  job that puts something into such a folder takes everybody else's rights
  off it, and off nothing in it. Nothing is closed where others came through
  before, by a list, a group or the mode: what they see there was given to
  them.

## Alternatives

- **Keep the rights, as `mv` and `cp -p` do.** That is right for a command
  that says so. In a window nothing says it, and the folder's mark promises
  that its people see what is in it.
- **Ask each time.** The answer is the same each time: the folder was shared
  for this.

## Consequences

- A big folder moved into a shared one on the same drive takes a moment for
  each file in it, where a rename alone took none. One moved into a folder
  that is not shared is still one rename.
- `mv` and `cp` in a terminal do as they do elsewhere. So a folder that is
  moved into a home by `mv`, once somebody is let through that home, can be
  looked into by its name if its own mode says so.
- Once nobody is let through a folder any longer, what is in it stays closed.
  Nobody comes to it then, as before.
- The random tests of the file jobs compare who may use each file after an
  undo with who could before, on drives that keep rights and by way of one
  that does not.
