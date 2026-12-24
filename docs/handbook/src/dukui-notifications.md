<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Notifications

A component or a model posts a notification with `cx.notify` and takes it
back with `cx.withdraw`. A model is the better poster for news about the
app's data, since its commands always have somewhere to go, whether or not a
window is open.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/notifications.rs:model}}
```

```ftl
{{#include ../../../userspace/programs/sdk/examples/i18n/en-US/guide-notifications.ftl:backup}}
```

## Replacing and withdrawing

Posting again with the same `.id` replaces the earlier notification, and
`cx.withdraw("backup")` removes it from what the app keeps. An ID is a
string, a number, a typed ID or a pair of them, such as `("message", id)`,
so one value names the same notification in every run of the app.

## Later

`.at(time)` shows a notification at one instant. `.at_local(date, time)`
shows it at a time of day in the person's time zone. The app posts it then,
so it shows only while the app runs. Use the local form for reminders, since it
means the same time of day wherever the person is.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/notifications.rs:later}}
```

## What a banner shows

A banner shows the title, the body and the urgency. It does not show
buttons, replies, progress, pictures, threads or repeats, and withdrawing or
replacing a notification does not change a banner already on screen. Offer
each action in the app's window too, so that no action is reached only from a
banner. A notification posted at a client's or a web page's request says so
in its first line. The `notifications` command lists what the system took.

## Limits

The app keeps the last 256 notifications that have shown, and apart from
them up to 4,096 that wait for their time. Past either number the oldest is
forgotten, and the app's log says which. Give notifications that replace each
other one `.id`, so that neither number fills up.

## Testing

`notifications()` gives what the app posted and still keeps.
`press_notification(id, action)` plays the person's press, where `action` is
the button's label, and `reply_to_notification` types a reply. The test runs the
command of the button as the press would, so the whole path from post to
result is covered.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/notifications.rs:test}}
```

## Troubleshooting

- No banner shows: the app's log says why the system did not take it.
- A later notification never shows: the app quit before its time.
- A button is missing on the banner: banners have none. Put the action in the
  window.
