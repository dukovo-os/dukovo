// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A pause in typing, by the search for a station.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;

#[derive(Default)]
struct Stations {
    typed: String,
    found_for: String,
}

#[derive(Commands)]
enum StationCommand {
    /// Finds stations by their name.
    #[command(view)]
    Name(String),
    #[command(internal)]
    Find(DateTime),
}

impl Component for Stations {
    type Command = StationCommand;

    fn view(&self) -> Element<StationCommand> {
        col![
            text_field(&self.typed, StationCommand::Name),
            text(t!("station-found", name = Text::data(&self.found_for))),
        ]
        .padding(Space::Margin)
    }

    // ANCHOR: after
    /// Looks once the person has stopped typing for a moment: each letter is
    /// another key, with which the time begins anew.
    fn subscriptions(&self) -> Subscriptions<StationCommand> {
        subscriptions![(self.typed != self.found_for).then(|| {
            after(Duration::from_millis(400), StationCommand::Find).key(self.typed.clone())
        })]
    }
    // ANCHOR_END: after

    fn run(&mut self, command: StationCommand, _cx: &mut Cx<Self>) {
        match command {
            StationCommand::Name(name) => self.typed = name,
            StationCommand::Find(_) => self.found_for.clone_from(&self.typed),
        }
    }
}

#[test]
fn a_pause_in_typing_starts_the_search() {
    let mut app = TestApp::showing(Stations::default());
    app.click(Role::TextField, "Name of the station");
    app.type_text("Por");
    app.advance(Duration::from_millis(300));
    app.type_text("to");
    app.advance(Duration::from_millis(300));
    app.expect_none(Role::Label, "Stations like Porto");
    app.advance(Duration::from_millis(100));
    app.expect(Role::Label, "Stations like Porto");
}
