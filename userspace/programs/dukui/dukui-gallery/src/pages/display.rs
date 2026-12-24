// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Display page.

use dukui::image::{Alpha, Image};
use dukui::prelude::*;
use dukui::style::NamedColor;

use super::{beside, shown};

#[derive(Default)]
pub struct Display {
    opened: u32,
}

#[derive(Commands)]
pub enum DisplayCommand {
    /// Counts one opening.
    Open,
    /// Shows an unavailable card.
    Locked,
}

/// A small picture made here, so that the gallery ships no file.
fn gradient() -> Image {
    let pixels = (0..=255u8).flat_map(|red| [red, 0x66, 0x99, 0xff]).cycle().take(256 * 144 * 4);
    Image::new(256, 144, pixels.collect(), Alpha::Straight).expect("4 bytes for each pixel")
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
                t!("display-opened", count = self.opened),
                card(text(t!("display-card"))).on_activate(DisplayCommand::Open),
                card(text(t!("display-card"))).on_activate(DisplayCommand::Locked),
            ),
            shown(t!("caption-swatch"), swatch(NamedColor::Blue, t!("display-swatch"))),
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
