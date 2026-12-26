// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A menu that begins with a row of icons, by a note on a board.

use dukui::access::Role;
use dukui::menu::icon_row;
use dukui::prelude::*;
use dukui::testing::TestApp;

struct Sticky {
    copies: u32,
}

#[derive(Commands)]
enum StickyCommand {
    /// Puts another note like it on the board.
    #[command(icon = "list-add")]
    Duplicate,
    /// Keeps the note in its place.
    #[command(icon = "pin")]
    Pin,
    /// Takes the copies away.
    Clear,
}

impl Component for Sticky {
    type Command = StickyCommand;

    fn view(&self) -> Element<StickyCommand> {
        text(t!("sticky-copies", count = self.copies)).context_menu(Self::note_menu)
    }

    fn run(&mut self, command: StickyCommand, _cx: &mut Cx<Self>) {
        match command {
            StickyCommand::Duplicate => self.copies += 1,
            StickyCommand::Pin => {}
            StickyCommand::Clear => self.copies = 0,
        }
    }
}

impl Sticky {
    // ANCHOR: icon_row
    /// What is done most comes first, as icons with their words in a tooltip.
    fn note_menu(&self) -> ContextMenu<StickyCommand> {
        context_menu![
            icon_row([StickyCommand::Duplicate, StickyCommand::Pin]),
            item(StickyCommand::Clear),
        ]
    }
    // ANCHOR_END: icon_row
}

#[test]
fn the_row_of_icons_reaches_the_commands() {
    let mut app = TestApp::showing(Sticky { copies: 0 });
    app.right_click(Role::Label, "No copies");
    app.click(Role::MenuItem, "Duplicate");
    app.expect(Role::Label, "1 copy");
}
