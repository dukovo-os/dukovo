// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A component that holds another, by a mailbox and its folder.

use dukui::access::Role;
use dukui::memo;
use dukui::prelude::*;
use dukui::testing::TestApp;

use crate::shown;

struct Folder {
    unread: usize,
}

#[derive(Commands)]
enum FolderCommand {
    /// Marks every message of the folder as read.
    ReadAll,
}

impl Component for Folder {
    type Command = FolderCommand;

    fn view(&self) -> Element<FolderCommand> {
        // ANCHOR: memo
        // Described again only when the count changes.
        let count =
            memo(&self.unread, || text(t!("folder-unread", count = self.unread)).into_element());
        // ANCHOR_END: memo
        col![count, button(FolderCommand::ReadAll)].spacing(Space::Related)
    }

    fn run(&mut self, command: FolderCommand, _cx: &mut Cx<Self>) {
        match command {
            FolderCommand::ReadAll => self.unread = 0,
        }
    }
}

// ANCHOR: Part
struct Mailbox {
    inbox: Part<Folder>,
}

impl Mailbox {
    fn new() -> Mailbox {
        Mailbox { inbox: Part::new(Folder { unread: 3 }) }
    }
}
// ANCHOR_END: Part

#[derive(Commands)]
enum MailboxCommand {}

impl Component for Mailbox {
    type Command = MailboxCommand;

    fn view(&self) -> Element<MailboxCommand> {
        // ANCHOR: part
        col![text(t!("folder-inbox")).heading(), part!(self.inbox)]
            // ANCHOR_END: part
            .spacing(Space::Related)
            .padding(Space::Margin)
    }

    fn run(&mut self, command: MailboxCommand, _cx: &mut Cx<Self>) {
        match command {}
    }
}

#[dukui::preview]
fn part_picture() -> App {
    shown(Mailbox::new, 320.0, 160.0)
}

#[test]
fn the_folder_runs_its_own_command() {
    let mut app = TestApp::showing(Mailbox::new());
    app.expect(Role::Label, "3 unread messages");
    app.click(Role::Button, "Mark all read");
    app.expect(Role::Label, "No unread messages");
}
