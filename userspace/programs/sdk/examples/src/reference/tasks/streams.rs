// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Items that come in parts, by the letters that arrive in a folder.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::{TestApp, file_ref};
use dukui::{Connection, Subscription};

use crate::shown;

#[derive(Default)]
struct Inbox {
    folder: Option<FileRef>,
    archive: Option<FileRef>,
    letters: Vec<String>,
    offline: bool,
    problem: Option<Text>,
}

#[derive(Commands)]
enum InboxCommand {
    #[command(internal)]
    Open(FileRef),
    #[command(internal)]
    Found(Result<FileRef, FileError>),
    #[command(internal)]
    Connection(Connection),
}

async fn letters_of(folder: FileRef) -> Result<Files, FileError> {
    folder.metadata().await?;
    Ok(folder.children())
}

// ANCHOR: service
/// Hears the files of a folder once, one at a time. A listing is a stream, as a
/// service's own client is.
fn archived(folder: &FileRef) -> Subscription<InboxCommand> {
    service(folder.children(), InboxCommand::Found)
}
// ANCHOR_END: service

impl Component for Inbox {
    type Command = InboxCommand;

    fn view(&self) -> Element<InboxCommand> {
        col![
            col(self.letters.iter().map(|letter| text(letter).key(letter.clone()))),
            self.offline.then(|| text(t!("inbox-offline"))),
            self.problem.clone().map(text),
        ]
        .padding(Space::Margin)
    }

    fn subscriptions(&self) -> Subscriptions<InboxCommand> {
        // ANCHOR: stream
        // ANCHOR: Connection
        let letters = self.folder.clone().map(|folder| {
            subscription::stream("letters", move || letters_of(folder.clone()))
                .reconnect(Backoff::standard(), InboxCommand::Connection)
                .map(InboxCommand::Found)
        });
        // ANCHOR_END: Connection
        // ANCHOR_END: stream
        subscriptions![letters, self.archive.as_ref().map(archived)]
    }

    fn run(&mut self, command: InboxCommand, _cx: &mut Cx<Self>) {
        match command {
            InboxCommand::Open(folder) => self.folder = Some(folder),
            InboxCommand::Found(Ok(letter)) => {
                self.letters.push(letter.name());
                self.problem = None;
            }
            InboxCommand::Found(Err(error)) => self.problem = Some(error.reason()),
            InboxCommand::Connection(connection) => {
                self.offline = connection == Connection::Offline;
            }
        }
    }
}

#[test]
fn a_letter_that_arrives_is_listed() {
    let mut app = TestApp::showing(Inbox::default());
    let folder = app.test_folder();
    let letter = file_ref(folder.file("hello.txt", "Hello.").path());
    app.run(InboxCommand::Open(file_ref(folder.path())));
    app.stream("letters").send(Ok::<FileRef, FileError>(letter));
    app.expect(Role::Label, "hello.txt");
}

fn pictured() -> Inbox {
    let letters = ["hello.txt", "invoice.pdf"].map(String::from).to_vec();
    Inbox { letters, ..Inbox::default() }
}

#[dukui::preview]
fn stream_picture() -> App {
    shown(pictured, 240.0, 120.0)
}
