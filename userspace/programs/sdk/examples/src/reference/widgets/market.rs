// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Chips over a list, by what a market has.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;

use crate::reference::roles;
use crate::shown;

struct Market {
    ripe: bool,
    apples: bool,
}

#[derive(Commands)]
enum MarketCommand {
    /// Shows only what is ripe, or everything.
    #[command(view)]
    Ripe(bool),
    /// Shows every kind again.
    #[command(view)]
    AnyKind,
}

impl Component for Market {
    type Command = MarketCommand;

    fn view(&self) -> Element<MarketCommand> {
        // ANCHOR: filter_chip
        let ripe = filter_chip(t!("market-ripe"), self.ripe, MarketCommand::Ripe(!self.ripe));
        // A press takes the filter away.
        let kind = self.apples.then(|| {
            filter_chip(t!("market-kind"), true, MarketCommand::AnyKind).removable().into_element()
        });
        row![ripe, kind].spacing(Space::Related)
        // ANCHOR_END: filter_chip
    }

    fn run(&mut self, command: MarketCommand, _cx: &mut Cx<Self>) {
        match command {
            MarketCommand::Ripe(ripe) => self.ripe = ripe,
            MarketCommand::AnyKind => self.apples = false,
        }
    }
}

#[dukui::preview]
fn filter_chip_picture() -> App {
    shown(|| Market { ripe: false, apples: true }, 220.0, 50.0)
}

#[test]
fn a_chip_is_pressed_and_another_goes() {
    let mut app = TestApp::new(filter_chip_picture());
    roles::hold(&mut app, &[("filter_chip", Role::ToggleButton, "Ripe")]);
    app.click(Role::Button, "Apples");
    app.expect_none(Role::Button, "Apples");
}
