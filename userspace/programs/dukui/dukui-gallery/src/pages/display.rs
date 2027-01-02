// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Display page.

use dukui::image;
use dukui::prelude::*;
use dukui::style::{Border, NamedColor};

use crate::code::LookCommand;

use super::{beside, gradient, shown};

#[derive(Default)]
pub struct Display {
    opened: u32,
    /// The stars the rating holds.
    stars: f32,
}

#[derive(Commands)]
#[commands(uses(LookCommand))]
pub enum DisplayCommand {
    /// Counts one opening.
    Open,
    /// Gives stars.
    Rate(f32),
    /// Shows an unavailable card.
    Locked,
}

impl Component for Display {
    type Command = DisplayCommand;

    fn view(&self) -> Element<DisplayCommand> {
        let person = PersonName::new("Ada", "Lovelace");
        col![
            shown(t!("caption-icon"), icon("go-home", t!("display-icon"))),
            shown(
                t!("caption-picture"),
                image(gradient(), t!("display-picture")).size_hint(160.0, 90.0)
            ),
            shown(
                t!("caption-avatar"),
                wrap![
                    avatar(&person, None).presence(Presence::Online),
                    avatar_stack([avatar(&person, None), avatar(&person, None)])
                ]
            ),
            beside(
                t!("caption-cards-pressed"),
                card(col![
                    text(t!("display-card")),
                    text(t!("display-opened", count = self.opened)).caption(),
                ])
                .on_activate(DisplayCommand::Open),
                card(text(t!("display-card"))).on_activate(DisplayCommand::Locked),
            ),
            shown(
                t!("caption-picture-card"),
                card(text(t!("display-picture-card")))
                    .picture(
                        image::decorative(gradient()).fit(Fit::Cover).height(Length::Fixed(56.0)),
                    )
                    .width(Length::Fixed(140.0))
                    .border(Border::Chosen),
            ),
            shown(t!("caption-swatch"), swatch(NamedColor::Blue, t!("display-swatch"))),
            shown(
                t!("caption-badges"),
                wrap![
                    badge(t!("display-badge-muted")),
                    badge(t!("display-badge-highlighted")).tone(BadgeTone::Highlighted),
                    badge(t!("display-badge-ok")).tone(BadgeTone::Ok),
                    badge(t!("display-badge-warning")).tone(BadgeTone::Warning),
                    badge(t!("display-badge-danger")).tone(BadgeTone::Danger),
                ]
            ),
            shown(
                t!("caption-stars"),
                wrap![
                    rating(self.stars, DisplayCommand::Rate).halves().clearable(),
                    rating_shown(4.5)
                ]
            ),
            shown(
                t!("caption-placeholder"),
                text(t!("display-placeholder")).placeholder_while(true)
            ),
            beside(
                t!("caption-status"),
                status_page("go-home", t!("display-status"))
                    .description(t!("display-about"))
                    .command(DisplayCommand::Open),
                status_page("go-home", t!("display-status"))
                    .description(t!("display-about"))
                    .command(DisplayCommand::Locked),
            ),
        ]
    }

    fn run(&mut self, command: DisplayCommand, _cx: &mut Cx<Display>) {
        match command {
            DisplayCommand::Open => self.opened += 1,
            DisplayCommand::Rate(stars) => self.stars = stars,
            DisplayCommand::Locked => {}
        }
    }

    fn command_state(&self, command: &DisplayCommand) -> CommandState {
        match command {
            DisplayCommand::Locked => CommandState::unavailable(t!("unavailable-reason")),
            _ => CommandState::available(),
        }
    }
}
