<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1115. An account can end on a date, and its password can be made to change at the next sign-in

- Status: Accepted
- Date: 2026-12-11

## Context

Some accounts are meant to stop: a guest's for the week, a contractor's
for a project, a child's for a school term. Linux has `usermod -e DATE`
and `chage -d 0`, which end an account on a date and make its password
change at the next sign-in. Dukovo had only `user disable`, which an
administrator has to remember to run on the day, and nothing that has a
person choose their own password once an administrator set the first
one. `elevate passwd bob` sets bob's password with bob not in the room,
so an administrator knows it until bob changes it, and nothing asks him
to.

Two things in authd decide how this can be built:

- authd checks an account's state where it checks the password, and
  tells someone with the right password that the account is disabled
  (ADR 0220). The same place can tell them it ended.
- A session that has a terminal is started by `login --session`, which
  runs before the shell. A session with no terminal, an SSH command
  without `-t` or SFTP, has nothing that could ask a question before it
  starts. The web console's sign-in is a series of steps in authd
  (ADR 0514): a password, a second step, then the session.

## Decision

- **An end date.** An account has an optional last day, `YYYY-MM-DD`,
  from the year 2000 to 9999. It is usable through that day and ends at
  the midnight after it, in the machine's time zone, read at each check:
  a change of the zone, or of daylight time, moves the end with the
  clock. From then on the account is like a disabled one. Nothing signs
  in to it, at the machine, over SSH, to a share or in the web console,
  its jobs do not run, and authd ends what runs for it. Someone with the
  right password is told the account ended (ACC-114); anyone else is told
  the password is wrong.
- **Where it is kept.** authd keeps end dates, the mark below and when
  each password was last set in `/system/state/authd/lifecycle`, root's
  alone, a line of `NUMBER KEY VALUE` each, as the managed accounts' file
  has (ADR 1110): the numbers are never given again, so a rename keeps
  the lines and a removal drops them, and a line authd does not know is
  kept as it is. The account files keep none of it, since the shadow
  fields of Linux would add a field to files that every program reads.
- **Told in time.** A person who is signed in is told by a notification
  10 minutes and 2 minutes before the end, so that they can save their
  work, and a sign-in in the last 7 days says when the account ends. authd
  looks only at the people who are signed in, when the next end is due,
  so nothing wakes while no one is.
- **A lasting administrator.** Rescue and recovery need an administrator
  whose account does not end. The administrator that must be left is one
  that is enabled and has no end date, and `user disable`, `user remove`,
  taking the right away and giving an end date to the last such account
  are refused (ACC-102, whose words say "enabled and has no end date").
- **`user enable` does not clear an end date.** An account that is
  disabled and has ended is enabled, and authd says that it has ended
  and what to run. Enabling undoes disabling and nothing else; an end
  date is another decision, and clearing it without saying would open an
  account that an administrator closed on purpose. `user set --expires
  DATE` or `--expires never` changes it, and a date that is past ends the
  account at once, so `user set` asks first at a terminal and needs
  `--yes` without one.
- **A new password at the next sign-in.** An account can be marked
  (`user set --change-password`, or at `user add`) so that its next
  sign-in with a terminal asks for the password it has and a new one, twice,
  before anything else runs: authd starts `login --session
  --change-password`. The person's own change takes the mark away, and so
  does `--no-change-password`. Root's `passwd` does not, which is how an
  administrator gives a person a first password to change. The new
  password may not be the same one, and the password policy (ADR 1116)
  applies. Three refusals end the session with nothing run, and the mark
  stays.
- **Only where a terminal can ask.** SSH without a terminal and the web
  console refuse a marked account after the password is right, with
  ACC-115, which says to sign in with a terminal: at the machine, or with
  `ssh -t`. An SSH command, SFTP or a forwarded port cannot ask a question,
  and letting one through would make the mark a request that scripts
  ignore. Jobs, shares (they have their own sharing password), the screen
  lock and `elevate` in a running session are not affected. The web
  console gets a step of its own, after the second step, in a later
  change; until then a person changes the password with a terminal.
- **The startup-trouble reset clears both.** The menu's reset of an
  administrator's password (ADR 0253) takes away the end date and the
  mark, and says so, along with enabling the account. It is for an owner
  who cannot sign in at all, at the machine itself, and an administrator
  who is locked out by an end date or a mark would be locked out of the
  way back in.
- **What authd tells, and to whom.** `lifecycle NAME` answers an account's
  end date, mark and when its password was set, to root and to the account
  itself. `user show` reads it; `user list` asks it for each account when
  run as root, to show `ended` where it shows `disabled`, and shows
  `disabled` for an account that is both. dukovo-check treats an account
  that ended as it does a disabled one.

## What it is not

- It is not a password that expires. NIST SP 800-63B-4 advises against a
  change on a schedule (ADR 1116), and an end date is the account's, not
  the password's.
- It does not delete anything. The account's files, keys and password are
  kept, and a new end date opens it again.
- It does not end an account at a time of day. The last day is the unit
  people give, and the end is its midnight.

## Consequences

- An account whose end passed cannot be signed in to by a program that
  held no session before: new shares, NFS and SSH sign-ins are refused as
  a disabled account's are.
- The boot tests `accounts` and `signin` end an account, open it, change a
  marked password at a console, and check the refusals; the SSH test
  checks that `ssh bob true` is refused with ACC-115.
- The web console asks a marked account for its new password after the
  password and the second step, never before the second step: a password
  alone must not set another. authd keeps the password the sign-in began
  with until then, to reseal the keyring under the new one; a passkey
  alone is refused with ACC-115, as Windows asks for the password, not a
  PIN, when one must change. The console's pages show and set an
  account's end date and mark. `docs/deferred.md` lists a password that
  expires after a time.

## Alternatives considered

- **Shadow fields in the password file** (`chage`'s expire and last-change
  days). The password file is read by programs that expect its form, and
  a day count since 1970 is no way to give a person a date. A file of
  authd's own keeps it with the managed accounts' file's rules.
- **A job at the end date** (`at` or cron running `user disable`). It
  would not survive a change of the clocks, would need `timerd`, and would
  leave the account disabled with no record of why; the end date is a fact
  of the account that `user show` can say.
- **Clearing the end date when an account is enabled.** It is the shorter
  path for a person who disabled and enabled an account in the same
  hour, but it also opens accounts that were closed on purpose.
- **Asking at an SSH command without a terminal by prompting on the
  channel.** There is no promise a client shows it, and a script would
  hang. Refusing with words that say what to do is honest.
