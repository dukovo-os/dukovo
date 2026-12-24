// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Errors: what happened, and what the person can do.

use dukui::prelude::*;
use dukui::{InfoKind, info_bar};

struct Courier {
    wrong: bool,
}

#[derive(Commands)]
enum CourierCommand {
    /// Sends the message again.
    Retry,
    /// Puts the message away.
    Ok,
}

impl Courier {
    fn page(&self) -> Element<CourierCommand> {
        let bar = if self.wrong {
            info_bar(InfoKind::Error, t!("courier-code")).command(CourierCommand::Ok)
        } else {
            info_bar(InfoKind::Error, t!("courier-unsent")).command(CourierCommand::Retry)
        };
        col![
            bar,
            col![
                text(t!("courier-subject")).group_header(),
                text(t!("courier-to")).caption(),
                text(t!("courier-body")),
            ]
            .spacing(Space::Related)
            .padding(Space::Margin),
        ]
    }
}

impl Component for Courier {
    type Command = CourierCommand;

    fn view(&self) -> Element<CourierCommand> {
        self.page().window_title(t!("courier-window"))
    }

    fn run(&mut self, _command: CourierCommand, _cx: &mut Cx<Self>) {}
}

fn picture(wrong: bool) -> App {
    App::new("org.example.errors").window(move || Window::new(Courier { wrong }).size(440.0, 170.0))
}

#[dukui::preview]
pub(super) fn errors_right() -> App {
    picture(false)
}

#[dukui::preview]
fn errors_wrong() -> App {
    picture(true)
}
