<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1114. Administrators make groups of people's accounts with group(8)

- Status: Accepted
- Date: 2026-12-11

## Context

People on one machine share files: a family's photos, a team's
documents. Linux does it with a group that the files belong to
(`chgrp family photos; chmod 2770 photos`). Dukovo's `/system/settings/group`
was changed only by authd, and only for an account's own group,
`admins`, `elevate-without-password`, `console` and the socket groups of
apps (ADR 0477). A group of people's own could be made only by editing
the file by hand, which authd keeps but nothing checks.

Two faults waited behind that:

- **The C library reads a line of the group file whole only up to 511
  bytes.** mlibc 7.0.0 (`options/posix/generic/grp.cpp`) reads the file
  with `fgets(line, 512, file)` in `walk_file`, `getgrent` and
  `fgetgrent`. A line of 511 bytes or more with its newline is split: the
  first part is read as a group whose last member's name is cut short,
  which can be another account's name, and the rest is skipped as a
  broken line. `getgrnam`, `getgrgid`, `ls -l` and `id` of every ported
  program read through it. Nothing in authd kept a line shorter, and
  `admins`, `console` and `elevate-without-password` have the same fault.
- **A session takes at most 32 groups besides its own** (`GROUPS_MAX`,
  radix-names(2)), and drops the others without a word.

## Decision

- A group is of one of three kinds. A **custom** group has a number from
  1000 to 59999, the numbers of people's accounts, and is no account's
  own group. An **account's own group** goes with the account. Every
  other is a **system** group: root's, `admins`,
  `elevate-without-password`, `console`, services' own, sockets', and
  any number below 1000 or above 59999. `group` changes custom groups
  alone, and refuses the others with ACC-112, naming `user set` where it
  changes one. A group made by hand in the range is custom.
- `group list`, `show`, `add`, `remove`, `rename` and `members` are
  group(8). `list` and `show` read the account files, as anyone may;
  the others ask authd (`group-add`, `group-remove`, `group-rename` and
  `group-members`), which refuses everyone but root, an administrator
  inside elevate, with the same words whatever groups there are, and
  writes each change in the audit log. `list --json` and `show --json`
  are what the web console reads. The command finds ACC-110, no such
  group, itself, as `user` finds ACC-101.
- A group's name follows an account's, is no group's or account's name,
  and is none of `root`, `admins`, `elevate-without-password`,
  `console`, `nobody` and `nogroup`, nor ends in `-socket` (ACC-111). The
  system makes `admins`, `elevate-without-password` and `console` when it
  first needs them, and would find a person's group in their place; for
  the same reason an account is not given one of these names.
- A group's number is the lowest from 1000 that no account and no group
  has and no removed account or group had: the pool of accounts, so a
  group's number is never an account's. `group remove` retires the number
  before it writes the group file, as removing an account does, so that
  a crash between them leaves a retired number and the group, never a
  number given twice. Files of a removed group keep its number until
  `chgrp` gives them another. `group rename` keeps the number.
- A member is the account of a person, 1000 to 59999, and may be a
  managed account (ADR 1110); nothing puts one in a group by its kind,
  and nothing names one by it. Root, a service's and a system account are
  refused (ACC-113). An account is in at most 32 groups besides its own
  (ACC-113). Each name is kept once, in the order given.
- **The limit of a line.** A group's line is at most 510 bytes without
  its newline, which is 511 with it, the most mlibc reads whole. Every
  change authd makes to the group file checks the lines it lengthens:
  custom groups' `add` and members, and `set_member` for `admins`,
  `elevate-without-password` and `console`, so `user set --admin`,
  `--console` and `--elevate-without-password` are refused with ACC-113
  too. A line that is longer already, written by hand, still loses
  members.
- A session takes its groups as it starts, as on Linux, so a change counts
  from each member's next sign-in. `user end` ends a session when access
  must end at once. group(8) and the handbook say so.

## What it is not

- It does not make services members. Spark gives a service only the
  groups its service file names (`groups`, ADR 0477); a member line would
  do nothing. A service's account is refused with ACC-113 and its reason.
- It has no administrators of a group's own, as gpasswd's `-A` has.
  Delegated roles are ADR 0219's deferred row, and groups follow it.
- It has no group passwords and no `newgrp`: a group password is a shared
  secret.
- It does not change the groups of a running session, which the kernel
  takes at the start of a session.
- It does not tell a managed account from another. No list, answer or
  option names a member's kind of account.

## Consequences

- The web console's Groups section runs the same commands (`group list
  --json`, `add`, `remove`, `rename` and `members --set`), as an
  administrator, and says that a change counts from each person's next
  sign-in.
- The boot test `accounts` makes, changes, renames and removes a group,
  and checks each refusal.
- `docs/deferred.md` lists a group's own administrators and services as
  members.
