// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Asking for permission: what an app shows when the answer is no.

use dukui::prelude::*;

struct Bakery {
    wrong: bool,
}

#[derive(Commands)]
enum BakeryCommand {
    /// Types a town.
    #[command(view)]
    Town(String),
    /// Looks for shops in the town.
    Search,
    /// Asks for the location again.
    Allow,
}

impl Bakery {
    fn page(&self) -> Element<BakeryCommand> {
        if self.wrong {
            return col![
                text(t!("bakery-blocked")).heading(),
                text(t!("bakery-blocked-detail")),
                button(BakeryCommand::Allow).primary(),
            ]
            .spacing(Space::Related)
            .padding(Space::Margin);
        }
        col![
            text(t!("bakery-title")).heading(),
            text(t!("bakery-no-location")),
            row![
                text_field("", BakeryCommand::Town)
                    .placeholder(t!("bakery-town"))
                    .accessible_name(t!("bakery-town"))
                    .width(Length::Fill),
                button(BakeryCommand::Search).primary(),
            ]
            .spacing(Space::Related),
        ]
        .spacing(Space::Related)
        .padding(Space::Margin)
    }
}

impl Component for Bakery {
    type Command = BakeryCommand;

    fn view(&self) -> Element<BakeryCommand> {
        self.page().window_title(t!("bakery-window"))
    }

    fn run(&mut self, _command: BakeryCommand, _cx: &mut Cx<Self>) {}
}

fn picture(wrong: bool) -> App {
    App::new("org.example.permission")
        .window(move || Window::new(Bakery { wrong }).size(360.0, 150.0))
}

#[dukui::preview]
pub(super) fn permission_right() -> App {
    picture(false)
}

#[dukui::preview]
fn permission_wrong() -> App {
    picture(true)
}
