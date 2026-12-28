// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The command bar, info bar and status bar of a mail window.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;
use dukui::{CommandBar, IntoBarEntries};

use crate::reference::roles;
use crate::shown;

#[derive(Default)]
struct Inbox {
    unread: u32,
    offline: bool,
    compact: bool,
}

#[derive(Commands)]
enum MailCommand {
    /// Starts a new message.
    Write,
    /// Marks every message as read.
    ReadAll,
    /// Shows the messages close together.
    #[command(view)]
    Compact(bool),
    /// Connects again.
    Retry,
}

impl Component for Inbox {
    type Command = MailCommand;

    fn view(&self) -> Element<MailCommand> {
        col![self.commands(), self.warning(), spacer(), self.status()].height(Length::Fill)
    }

    fn run(&mut self, command: MailCommand, _cx: &mut Cx<Self>) {
        match command {
            MailCommand::Write => {}
            MailCommand::ReadAll => self.unread = 0,
            MailCommand::Compact(compact) => self.compact = compact,
            MailCommand::Retry => self.offline = false,
        }
    }
}

impl Inbox {
    // ANCHOR: command_bar
    // ANCHOR: CommandBar
    fn commands(&self) -> CommandBar<MailCommand> {
        command_bar![
            item(MailCommand::Write).keep_visible(),
            item(MailCommand::ReadAll),
            self.view_entries(),
        ]
        .customizable("mail")
    }
    // ANCHOR_END: CommandBar
    // ANCHOR_END: command_bar

    // ANCHOR: IntoBarEntries
    fn view_entries(&self) -> impl IntoBarEntries<MailCommand> + use<> {
        [separator(), check_item(self.compact, MailCommand::Compact)]
    }
    // ANCHOR_END: IntoBarEntries

    // ANCHOR: info_bar
    // ANCHOR: InfoKind
    fn warning(&self) -> Option<Element<MailCommand>> {
        self.offline.then(|| {
            info_bar(InfoKind::Warning, t!("mail-offline"))
                .command(MailCommand::Retry)
                .into_element()
        })
    }
    // ANCHOR_END: InfoKind
    // ANCHOR_END: info_bar

    // ANCHOR: status_bar
    fn status(&self) -> Element<MailCommand> {
        let unread = text(t!("mail-unread", count = self.unread));
        status_bar![unread, spacer(), text(t!("mail-synced"))]
    }
    // ANCHOR_END: status_bar
}

fn inbox() -> Inbox {
    Inbox { unread: 4, offline: true, compact: false }
}

#[dukui::preview]
fn command_bar_picture() -> App {
    shown(inbox, 480.0, 200.0)
}

#[dukui::preview]
fn info_bar_picture() -> App {
    shown(inbox, 480.0, 200.0)
}

#[dukui::preview]
fn status_bar_picture() -> App {
    shown(inbox, 480.0, 200.0)
}

#[test]
fn the_bars_report_and_act() {
    let mut app = TestApp::showing(inbox());
    app.click(Role::Button, "Mark all read");
    app.expect(Role::Label, "No unread mail");
    app.click(Role::Button, "Try again");
    app.expect_none(Role::Button, "Try again");
}

#[test]
fn the_bars_are_read_as_what_they_are() {
    let mut app = TestApp::new(command_bar_picture());
    let elements = [
        ("command_bar!", Role::Toolbar, ""),
        ("info_bar", Role::Status, "The mail server cannot be reached."),
        ("status_bar!", Role::StatusBar, ""),
    ];
    roles::hold(&mut app, &elements);
}
