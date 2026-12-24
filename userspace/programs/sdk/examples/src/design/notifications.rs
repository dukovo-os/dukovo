// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Notifications: a title and a body that say what happened.

use dukui::card;
use dukui::prelude::*;

struct Banner {
    wrong: bool,
}

#[derive(Commands)]
enum BannerCommand {}

impl Banner {
    fn page(&self) -> Element<BannerCommand> {
        let (title, body) = if self.wrong {
            (t!("banner-vague"), t!("banner-vague-body"))
        } else {
            (t!("banner-title"), t!("banner-body"))
        };
        col![card(
            col![text(t!("banner-app")).caption(), text(title).group_header(), text(body),]
                .spacing(Space::Label),
        )]
        .padding(Space::Section)
    }
}

impl Component for Banner {
    type Command = BannerCommand;

    fn view(&self) -> Element<BannerCommand> {
        self.page().window_title(t!("banner-window"))
    }

    fn run(&mut self, command: BannerCommand, _cx: &mut Cx<Self>) {
        match command {}
    }
}

fn picture(wrong: bool) -> App {
    App::new("org.example.notifications")
        .window(move || Window::new(Banner { wrong }).size(380.0, 130.0))
}

#[dukui::preview]
pub(super) fn notifications_right() -> App {
    picture(false)
}

#[dukui::preview]
fn notifications_wrong() -> App {
    picture(true)
}
