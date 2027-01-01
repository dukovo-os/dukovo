// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Text page.

use dukui::prelude::*;

use crate::code::LookCommand;

use super::{beside, shown};

#[derive(Default)]
pub struct Text {
    followed: u32,
}

#[derive(Commands)]
#[commands(uses(LookCommand))]
pub enum TextCommand {
    /// Counts one following of the link.
    Follow,
    /// Shows an unavailable button.
    Locked,
}

impl Component for Text {
    type Command = TextCommand;

    fn view(&self) -> Element<TextCommand> {
        col![
            shown(
                t!("caption-styles"),
                col![
                    text(t!("text-display")).display(),
                    text(t!("text-large-title")).large_title(),
                    text(t!("text-title")).title(),
                    text(t!("text-heading")).heading(),
                    text(t!("text-subheading")).subheading(),
                    text(t!("text-group")).group_header(),
                    text(t!("text-body")),
                    text(t!("text-caption")).caption(),
                    text(t!("text-mono")).mono(),
                ]
            ),
            shown(t!("text-label"), row![icon("go-home", t!("text-icon")), text(t!("text-body"))]),
            shown(t!("text-keys"), keys_label("Ctrl+Shift+I")),
            shown(t!("text-more"), text(t!("text-long")).max_lines(2).more().max_width(320.0)),
            shown(
                t!("text-measure"),
                text(format::measure(5.0, format::Unit::Kilometer).width(format::Width::Long))
            ),
            beside(
                t!("caption-link"),
                col![
                    link(TextCommand::Follow),
                    row![
                        text(t!("text-followed", count = self.followed)).caption(),
                        link(TextCommand::Follow).caption(),
                    ],
                ],
                link(TextCommand::Locked),
            ),
        ]
    }

    fn run(&mut self, command: TextCommand, _cx: &mut Cx<Text>) {
        match command {
            TextCommand::Follow => self.followed += 1,
            TextCommand::Locked => {}
        }
    }

    fn command_state(&self, command: &TextCommand) -> CommandState {
        match command {
            TextCommand::Locked => CommandState::unavailable(t!("unavailable-reason")),
            _ => CommandState::available(),
        }
    }
}
