// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The testing guide, by the shelves of a pantry.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::serde::{Deserialize, Serialize};
use dukui::testing::{TestApp, TestPower};

use crate::shown;

// ANCHOR: app
#[derive(Default)]
struct Pantry {
    jars: Vec<String>,
    draft: String,
}

#[derive(Commands)]
#[commands(prefix = "cellar")]
enum CellarCommand {
    /// Types the name of a jar.
    #[command(view)]
    SetDraft(String),
    /// Puts the jar typed on the shelf.
    #[command(shortcut = "Ctrl+Enter")]
    Store,
}

impl Component for Pantry {
    type Command = CellarCommand;

    fn view(&self) -> Element<CellarCommand> {
        let field = text_field(&self.draft, CellarCommand::SetDraft)
            .placeholder(t!("cellar-jar"))
            .accessible_name(t!("cellar-jar"));
        col![
            row![field.width(Length::Fill), button(CellarCommand::Store)],
            text(t!("cellar-count", count = self.jars.len())),
        ]
        .padding(Space::Margin)
    }

    fn run(&mut self, command: CellarCommand, _cx: &mut Cx<Self>) {
        match command {
            CellarCommand::SetDraft(draft) => self.draft = draft,
            CellarCommand::Store => self.jars.push(std::mem::take(&mut self.draft)),
        }
    }

    fn command_state(&self, command: &CellarCommand) -> CommandState {
        if matches!(command, CellarCommand::Store) && self.draft.trim().is_empty() {
            return CommandState::unavailable(t!("cellar-unnamed"));
        }
        CommandState::available()
    }
}
// ANCHOR_END: app

#[dukui::preview]
fn app_picture() -> App {
    shown(Pantry::default, 360.0, 120.0)
}

// ANCHOR: test
#[test]
fn a_jar_needs_a_name() {
    let mut app = TestApp::showing(Pantry::default());
    assert!(!app.find(Role::Button, "Store").is_enabled());
    app.click(Role::TextField, "Jar");
    app.type_text("Plum jam");
    app.press("Ctrl+Enter");
    app.expect(Role::Label, "1 jar on the shelf");
}
// ANCHOR_END: test

// ANCHOR: machine
#[test]
fn the_shelf_holds_up_on_a_hard_day() {
    let mut app = TestApp::showing(Pantry::default());
    app.set_power(TestPower::battery(0.1).saving(true));
    app.set_text_size(200);
    app.set_scheme(Scheme::HighContrast);
    app.check_accessibility();
}
// ANCHOR_END: machine

// ANCHOR: brings
/// What the task brings once it has asked the shop.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(crate = "dukui::serde")]
struct Delivery {
    jars: Vec<String>,
}
// ANCHOR_END: brings

#[derive(Default)]
struct Cart {
    jars: Vec<String>,
}

#[derive(Commands)]
enum CartCommand {
    /// Gets what the shop has ready.
    Fetch,
    #[command(internal)]
    Came(Delivery),
}

impl Component for Cart {
    type Command = CartCommand;

    fn view(&self) -> Element<CartCommand> {
        let jars = self.jars.iter().map(|jar| text(Text::data(jar)).key(jar.clone()));
        col![button(CartCommand::Fetch), col(jars)]
    }

    fn run(&mut self, command: CartCommand, cx: &mut Cx<Self>) {
        match command {
            CartCommand::Fetch => {
                let ask = async { Delivery { jars: vec!["Plum jam".to_owned()] } };
                cx.spawn(ask, CartCommand::Came);
            }
            CartCommand::Came(delivery) => self.jars = delivery.jars,
        }
    }
}

#[test]
fn a_delivery_comes_again_as_the_recording_has_it() {
    let mut app = TestApp::showing(Cart::default());
    app.click(Role::Button, "Fetch");
    app.settle();
    let recording = app.recording();
    drop(app); // one app runs at a time

    let mut again = TestApp::showing(Cart::default());
    let played = again.replay(&recording);
    assert!(played.is_whole(), "{played}");
    again.expect(Role::Label, "Plum jam");
}
