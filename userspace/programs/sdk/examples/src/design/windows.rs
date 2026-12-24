// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Windows and glass: a window with one title bar, and one that draws a second.

use dukui::command_bar;
use dukui::prelude::*;

struct Atlas {
    wrong: bool,
}

#[derive(Commands)]
enum AtlasCommand {
    /// Adds a place to the trip.
    #[command(icon = "list-add")]
    Add,
    /// Shares the trip.
    #[command(icon = "share")]
    Share,
    /// Closes the window.
    Close,
}

impl Atlas {
    fn page(&self) -> Element<AtlasCommand> {
        let own_title = self.wrong.then(|| {
            row![text(t!("atlas-title")).heading(), spacer(), button(AtlasCommand::Close),]
                .align(Align::Center)
                .padding(Space::Margin)
        });
        col![
            own_title,
            command_bar![item(AtlasCommand::Add).keep_visible(), item(AtlasCommand::Share),],
            col![
                text(t!("atlas-day")).group_header(),
                text(t!("atlas-first")),
                text(t!("atlas-second")),
                text(t!("atlas-third")),
            ]
            .spacing(Space::Related)
            .padding(Space::Margin),
        ]
    }
}

impl Component for Atlas {
    type Command = AtlasCommand;

    fn view(&self) -> Element<AtlasCommand> {
        self.page().window_title(t!("atlas-window"))
    }

    fn run(&mut self, _command: AtlasCommand, _cx: &mut Cx<Self>) {}
}

fn picture(wrong: bool) -> App {
    App::new("org.example.windows").window(move || Window::new(Atlas { wrong }).size(340.0, 220.0))
}

#[dukui::preview]
pub(super) fn windows_right() -> App {
    picture(false)
}

#[dukui::preview]
fn windows_wrong() -> App {
    picture(true)
}
