// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A menu that begins with icons, by a clipping from a newspaper.

use dukui::access::Role;
use dukui::clipboard::ClipboardData;
use dukui::menu::icon_row;
use dukui::prelude::*;
use dukui::testing::TestApp;

#[derive(Default)]
struct Clipping {
    is_filed: bool,
    is_gone: bool,
}

#[derive(Commands)]
enum ClippingCommand {
    /// Copies the clipping.
    #[command(standard = Copy)]
    Copy,
    /// Throws the clipping away.
    #[command(standard = Delete)]
    Delete,
    /// Puts the clipping in its folder.
    File,
}

impl Clipping {
    // ANCHOR: icon_row
    fn menu(&self) -> ContextMenu<ClippingCommand> {
        context_menu![
            icon_row([ClippingCommand::Copy, ClippingCommand::Delete]),
            item(ClippingCommand::File),
        ]
    }
    // ANCHOR_END: icon_row
}

impl Component for Clipping {
    type Command = ClippingCommand;

    fn view(&self) -> Element<ClippingCommand> {
        let says = match (self.is_gone, self.is_filed) {
            (true, _) => t!("clipping-gone"),
            (_, true) => t!("clipping-filed"),
            _ => t!("clipping-new"),
        };
        text(says).context_menu(Self::menu).padding(Space::Margin)
    }

    fn run(&mut self, command: ClippingCommand, cx: &mut Cx<Self>) {
        match command {
            ClippingCommand::Copy => cx.copy(ClipboardData::text("The harbor reopens")),
            ClippingCommand::Delete => self.is_gone = true,
            ClippingCommand::File => self.is_filed = true,
        }
    }
}

#[test]
fn an_icon_of_the_menu_does_what_it_shows() {
    let mut app = TestApp::showing(Clipping::default());
    app.right_click(Role::Label, "New clipping");
    app.click(Role::MenuItem, "Delete");
    app.expect(Role::Label, "Nothing here");
}
