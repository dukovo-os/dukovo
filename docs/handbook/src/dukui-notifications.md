<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# Notifications in DukUI apps

A component or a model posts a notification with `cx.notify` and takes it
back with `cx.withdraw`. A model is the better poster for a notification
about the app's data, since its commands always have somewhere to go.

```rust
use dukui::prelude::*;

#[derive(Commands)]
#[commands(prefix = "backup", model = Backups)]
enum BackupCommand {
    /// Backs up the disks.
    Run,
    /// Shows the newest backup.
    Show,
}

#[derive(Default)]
struct Backups;

impl Model for Backups {
    type Command = BackupCommand;

    fn run(&mut self, command: BackupCommand, cx: &mut ModelCx<Self>) {
        match command {
            BackupCommand::Run => cx.notify(
                Notification::new(t!("backup-done"))
                    .body(t!("backup-done-detail"))
                    .action(BackupCommand::Show)
                    .id("backup"),
            ),
            BackupCommand::Show => {}
        }
    }
}
```

The app's Fluent file names the commands and the text:

```fluent
backup-run = Back Up Now
backup-show = Show Backup
backup-done = Backup done
backup-done-detail = All disks are backed up.
```

Posting again with the same `.id` replaces the notification, and
`cx.withdraw("backup")` removes it. `.at(..)` and `.at_local(..)` show one
later.

## What shows on Dukovo

notifyd(8) takes a notification's title, body and urgency, and
`notifications` lists what it took. A notification with a time is posted by
the app at that time, while the app runs. Buttons, replies, progress,
pictures, threads, repeats, and replacing or withdrawing a banner wait for
the notification center. A notification posted at a client's or a web
page's request says so in the first line under its title.

The app keeps the last 256 notifications that have shown, and apart from
them up to 4,096 that wait for their time. Past either number the oldest of
those is forgotten, and the app's log says which.

## Testing

`app.notifications()` gives what the app posted and still keeps, and the
person's press or reply is `app.press_notification(..)` or
`app.reply_to_notification(..)`:

```rust,ignore
app.press_notification("backup", Some("Show Backup"));
```
