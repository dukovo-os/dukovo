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

Posting again with the same `.id` replaces the earlier notification and
shows it again. If only its `.progress` differs, the bar moves and no
banner shows. `cx.withdraw("backup")` takes a notification back, whether it
has shown or still waits for its time. An ID is a string, a number, a typed
ID or a pair of them, such as `("message", id)`, so one value names the same
notification in every run of the app. It has at most 128 characters.

## Later

`.at(time)` shows a notification at one instant. `.at_local(date, time)`
shows it at a time of day in the person's time zone. Use the local form for
reminders, since it means the same time of day wherever the person is.
Dukovo keeps the notification until then, so it shows whether or not the
app runs. If the person is not signed in then, it shows when they sign in, up
to a day later. `.repeat(Recurrence::Daily)` shows it again each day until you
withdraw it. The other choices are `Weekly`, `Monthly`, `Yearly` and `Every`.

```rust
{{#include ../../../userspace/programs/sdk/examples/src/guides/notifications.rs:later}}
```

## What a notification shows

- The title and the body.
- Up to four buttons, one for each `.action(command)`, with the command's
  label.
- A field to answer in, with `.reply(make)`.
- A bar with `.progress(0.4)`, and a picture with `.image(source)`: a PNG or
  JPEG file of at most 1 MiB.

Those with one `.thread` stand together in the notification center.
`.kind("done")` says which of the app's kinds of notices it is, by the `id`
that `[[notices]]` of `bundle.toml` has for it. The person turns off each kind
by itself in Settings, on the page of the app and under Notifications, and a
notification of a kind that is off does not come. One without a kind is held by
what they chose for the app as a whole.
`.default_action(command)` is what pressing the notification itself sends.

`.urgency` says how much it matters:

| Urgency | What happens |
| --- | --- |
| `Low` | It goes to the notification center without a banner |
| `Normal` | A banner shows for a few seconds |
| `TimeSensitive` | The banner stays until the person acts, also in do not disturb |

`TimeSensitive` needs the permission `notifications.critical`. Without it
the notification shows as a normal one.

The first notifications of an app ask the person whether to keep them, keep
them quietly or turn them off. One that the app posts at the request of an
AI client or a web page says so in its first line.

## When the app is closed

While the app runs, a press on a button runs its command and brings the window
that the person used last in front. If the app is closed, the press starts it,
and the commands of the last run are gone. Give `App::on_notification` an
internal command to hear of the press. It gets a `NotificationEvent`, which
names the notification's ID and the command ID of the button. It also says when
a notification was closed or refused.

## Limits

- 10 notifications in any 10 seconds. More are refused.
- From the fifth within a minute, they go to the notification center without
  a banner.
- 64 can wait for their time.
- Dukovo keeps the last 50 of an app, for 14 days.
- A title is cut at 120 characters and a body at 1000.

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

- No banner shows: the person chose to keep the app's notifications quietly
  or to turn them off, or do not disturb is on. If the system did not take
  it, the app's log says why.
- A button does nothing after the app was closed: the app has no
  `on_notification`.
