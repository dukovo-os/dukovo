// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The guide to long work and progress, by a backup.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;

use crate::shown;

/// How many bytes there are to copy.
const ALL: u64 = 1_200_000_000;

// ANCHOR: backup
struct Backup {
    state: JobState,
    done: u64,
    pace: Pace,
}

#[derive(Commands)]
enum SafekeepCommand {
    /// Makes the backup.
    Start,
    /// Stops the backup.
    Stop,
    #[command(internal)]
    Reported(Report),
    #[command(internal)]
    Copied,
    #[command(internal)]
    Ended(TaskEnd),
}

/// Copies piece by piece, says how far it is, and looks between the pieces
/// whether it is to stop.
fn copy(progress: &Progress) {
    for piece in 1..=100 {
        if progress.is_canceled() {
            return;
        }
        // Here one piece is copied.
        progress.report(f64::from(piece) / 100.0, t!("backup-writing"));
    }
}

impl Component for Backup {
    type Command = SafekeepCommand;

    fn view(&self) -> Element<SafekeepCommand> {
        let what =
            if self.state == JobState::Done { t!("backup-written") } else { t!("backup-writing") };
        let job = Job::new("drive-removable-media-usb", what)
            .state(self.state)
            .bytes(self.done, ALL)
            .pace(&self.pace)
            .stop(SafekeepCommand::Stop)
            .retry(SafekeepCommand::Start);
        let start = (self.state == JobState::Waiting).then(|| button(SafekeepCommand::Start));
        col![job_view(job), start].padding(Space::Margin)
    }

    fn run(&mut self, command: SafekeepCommand, cx: &mut Cx<Self>) {
        match command {
            SafekeepCommand::Start => {
                *self = Backup { state: JobState::Running, done: 0, pace: Pace::new() };
                cx.spawn_blocking_with_progress(
                    |progress| copy(&progress),
                    |()| SafekeepCommand::Copied,
                )
                .latest("backup")
                .on_progress(SafekeepCommand::Reported)
                .on_end(SafekeepCommand::Ended);
            }
            SafekeepCommand::Stop => cx.cancel("backup"),
            SafekeepCommand::Reported(report) => {
                let far = report.fraction().unwrap_or(0.0);
                self.done = (far * ALL as f64) as u64;
                self.pace.feed(cx.steady(), self.done, ALL);
            }
            SafekeepCommand::Copied => {
                self.done = ALL;
                self.state = JobState::Done;
            }
            SafekeepCommand::Ended(_) => self.state = JobState::Stopped,
        }
    }
}
// ANCHOR_END: backup

fn backup() -> Backup {
    Backup { state: JobState::Waiting, done: 0, pace: Pace::new() }
}

#[dukui::preview]
fn backup_picture() -> App {
    shown(backup, 520.0, 130.0)
}

#[test]
fn a_backup_is_made_and_says_so() {
    let mut app = TestApp::showing(backup());
    app.click(Role::Button, "Back up now");
    app.settle();
    app.expect(Role::Label, "Backed up to the USB drive.");
}
