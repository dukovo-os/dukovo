<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1208. The first notification of an app carries the choice

- Status: Accepted
- Date: 2026-12-23

## Context

An app may always show notifications, and a person may turn that off
(manifest.json(5)). Other systems ask before the first one, at the app's first
start or when it likes. The person then decides about something they have not
seen, and learns to press whichever button makes the question go away. A
reminder or a message that waits behind that question is late or lost. With no
question at all, the way to quiet an app is a page in Settings that few look
for.

## Decision

- **The first notification shows at once,** as any other does, and has a line
  below it that asks whether to keep notifications from this app, with *Keep*,
  *Quietly* and *Turn off*. The person sees what it is about before they
  answer.
- **No answer means yes.** The app's next notification asks once more, and no
  later one does.
- **The three answers are notifyd's settings** `banner`, `center` and `off` for
  the app, which `notifications set show` and Settings change at any time. An
  app that is off is not kept and not told of: it gets the same answer as any
  other sender, so it cannot tell.
- **notifyd counts and says `asks`** on a notification that is to have the
  line. The desktop draws it.
- **Only apps ask.** What the system sends is the system's to explain, and a
  program that is no app is one the person started by hand. Both can be set to
  the center alone or off, but the system's critical ones show whatever is
  chosen.
- **A right that reaches further asks at the install.** An app that is to come
  through do not disturb says so in its manifest, `notifications.critical`,
  and the person has a switch for it that is apart from the choice above
  (ADR 1205).

## Alternatives

- **Ask before the first one,** as phones and browsers do. The answer is given
  without knowing what for, and the notification has to wait for it.
- **Ask at the install.** A permission that every other app has is one more
  line nobody reads.
- **Ask until there is an answer.** A line under every message of a chat is a
  nag, and leaving it is an answer.

## Consequences

- An app shows two notifications to a person who never wanted any.
- The consoles do not ask, as they have nothing to press. An app that only
  ever showed there has used up its two lines.
