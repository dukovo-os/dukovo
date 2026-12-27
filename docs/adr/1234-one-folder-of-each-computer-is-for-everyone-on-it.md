<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1234. One folder of each computer is for everyone on it

- Status: Accepted
- Date: 2026-12-25

## Context

Each home is closed to all but its owner. A family or a lab that uses one
computer still has files that are everyone's: the holiday photos, a list,
the manual of the machine in the corner. Sharing a folder of one's own by
its access list gives each file an owner who has to be asked, and a new
account has to be let in by each person who shares.

Unix gives such a folder a group. Its members stand in the group file by
name, a line that the C library reads up to 512 bytes long, and somebody
has to add each new account.

## Decision

- **`/shared/everyone` is the folder of everyone here.** authd(8) makes it
  when it is not there: root's and of the group `everyone`, mode 2775,
  with a default list that names the group. So what one person puts there
  the others may change and take away, wherever it came from (ADR 1264).
  The folder itself is the system's, and nobody renames or deletes it by hand
  (ADR 1235). One that an administrator gave other rights keeps them.
- **The group `everyone`, number 14, has every person's account in it, and
  the group file names nobody.** authd gives it to each session of a
  person, beside the groups that list them. A new account needs nothing,
  and the line does not grow. No other group takes the name.
- **The guest is not in it.** Anyone may look into the folder, and so may
  the guest, whose files go at the sign-out and who leaves nothing there.
  Services are not in it either.
- **A file that is deleted there goes to the Trash of whoever deleted it**,
  and comes back with the owner and the rights it had. For that each person
  has a Trash in `/shared` itself, `.Trash-NUMBER`, as on any other drive.
  Only root may make a folder there, so authd makes it as the person's file
  service starts. `/shared` is a part of the system's drive that is attached
  apart, and into the Trash in a home a file from there can only be copied,
  which would make it the property of whoever deleted it. The Trash there
  goes into the archive with a home, and is deleted with one.
- **Atlas shows it once the computer has a second person's account.**
  Before that it is one more empty place.

## Alternatives

- **A mode for everyone, 2777.** Services and the guest could write there
  too, and what a program makes is still closed to others unless it asks
  for more than most do.
- **The sticky bit, as `/tmp` has it.** Then nobody takes away what another
  put there, and the folder fills with what only one person can delete.
- **A folder in each home that the others see.** It answers whose a file
  is, which here is the wrong question.

## Consequences

- `id` in a session shows the group; `getent group everyone` shows no
  members, and `group show everyone` names them all.
- Whoever has an account here can delete what is in there. Snapshots keep
  earlier versions of it as of everything else.
- An administrator who wants no such folder takes the group's rights from it.
