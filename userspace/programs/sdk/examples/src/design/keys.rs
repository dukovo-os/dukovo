// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Keys: the ones people know from other apps, and ones they have to learn.

use dukui::keys_label;
use dukui::prelude::*;

struct Memos {
    wrong: bool,
}

#[derive(Commands)]
enum JottingCommand {}

impl Memos {
    fn page(&self) -> Element<JottingCommand> {
        let keys = if self.wrong {
            ["Ctrl+Alt+M", "Ctrl+G", "Ctrl+R", "Ctrl+D"]
        } else {
            ["Ctrl+N", "Ctrl+F", "F2", "Delete"]
        };
        let names =
            [t!("jotting-new"), t!("jotting-find"), t!("jotting-rename"), t!("jotting-delete")];
        col![
            text(t!("jotting-keys")).group_header(),
            dukui::layout::col(
                names
                    .into_iter()
                    .zip(keys)
                    .map(|(name, key)| row![text(name), spacer(), keys_label(key)])
                    .collect::<Vec<_>>()
            )
            .spacing(Space::Related),
        ]
        .spacing(Space::Related)
        .padding(Space::Margin)
    }
}

impl Component for Memos {
    type Command = JottingCommand;

    fn view(&self) -> Element<JottingCommand> {
        self.page().window_title(t!("jotting-window"))
    }

    fn run(&mut self, command: JottingCommand, _cx: &mut Cx<Self>) {
        match command {}
    }
}

fn picture(wrong: bool) -> App {
    App::new("org.example.keys").window(move || Window::new(Memos { wrong }).size(300.0, 170.0))
}

#[dukui::preview]
pub(super) fn keys_right() -> App {
    picture(false)
}

#[dukui::preview]
fn keys_wrong() -> App {
    picture(true)
}
