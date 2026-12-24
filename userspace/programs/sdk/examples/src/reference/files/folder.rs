// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A folder's files, followed while they are shown.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::{TestApp, file_ref};

use crate::shown;

#[derive(Default)]
pub(super) struct Journal {
    folder: Option<FileRef>,
    pages: Vec<String>,
    failed: Option<FileError>,
    gone: bool,
}

#[derive(Commands)]
pub(super) enum JournalCommand {
    #[command(internal)]
    Open(FileRef),
    #[command(internal)]
    Listed(Result<Vec<String>, FileError>),
    #[command(internal)]
    FolderChanged(FileChange),
}

// ANCHOR: Files
async fn list(folder: FileRef) -> Result<Vec<String>, FileError> {
    let mut files = folder.children();
    let mut names = Vec::new();
    while let Some(file) = files.next().await {
        names.push(file?.name());
    }
    names.sort();
    Ok(names)
}
// ANCHOR_END: Files

impl Journal {
    fn read(&self, cx: &mut Cx<Self>) {
        if let Some(folder) = &self.folder {
            cx.spawn(list(folder.clone()), JournalCommand::Listed);
        }
    }
}

impl Component for Journal {
    type Command = JournalCommand;

    fn view(&self) -> Element<JournalCommand> {
        let pages = self.pages.iter().map(|page| text(page).key(page.clone()));
        // ANCHOR: FileError
        let failed = self.failed.as_ref().map(|error| text(error.reason()));
        // ANCHOR_END: FileError
        col![col(pages.collect::<Vec<_>>()), failed, self.gone.then(|| text(t!("journal-gone")))]
            .spacing(Space::Related)
            .padding(Space::Margin)
    }

    fn start(&self, cx: &mut Cx<Self>) {
        self.read(cx);
    }

    fn subscriptions(&self) -> Subscriptions<JournalCommand> {
        subscriptions![
            self.folder.as_ref().map(|folder| watch(folder, JournalCommand::FolderChanged))
        ]
    }

    fn run(&mut self, command: JournalCommand, cx: &mut Cx<Self>) {
        match command {
            JournalCommand::Open(folder) => {
                self.folder = Some(folder);
                self.read(cx);
            }
            JournalCommand::Listed(Ok(pages)) => self.pages = pages,
            JournalCommand::Listed(Err(error)) => self.failed = Some(error),
            // ANCHOR: FileChange
            JournalCommand::FolderChanged(change) => match change {
                FileChange::Changed => self.read(cx),
                FileChange::Renamed(folder) => self.folder = Some(folder),
                FileChange::Removed => self.gone = true,
            },
            // ANCHOR_END: FileChange
        }
    }
}

fn pictured() -> Journal {
    let pages = ["day-1.txt", "day-2.txt", "day-3.txt"];
    Journal { pages: pages.map(String::from).to_vec(), ..Journal::default() }
}

#[dukui::preview]
fn files_picture() -> App {
    shown(pictured, 240.0, 120.0)
}

#[test]
fn a_page_that_another_program_adds_is_listed() {
    let mut app = TestApp::showing(Journal::default());
    let folder = app.test_folder();
    folder.file("day-1.txt", "Arrived.");
    app.run(JournalCommand::Open(file_ref(folder.path())));
    app.settle();
    app.expect(Role::Label, "day-1.txt");
    app.advance(Duration::from_secs(60));
    folder.file("day-2.txt", "Walked.");
    app.settle();
    app.expect(Role::Label, "day-2.txt");
}
