<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1116. An optional password policy of length, common passwords and the account's name, off by default

- Status: Accepted
- Date: 2026-12-11

## Context

ADR 0218 made the account a name and a password, which may be empty, and
forces no rule on it: an empty or short password gets a warning and the
person decides. That fits a home machine, whose owner is its one
administrator and may know best. A school, a small office or a family
with children's accounts may want the machine to refuse the passwords that
are guessed first. Every Linux has `pam_pwquality` for it, and none of the
defaults it ships with is good: most ask for a mix of capital letters,
digits and symbols, which makes people write `Password1!`.

NIST SP 800-63B-4 (2025), Digital Identity Guidelines: Authentication and
Authenticator Management, says what a password rule should be:

- A password used alone, as the only step of a sign-in, has at least 15
  characters (3.1.1.2); one used with another step may have 8.
- A verifier allows at least 64 characters, and takes any printing
  character, spaces too.
- A verifier checks a new password against a blocklist of passwords that
  are common, expected or leaked, and refuses one that is on it.
- A verifier does not impose composition rules, such as a capital letter
  and a digit, and does not require a password to be changed on a
  schedule; it requires a change only when the password may be known to
  someone else.

## Decision

- **A policy of three rules.** When an administrator turns it on, authd
  refuses a new password that has fewer characters than the least length,
  that is on the list of common passwords, or that holds the account's
  name. Each is a rule `user policy on` sets: `--least N` from 8 to 64
  (15 by default, the standard's number for a password alone),
  `--allow-common` and `--allow-name` let the last two through. Length
  counts characters, not bytes, and 64 is the most the policy asks for;
  nothing refuses a longer password.
- **No composition rules, no periodic change.** The policy has no rule
  about kinds of characters, and no password is asked to change after a
  time. Both are what the standard advises against, since they lead to
  passwords that are easier to guess. A mark to change a password at the
  next sign-in (ADR 1115) is an administrator's act, not a schedule.
- **Off by default.** ADR 0218 forces nothing, and a home machine's owner
  decides what their password is. The policy is on only where an
  administrator turned it on with `elevate user policy on`. Off, the
  warning an empty or short password gets also names a common one.
- **Where it is kept.** `/system/settings/password-policy`, a file of
  `least N`, `common yes|no` and `name yes|no` lines, root's to write
  (only authd does) and anyone's to read, so that `user add`, `passwd` and
  `login` tell a person that a password will be refused before they send it. authd
  decides: the commands' reading is a courtesy, and a policy a command
  cannot read is left to authd. Absent, it is off.
- **Where authd applies it.** To `add`, to `passwd`, the person's own and
  root's, and to the startup-trouble menu's `reset`. Not to the owner's
  first password, since no policy can be set before the first account, and
  not to the password a person already has: it is checked when it is set.
- **A policy that cannot be read refuses.** A setting meant to keep weak
  passwords out does not let them in when it breaks. The one exception is
  `reset`: recovery waits on nothing, so it passes over a policy it cannot
  read, and the log says so. A refusal says so in the same line (ACC-116).
- **The list.** `/system/resources/passwords/common`: the passwords people
  use most, lowercase, one a line, in byte order, from the data of
  zxcvbn (MIT license), made by a port that carries only data. A password is
  looked up lowercased, by binary search. A list that is not there is said
  once in the log, and the other rules hold.
- **The account's name.** A password that holds the account's name, in any
  case, when the name has 3 characters or more: a shorter name is in too many
  words to refuse for.

## What it is not

- It is not a measure of strength. It refuses the passwords that are
  guessed first, and a long one that is not on the list is taken.
- It does not check the passwords that are already set. It cannot: it
  has no more than their hashes.
- It does not check against leaked passwords online. Nothing leaves the
  machine.

## Consequences

- `user policy` shows the policy to anyone, with `--json` for the web
  console, and `on` and `off` change it as an administrator. `passwd`,
  `user add` and the new password at a sign-in (ADR 1115) refuse and say
  which rule.
- The handbook's users chapter says what the rules are and that there are
  no others.
- `docs/deferred.md` lists a password that expires after a time as not
  done, with the standard's reason.

## Alternatives considered

- **`pam_pwquality`'s rules**: a minimum of character classes and a
  score. They are what the standard advises against, and the score
  rejects a good passphrase of ordinary words.
- **On by default.** It would refuse the empty password that a home
  machine's owner chose on purpose, which ADR 0218 lets them do, and it
  would refuse the first password of the first account before anything
  could say why.
- **A check of the password on the list in each command.** The list is
  400 KB and its checking is authd's; a command that reads it would
  decide for itself what authd decides. authd decides, and the commands
  read the small policy file only.
- **A lowest length of 8, as the standard allows with a second step.** A
  password is the only step of a sign-in on a machine that has no second
  step set up, and 15 is the safe default; `--least 8` is there for
  where a second step is required.
