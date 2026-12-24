// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A task with progress, by an import of photos.

use dukui::Spawning;
use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;

use crate::shown;

#[derive(Default)]
struct Import {
    done: f64,
    status: Option<Text>,
    found: u32,
}

#[derive(Commands)]
enum ImportCommand {
    /// Copies the photos of a camera.
    Start,
    /// Stops the copy.
    Stop,
    #[command(internal)]
    Reported(Report),
    #[command(internal)]
    Found(u32),
    #[command(internal)]
    Copied(u32),
    #[command(internal)]
    Ended(TaskEnd),
}

// ANCHOR: Progress
fn copy(progress: &Progress) -> u32 {
    for photo in 1..=40 {
        if progress.is_canceled() {
            return photo - 1;
        }
        progress.report(f64::from(photo) / 40.0, t!("import-copying", photo = photo));
    }
    40
}
// ANCHOR_END: Progress

// ANCHOR: Spawning
/// Sets what every copy of an import has in common.
fn quietly(task: &mut Spawning<'_, ImportCommand>) {
    task.priority(Priority::Utility).on_progress(ImportCommand::Reported);
}
// ANCHOR_END: Spawning

impl Component for Import {
    type Command = ImportCommand;

    fn view(&self) -> Element<ImportCommand> {
        col![
            progress(self.done).accessible_name(t!("import-progress")),
            self.status.clone().map(text),
            (self.found > 0).then(|| text(t!("import-seen", count = self.found))),
            row![button(ImportCommand::Start).primary(), button(ImportCommand::Stop)]
                .spacing(Space::Related),
        ]
        .spacing(Space::Related)
        .padding(Space::Margin)
    }

    fn run(&mut self, command: ImportCommand, cx: &mut Cx<Self>) {
        match command {
            ImportCommand::Start => {
                // ANCHOR: Priority
                // ANCHOR: TaskEnd
                let mut task = cx.spawn_blocking_with_progress(
                    |progress| copy(&progress),
                    ImportCommand::Copied,
                );
                quietly(task.replacing("copy").on_end(ImportCommand::Ended));
                // ANCHOR_END: TaskEnd
                // ANCHOR_END: Priority
                // ANCHOR: Sender
                let sender = cx.sender();
                // A thread of the app's own, or a library's callback.
                std::thread::spawn(move || sender.send(ImportCommand::Found(40)));
                // ANCHOR_END: Sender
            }
            ImportCommand::Stop => cx.cancel("copy"),
            // ANCHOR: Report
            ImportCommand::Reported(report) => {
                self.done = report.fraction().unwrap_or(self.done);
                self.status = report.text().cloned();
            }
            // ANCHOR_END: Report
            ImportCommand::Found(count) => self.found = count,
            ImportCommand::Copied(count) => {
                self.done = 1.0;
                self.status = Some(t!("import-done", count = count));
            }
            ImportCommand::Ended(end) => {
                if let TaskEnd::Canceled(reason) = end {
                    self.status = Some(reason);
                }
            }
        }
    }
}

fn pictured() -> Import {
    Import { done: 0.3, status: Some(t!("import-copying", photo = 12)), found: 0 }
}

#[dukui::preview]
fn progress_picture() -> App {
    shown(pictured, 280.0, 160.0)
}

#[test]
fn an_import_says_how_many_photos_it_copied() {
    let mut app = TestApp::showing(Import::default());
    app.click(Role::Button, "Start");
    app.settle();
    app.expect(Role::Label, "Copied 40 photos");
}
