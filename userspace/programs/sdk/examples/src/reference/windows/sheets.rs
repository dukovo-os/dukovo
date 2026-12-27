// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A dialog over another program's window, by the stamps for a letter.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::sheet;
use dukui::testing::TestApp;

use crate::shown;

#[derive(Default)]
struct Stamps {
    taken: bool,
}

#[derive(Commands)]
enum StampCommand {
    /// Puts the stamp on the letter.
    Take,
}

impl Component for Stamps {
    type Command = StampCommand;

    fn view(&self) -> Element<StampCommand> {
        // ANCHOR: sheet
        sheet(
            t!("stamp-title"),
            col![
                text(if self.taken { t!("stamp-taken") } else { t!("stamp-lighthouse") }),
                button_row![button(StampCommand::Take).primary()],
            ]
            .padding(Space::Margin),
        )
        // ANCHOR_END: sheet
    }

    fn run(&mut self, command: StampCommand, _cx: &mut Cx<Self>) {
        match command {
            StampCommand::Take => self.taken = true,
        }
    }
}

#[dukui::preview]
fn sheet_picture() -> App {
    shown(Stamps::default, 280.0, 130.0)
}

#[test]
fn a_stamp_is_taken_from_the_sheet() {
    let mut app = TestApp::showing(Stamps::default());
    app.expect(Role::Dialog, "Stamps");
    app.click(Role::Button, "Take");
    app.expect(Role::Label, "On the letter");
}
