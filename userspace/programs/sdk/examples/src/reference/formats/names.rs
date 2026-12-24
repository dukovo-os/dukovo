// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! People's names, by the sender of a message.

use dukui::access::Role;
use dukui::format::person_name;
use dukui::prelude::*;
use dukui::testing::TestApp;

use crate::shown;

struct Sender;

#[derive(Commands)]
enum SenderCommand {}

impl Component for Sender {
    type Command = SenderCommand;

    fn view(&self) -> Element<SenderCommand> {
        // ANCHOR: PersonName
        let ada = PersonName::new("Ada", "Lovelace").prefix("Dr.");
        // ANCHOR_END: PersonName
        col![
            // ANCHOR: person_name
            // ANCHOR: NameStyle
            text(person_name(&ada, NameStyle::Long)).heading(),
            text(person_name(&ada, NameStyle::Short)),
            text(person_name(&ada, NameStyle::Initials)),
            // ANCHOR_END: NameStyle
            // ANCHOR_END: person_name
        ]
        .spacing(Space::Related)
        .padding(Space::Margin)
    }

    fn run(&mut self, command: SenderCommand, _cx: &mut Cx<Self>) {
        match command {}
    }
}

#[dukui::preview]
fn person_name_picture() -> App {
    shown(|| Sender, 260.0, 130.0)
}

#[test]
fn a_name_is_shortened_to_its_given_name_and_initials() {
    let mut app = TestApp::showing(Sender);
    app.expect(Role::Label, "Ada");
    app.expect(Role::Label, "AL");
}
