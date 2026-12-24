// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Accessibility: a state that is said, and one that only a color tells.

use dukui::prelude::*;
use dukui::style::NamedColor;
use dukui::swatch;

struct Chores {
    wrong: bool,
}

#[derive(Commands)]
enum DutyCommand {}

impl Chores {
    fn page(&self) -> Element<DutyCommand> {
        let chores = [
            (t!("duty-plants"), NamedColor::Red, t!("duty-late")),
            (t!("duty-bins"), NamedColor::Orange, t!("duty-today")),
            (t!("duty-floor"), NamedColor::Green, t!("duty-done")),
        ];
        col![
            text(t!("duty-week")).group_header(),
            dukui::layout::col(
                chores
                    .into_iter()
                    .map(|(chore, color, state)| {
                        row![
                            swatch(color, state.clone()),
                            text(chore),
                            spacer(),
                            (!self.wrong).then(|| text(state).caption()),
                        ]
                        .spacing(Space::Related)
                        .align(Align::Center)
                    })
                    .collect::<Vec<_>>()
            )
            .spacing(Space::Related),
        ]
        .spacing(Space::Related)
        .padding(Space::Margin)
    }
}

impl Component for Chores {
    type Command = DutyCommand;

    fn view(&self) -> Element<DutyCommand> {
        self.page().window_title(t!("duty-window"))
    }

    fn run(&mut self, command: DutyCommand, _cx: &mut Cx<Self>) {
        match command {}
    }
}

fn picture(wrong: bool) -> App {
    App::new("org.example.accessibility")
        .window(move || Window::new(Chores { wrong }).size(300.0, 150.0))
}

#[dukui::preview]
pub(super) fn accessibility_right() -> App {
    picture(false)
}

#[dukui::preview]
fn accessibility_wrong() -> App {
    picture(true)
}
