<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Notifications

A notification interrupts someone who is doing something else. Send one only for what they asked to hear or cannot miss, and make it complete at a glance.

![Right: A notification from Photos: Mara added 3 photos, to the shared album Lisbon](picture:userspace/programs/sdk/examples/src/design/notifications.rs#notifications_right "Who did what, and where.")
![Wrong: A notification from Photos that says you have new activity](picture:userspace/programs/sdk/examples/src/design/notifications.rs#notifications_wrong "It says nothing. The person has to open the app.")

## What to write

- The title says what happened: "Mara added 3 photos". Keep it under 60 characters. A title is cut at 120.
- The body adds what the person needs to decide whether to act. One or two sentences are enough. A body is cut at 1000 characters.
- Do not repeat the app's name, which shows with the notification.

## When to send

Send for a message from a person, a reminder the person set, or a long job that ended. Do not send for what the person did a moment ago, or to bring them back.

Give `.id(..)` to a notification about one thing, and `.urgency(..)` to say how much it matters. A critical one stays until the person dismisses it, so keep it for harm that is about to happen.

## What shows on Dukovo

The desktop shows a banner, and a console a line at the foot of the screen. Both show the title and the body. Buttons, replies, progress and pictures do not show, so the text must be enough on its own. A notification with a time is posted by the app, so the app has to be running then. Up to 10 show from one program in 10 seconds, and more are refused.

## Ask first

An app names `notifications` in its bundle, with the reason. The person can take it away.

## What dukovo check looks for

- `permissions`: the code uses what the bundle does not ask for.

Nothing checks the words of a notification. Read each in the app's test with `app.notifications()`.

## More

- [Notifications](page:guides/notifications)
- [Notification](reference:Notification)
- [Permissions](page:guides/permissions)
