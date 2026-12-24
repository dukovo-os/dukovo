// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Empty places: what a window says before there is anything in it.

use dukui::prelude::*;
use dukui::status_page;

struct Snapshots {
    wrong: bool,
}

#[derive(Commands)]
enum SnapCommand {
    /// Imports photos.
    Import,
}

impl Snapshots {
    fn page(&self) -> Element<SnapCommand> {
        if self.wrong {
            return text(t!("snap-none-found")).into_element().padding(Space::Margin);
        }
        col![
            status_page("folder-pictures", t!("snap-empty"))
                .description(t!("snap-empty-detail"))
                .command(SnapCommand::Import),
        ]
        .center()
        .height(Length::Fill)
    }
}

impl Component for Snapshots {
    type Command = SnapCommand;

    fn view(&self) -> Element<SnapCommand> {
        self.page().window_title(t!("snap-window"))
    }

    fn run(&mut self, _command: SnapCommand, _cx: &mut Cx<Self>) {}
}

fn picture(wrong: bool) -> App {
    App::new("org.example.empty")
        .window(move || Window::new(Snapshots { wrong }).size(380.0, 240.0))
}

#[dukui::preview]
pub(super) fn empty_right() -> App {
    picture(false)
}

#[dukui::preview]
fn empty_wrong() -> App {
    picture(true)
}
