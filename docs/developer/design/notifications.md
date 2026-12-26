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

Give `.id(..)` to a notification about one thing, and `.urgency(..)` to say how much it matters. A `TimeSensitive` one stays until the person acts on it and comes through do not disturb, so keep it for a call, an alarm or harm that is about to happen. It needs the permission `notifications.critical`.

## What shows on Dukovo

The desktop shows a banner and keeps the notification in the notification center. Both can have buttons, a field to answer in, a bar and a picture. A console shows a line with the title and the body, so the text must be enough on its own. A notification with a time shows then, whether or not the app runs. From the fifth in a minute they show no banner, and more than 10 in 10 seconds are refused.

Name a button after what it does, such as "Reply" or "Show photos", and offer the same action in the app.

## The person decides

An app names `notifications` in its bundle, with the reason. Its first notifications ask the person whether to keep them, keep them quietly or turn them off. So let the first one be worth having.

## What dukovo check looks for

- `permissions`: the code uses what the bundle does not ask for.

Nothing checks the words of a notification. Read each in the app's test with `app.notifications()`.

## More

- [Notifications](page:guides/notifications)
- [Notification](reference:Notification)
- [Permissions](page:guides/permissions)
