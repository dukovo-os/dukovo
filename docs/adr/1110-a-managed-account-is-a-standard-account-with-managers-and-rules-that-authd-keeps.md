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
- authd answers an account's rules to root, to the account and to its
  managers, and anyone else has one refusal whether the account is
  managed or not. An app in a sandbox, and every program it starts
  there, reaches no more of authd than its own keyring: every other
  request, for the rules, the asks or more time, has one refusal on every
  account, and `user list` and `user show` say null for `managed` and
  `managers`. No app learns whether its person is managed. A program the person runs outside a
  sandbox acts with all their rights, and could run `user rules` itself:
  authd does not try to tell such programs apart.
- Root, an administrator inside elevate, makes an account managed or
  Standard and names its managers. A manager who is not root changes the
  rules of the accounts they manage, after their own password, which
  their terminal pane typed in the last 15 minutes for elevate (ADR 0251)
  or now. Root, the account's person and its managers read the rules;
  each change is in the audit log, and the person is told of it at their
  next sign-in and by a notification.
- Presets set the rules by what a person needs, never by age: `strict`,
  `balanced` and `light`.
- The keys of later rules are reserved, so that their steps do not
  collide: `permission` (an app's permission: allowed, not allowed, ask a
  manager), `app-time` (a daily limit for an app), `web` (the web
  filter), `reports` (what a manager sees of the person's use; never what
  their apps hold) and `ai-actions` (actions an app takes on the
  person's behalf: allowed, ask, never).

## Consequences

- `user add --managed`, `user set --managers`, `user set --not-managed`
  and `user rules` manage accounts at a terminal; the web console follows.
- Making an account Standard again takes away all its lines, those of
  later releases too, and lapses its asks.
- Nothing in Dukovo asks for or keeps a person's age. If a law someday
  needs an age signal, it is one more reserved key, set by a manager.
