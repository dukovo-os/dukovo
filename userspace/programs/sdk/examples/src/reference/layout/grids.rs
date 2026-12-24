// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Grids, by the facts of a trip and the albums of a photo library.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;
use dukui::{card, text};

use crate::shown;

#[derive(Default)]
struct Trip;

#[derive(Commands)]
enum FactCommand {}

impl Component for Trip {
    type Command = FactCommand;

    fn view(&self) -> Element<FactCommand> {
        // ANCHOR: grid
        grid([Length::Fixed(80.0), Length::Fill])
            .rows([
                [text(t!("fact-from")).caption(), text(t!("fact-lisbon"))],
                [text(t!("fact-to")).caption(), text(t!("fact-porto"))],
                [text(t!("fact-nights")).caption(), text(t!("fact-three"))],
            ])
            // ANCHOR_END: grid
            .into_element()
            .spacing(Space::Related)
            .padding(Space::Margin)
    }

    fn run(&mut self, command: FactCommand, _cx: &mut Cx<Self>) {
        match command {}
    }
}

#[dukui::preview]
fn grid_picture() -> App {
    shown(Trip::default, 240.0, 120.0)
}

#[derive(Default)]
struct Albums;

#[derive(Commands)]
enum TileCommand {}

impl Component for Albums {
    type Command = TileCommand;

    fn view(&self) -> Element<TileCommand> {
        let years = ["2021", "2022", "2023", "2024", "2025", "2026"];
        // ANCHOR: grid_auto
        grid_auto(90.0, years.map(|year| card(text(Text::data(year))).into_element().key(year)))
            // ANCHOR_END: grid_auto
            .spacing(Space::Related)
            .padding(Space::Margin)
    }

    fn run(&mut self, command: TileCommand, _cx: &mut Cx<Self>) {
        match command {}
    }
}

#[dukui::preview]
fn grid_auto_picture() -> App {
    shown(Albums::default, 320.0, 160.0)
}

#[test]
fn the_facts_are_read() {
    let mut app = TestApp::showing(Trip);
    app.expect(Role::Label, "Porto");
}
