<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1126. The guest signs in at the screen alone, with a number of its own, and is erased at each sign-out

- Status: Accepted
- Date: 2026-12-12

## Context

A visitor sometimes needs a computer for an hour: to read their mail, to
print a boarding pass. Giving them a person's account shows them that
person's files, and making them an account leaves their files and
passwords behind for the next visitor. A guest account that empties its
home at sign-out still leaves what is kept elsewhere: a file kept by its
user number, or a program that kept running.

What a guest leaves is kept in many places: the home, `/tmp`, the
runtime folder, the keyring, the sign-in records, the notices, the
grants bundled(8) keeps, shared memory objects, log lines and crash
reports, and a file on a removable disk. Some are kept by the account's
name and some by its user number, which a program reads and writes as
it pleases.

## Decision

- **Off at first, root turns it on.** `session guest on` makes the
  account `guest`, full name `Guest`, home `/users/guest` with the
  folders `user add` makes, marked `NUMBER guest yes` in authd's
  lifecycle file, with a disabled password line. `session guest off`
  removes it once its last session is erased, and is refused while a
  guest session runs unless `--now` ends it first. An account or a group
  named `guest` that is not the guest's keeps it from being made
  (SES-105).
- **A number of its own for each session.** The guests' block, 59000 to
  59999, is the last thousand of people's numbers, and no account made
  with `user add` or `group add` gets one. Each guest session takes the
  next number of the block in turn, and the first again after the last,
  so that what a guest left that is kept by its number is not the next
  guest's: a log line, a crash report, a shared memory object, a file on
  a removable disk. authd keeps the last number given in
  `/system/state/authd/guest-number`, so that turning the guest off and
  on again goes on in turn.
- **At the screen alone, without a password.** authd refuses the guest
  every other sign-in: a text console, SSH, the shares and NFS, and the
  web console. It refuses the guest's own requests to check or set a
  password, elevate, start a help session or keep its programs running,
  and root's to run its jobs, change or remove its account, put it in a
  group, name it a manager, and bundled's install check for it; timerd
  takes no crontab or `at` job from a number of the block, as those are
  kept by the account's name. One function, `Files::is_guest`, says
  whether an account is the guest's, and one gate, `guest::refuses`,
  turns away the requests that name it before they run, each refusal in
  words of its own, and only to a caller who may make that request at
  all. Its sessions have no group but its own, whatever the group file
  says. Its keyring lives in authd's memory alone. Its lock is a
  curtain, which no password opens or closes.
- **One guest session at a time**, as one person has one screen session.
- **Erased at sign-out, in an order a test holds.** authd stops the
  domains the session ran in, `people/guest` and its screen session's,
  with `resource_domain.stop`, which ends every process in them and below
  them at once, and waits until no process of the number is left and
  authd has reaped its own, 5 seconds at most. A process that outlives
  the stop is named in the log and keeps the old number, which reaches
  nothing of the next guest's: the home it had is root's by then, and
  the account takes a new number. Only then does it rename the home into
  `/users/.wiping`, root's, mode 0700, on the same volume, and start a
  child, `authd --erase`, that deletes it with the number's `/tmp` and
  runtime folder, while authd goes on answering. It drops the keyring and
  the notices, removes the number's sign-in records and grants file, has
  bundled forget its grants with a new request, `forget-person`, and
  removes the number's shared memory objects in `/devices/shm`. Last, it
  gives the account the next number of the block and a fresh home. The
  steps are a plan, a list a test reads, and the loop takes them one by
  one, never waiting for a disk to be emptied.
- **The guest waits for its erasing.** Until the steps are done, the
  guest's sign-in is refused (SES-103), and sessiond is told
  `guest-wiping` on the `screen-events` connection, then `guest-ready`.
- **Erased at each start of authd too.** A crash may leave a guest
  session running, a home half erased or a folder waiting to be deleted.
  authd erases the guest every time it starts, at the cost of a number. A
  guest session still running then is ended first, told to sessiond as
  `ended N forced` only once it was stopped, and never taken back by
  `screen-sessions`. A change of the account's number marks the next
  number before the files change and takes the last one's mark away
  after, so that a crash between two writes leaves the account marked;
  a mark left on a number that is not the guest's is taken away as authd
  starts.

## Consequences

- A guest's files, keyring, grants and shared memory are gone before the
  next guest signs in, and what is kept by number elsewhere is another
  number's until the block comes around after 1,000 guest sessions. By
  then logd's rotation has normally dropped the old lines. A file a
  guest wrote on a removable disk keeps its number, and the guest who
  has that number 1,000 sessions later can read it.
- authd started again holds no capability to the domains of a guest
  session from before, and the kernel lets it signal only processes
  below it: such a session's processes run on as the last number, which
  the log says, until the machine stops. They cannot reach the next
  guest's home, which is another number's, mode 0700. A kernel request
  that finds a domain below `people` by its name would let authd stop
  them; it is in [deferred.md](../deferred.md).
- System V shared memory segments and semaphore sets are not removed: the
  kernel keeps them in its tables with no way to list them by owner. It
  is in [deferred.md](../deferred.md).
- Each start of authd with the guest on takes a number of the block.
- `/users/guest` is the guest's: an account of that name, or a folder
  left there, keeps the guest off until an administrator moves it.

## Alternatives considered

- **One number for every guest, its files deleted by owner.** Finding
  every file of a number on every volume takes as long as the volumes
  are large, and a removable disk that was not there would keep its
  files for the next guest.
- **A new account name for each guest.** Notices, crontabs and records
  are kept by name too, and the sign-in screen would show a new name
  each time. One name and a fresh number keep both kinds apart.
- **Deleting the home in authd's loop.** A home of a million files
  would stop every sign-in and elevate while it went. The rename is
  quick and on the same volume; the child deletes at its own pace.
- **Ending the session's processes by signals.** A program that forks
  as it is signaled, or leaves its login session, slips past signals;
  a domain stop ends what is in the domain and below it at once.
