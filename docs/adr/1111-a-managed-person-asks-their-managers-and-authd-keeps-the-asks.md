<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1111. A managed person asks their managers, and authd keeps the asks

- Status: Accepted
- Date: 2026-12-11

## Context

A rule that only refuses teaches a person to look for a way around it.
The rules of a managed account (ADR 1110) let its person ask instead: for
an app, or for more time. The asks need one queue that every place where
a person asks fills, and that every place where a manager answers reads:
the `user` command now, the web console and the desktop later.

## Decision

- authd(8) keeps the asks in `/system/state/authd/asks`, root's, mode
  0600: a first line `next N`, then one JSON line for each ask, with its
  number, the account, its kind (`install`, `time` or `ai-actions`, and
  later `permission`), when it was asked, and its state: `waiting`,
  `yes`, `no` or `lapsed`. A line that cannot be read is said in the log
  and left out, and its number is not given again.
- An ask for what waits already is the ask that waits. One for more
  minutes than the one that waits takes its place under its own number,
  and the managers are told of it, so that a yes gives no more than its
  manager saw. A person has at most 20 asks
  waiting. An ask lapses after seven days, and goes 30 days after it
  was answered or lapsed.
- `user ask time MINUTES` asks for time; bundled(8) asks for an app
  (ADR 1113); a system account asks, for a person, for a manager's yes to
  an AI client by its name (`ai-actions`, ADR 1110), and only where the
  rule is to ask. `ask time` answers that it is sent on every account,
  whether or not there was an ask to file. The managers are told by a
  notification and at their next sign-in, and of one that is asked again
  while it waits by the notification once more, an hour after the last at the
  soonest: often enough for a person who waits, and no way to pester. Where a
  manager's *Allow* answers nothing, as after a wrong password, the
  notification comes back to them with the reason.
- Root, and a manager of the account that asked, answer, the manager
  after their password as for a change of rules. A yes to time gives the
  minutes from the end of the hours the person is in, or from now; a yes
  to an app lets that app, from that publisher's key, install. A yes to a
  client marks the ask and changes no rule. The person is told the
  answer.
- Root and the system's own accounts see every ask, and a manager, after
  their password, those of the accounts they manage. No one else reads an
  ask or its state, the person who asked included, and an answer by anyone
  but root and the account's managers has one refusal, whether or not the
  ask is there.

## Consequences

- An account made Standard again has no ask waiting: its asks lapse. A
  removed account's asks go.
- A later kind of ask is one more `kind`, with its own fields. These are
  reserved: `permission` (an app's permission, from the system's
  permission card), `app-time` (more time on one app, from its shield)
  and `site` (a page the web filter blocks).
