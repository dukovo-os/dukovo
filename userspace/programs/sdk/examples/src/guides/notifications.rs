// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The notifications guide, by a backup of disks.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;

// ANCHOR: model
#[derive(Commands)]
#[commands(prefix = "backup", model = Backups)]
enum BackupCommand {
    /// Backs up the disks.
    Run,
    /// Shows the newest backup.
    Show,
    /// Reminds the person to back up on a day.
    #[command(internal)]
    Remind(Date),
}

#[derive(Default)]
struct Backups {
    shown: bool,
}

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
            BackupCommand::Show => self.shown = true,
            BackupCommand::Remind(day) => cx.notify(remind(day)),
        }
    }
}
// ANCHOR_END: model

// ANCHOR: later
/// A reminder at nine in the morning of `day`, in the person's time zone.
fn remind(day: Date) -> Notification<BackupCommand> {
    Notification::new(t!("backup-due")).at_local(day, Time::new(9, 0)).id("backup-due")
}
// ANCHOR_END: later

#[derive(Default)]
struct Panel;

#[derive(Commands)]
#[commands(prefix = "backup-panel", uses(BackupCommand))]
enum PanelCommand {}

impl Component for Panel {
    type Command = PanelCommand;

    fn view(&self) -> Element<PanelCommand> {
        let shown = Shared::<Backups>::of_app().get().shown;
        col![button(BackupCommand::Run), shown.then(|| text(t!("backup-newest")))]
            .padding(Space::Margin)
    }

    fn run(&mut self, command: PanelCommand, _cx: &mut Cx<Self>) {
        match command {}
    }
}

fn backups() -> App {
    App::new("org.example.backups")
        .model(Backups::default())
        .window(|| Window::new(Panel).size(260.0, 120.0))
}

#[dukui::preview]
fn model_picture() -> App {
    backups()
}

// ANCHOR: test
#[test]
fn a_press_on_the_banner_shows_the_backup() {
    let mut app = TestApp::new(backups());
    app.click(Role::Button, "Back Up Now");
    assert_eq!(app.notifications()[0].title(), "Backup done");
    app.press_notification("backup", Some("Show Backup"));
    app.expect(Role::Label, "Today's backup");
}
// ANCHOR_END: test

#[test]
fn a_reminder_waits_for_its_time() {
    let tomorrow = Date::new(2027, 1, 5).expect("a date");
    let mut app = TestApp::new(backups());
    app.run(BackupCommand::Remind(tomorrow));
    assert_eq!(app.notifications()[0].title(), "Back up your disks");
}
