// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Settings: each change holds at once.

use dukui::prelude::*;

struct Reader {
    wrong: bool,
}

#[derive(Commands)]
enum NovelCommand {
    /// Keeps the screen on while reading.
    Awake(bool),
    /// Shows the page number.
    Numbers(bool),
    /// Turns pages with a click at the side.
    Margins(bool),
    /// Downloads new books without being asked.
    Downloads(bool),
    /// Keeps the changes.
    Ok,
    /// Throws the changes away.
    Cancel,
    /// Keeps the changes so far.
    Apply,
}

impl Reader {
    fn page(&self) -> Element<NovelCommand> {
        let buttons = self.wrong.then(|| {
            button_row![
                button(NovelCommand::Ok).primary(),
                button(NovelCommand::Cancel),
                button(NovelCommand::Apply),
            ]
        });
        let settings = form![
            section![
                t!("novel-reading"),
                toggle(true, NovelCommand::Awake).switch(),
                toggle(true, NovelCommand::Numbers).switch(),
                toggle(false, NovelCommand::Margins).switch(),
            ],
            section![t!("novel-library"), toggle(false, NovelCommand::Downloads).switch()],
        ];
        col![settings, buttons].spacing(Space::Section).padding(Space::Margin)
    }
}

impl Component for Reader {
    type Command = NovelCommand;

    fn view(&self) -> Element<NovelCommand> {
        self.page().window_title(t!("novel-window"))
    }

    fn run(&mut self, _command: NovelCommand, _cx: &mut Cx<Self>) {}
}

fn picture(wrong: bool) -> App {
    App::new("org.example.settings")
        .window(move || Window::new(Reader { wrong }).size(340.0, 250.0))
}

#[dukui::preview]
pub(super) fn settings_right() -> App {
    picture(false)
}

#[dukui::preview]
fn settings_wrong() -> App {
    picture(true)
}
