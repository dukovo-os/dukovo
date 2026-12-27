<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1110. A managed account is a Standard account with managers and rules that authd keeps

- Status: Accepted
- Date: 2026-12-11

## Context

Dukovo had two kinds of people's accounts: an administrator's, in the
`admins` group, and every other one. A family or a school that shares a
machine needs a third: an account whose person installs, signs in and
stays only as far as other people let them, as macOS Screen Time,
Windows Family Safety and ChromeOS Family Link do. Those tie their rules
to an age, and to an online account that the vendor keeps; Dukovo asks
for no age, birth date or ID, and keeps everything on the machine.

The rules that follow (web filtering, time per app, reports, asks for
other permissions) need one place to hang on: the account's kind, who
sets its rules, and where they are kept.

## Decision

- An account is an Administrator's, a Standard one, or a Managed one. A
  Managed account is a Standard account with one to eight managers:
  people's accounts that are not managed themselves. It is never an
  administrator's, never in the `console` group, and the only manager of
  an account is not removed (ACC-106 to ACC-108).
- authd(8) keeps the managers and the rules in
  `/system/state/authd/managed`, root's, mode 0600, as lines `NUMBER KEY
  VALUE`: by account number, so that a rename keeps them (ADR 0220). A
  line with a key authd does not read is kept as it is, so that a later
  release's rules survive an older authd. There is no group and nothing
  in `/system/settings`: a sandboxed app sees neither, and so never
  learns that its person is managed.
- No app and no AI client learns whether an account has managers. authd
  answers an account's rules, and the asks (ADR 1111), to root, to the
  system's own accounts, whose numbers are 100 to 999 as those of
  admind(8), sessiond(8) and notifyd(8) are, and to a manager of the
  account who gives their password, as for a change of rules. Everyone
  else, the account's own person included, has one refusal, the same
  bytes on every account. `user list` and `user show` say null for
  `managed` and `managers` to a caller authd does not tell. Asking for
  more time has one answer on every account, sent. An app in a sandbox,
  and every program it starts there, reaches no more of authd than its
  own keyring.
- A program the person runs outside a sandbox, an AI client's among
  them, is anyone else to authd, although it runs as the person.
- What tells that an account is managed reaches notifyd(8) addressed to
  the accounts that are to see it, the person and their managers, since
  every program may ask notifyd for what it keeps.
- Root, an administrator inside elevate, makes an account managed or
  Standard and names its managers. A manager who is not root changes the
  rules of the accounts they manage, after their own password, which
  their terminal pane typed in the last 15 minutes for elevate (ADR 0251)
  or now. Each change is in the audit log, and the person is told of it
  at their next sign-in and by a notification.
- Presets set the rules by what a person needs, never by age: `strict`,
  `balanced` and `light`.
- `ai-actions` is whether an AI client may take actions on the person's
  behalf: `allowed`, `ask` a manager, or `never`. An account with no
  managers has `allowed`, and a managed one with no line of it `ask`, as
  `balanced` has; `strict` sets `never` and `light` `allowed`. actionsd
  runs as the person, so the rule is asked for it: `ai-actions NUMBER`
  answers root and the system's own accounts.
- `connecting` is whether the person connects to other computers in Atlas
  (ADR 1231), and `sharing` whether they share folders with other people
  here: `allowed` or `never`, never asked for, and `allowed` where there
  is no line. `strict` sets `never` for both. `sharing` is about what
  Atlas offers and lists, not about what a terminal can do to an access
  list.
- The keys of later rules are reserved, so that their steps do not
  collide: `permission` (an app's permission: allowed, not allowed, ask a
  manager), `app-time` (a daily limit for an app), `web` (the web
  filter) and `reports` (what a manager sees of the person's use; never
  what their apps hold).

## Consequences

- `user add --managed`, `user set --managers`, `user set --not-managed`
  and `user rules` manage accounts at a terminal; the web console follows.
- Making an account Standard again takes away all its lines, those of
  later releases too, and lapses its asks.
- Nothing in Dukovo asks for or keeps a person's age. If a law someday
  needs an age signal, it is one more reserved key, set by a manager.
- A managed person does not read their own rules with `user rules`, nor
  their asks. Their sign-in says until when they may stay, and they are
  told of each change and each answer.
- Some things still differ, since a rule has to act: an install waits or
  is refused, a sign-in outside the hours or places is refused after the
  right password, and programs pause. A program that runs as the person
  also sees what is addressed to them: their notifications and the lines
  their sign-in writes to its terminal.
