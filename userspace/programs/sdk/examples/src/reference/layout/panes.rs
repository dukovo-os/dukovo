// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Panes, by the folders and the message of a mail program.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;

use crate::reference::roles;
use crate::shown;

#[derive(Default)]
struct Mail;

#[derive(Commands)]
enum PaneCommand {}

impl Component for Mail {
    type Command = PaneCommand;

    fn view(&self) -> Element<PaneCommand> {
        let folders = col![text(t!("pane-inbox")), text(t!("pane-sent"))].padding(Space::Margin);
        let message = text(t!("pane-message")).padding(Space::Margin);
        // ANCHOR: split
        split![
            // ANCHOR: pane
            pane(folders).min_width(120.0).collapsible().title(t!("pane-folders")),
            // ANCHOR_END: pane
            message,
        ]
        .id("mail")
        // ANCHOR_END: split
        .into_element()
    }

    fn run(&mut self, command: PaneCommand, _cx: &mut Cx<Self>) {
        match command {}
    }
}

#[dukui::preview]
fn split_picture() -> App {
    shown(Mail::default, 420.0, 130.0)
}

#[dukui::preview]
fn pane_picture() -> App {
    split_picture()
}

#[test]
fn both_panes_show() {
    let mut app = TestApp::showing(Mail);
    app.expect(Role::Label, "Inbox");
}

#[test]
fn the_line_between_panes_is_read() {
    let mut app = TestApp::new(split_picture());
    roles::hold(&mut app, &[("split!", Role::Separator, "Resize panes")]);
}
