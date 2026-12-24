// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The testing guide, by the shelves of a pantry.

use dukui::access::Role;
use dukui::prelude::*;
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
        let field =
            text_field(&self.draft, CellarCommand::SetDraft).accessible_name(t!("cellar-jar"));
        col![
            row![field.width(Length::Fill), button(CellarCommand::Store)],
            text(t!("cellar-count", count = self.jars.len())),
        ]
        .spacing(Space::Related)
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
