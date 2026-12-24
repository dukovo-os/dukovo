// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Sliders page.

use dukui::prelude::*;
use dukui::progress;

use super::{beside, shown};

pub struct Sliders {
    level: u32,
}

impl Default for Sliders {
    fn default() -> Sliders {
        Sliders { level: 40 }
    }
}

#[derive(Commands)]
pub enum SlidersCommand {
    /// Sets the level the slider, meter and bar show.
    Level(u32),
    /// Shows an unavailable slider.
    Locked(u32),
}

impl Component for Sliders {
    type Command = SlidersCommand;

    fn view(&self) -> Element<SlidersCommand> {
        col![
            beside(
                t!("caption-slider"),
                slider(self.level, SlidersCommand::Level).range(0..=100),
                slider(50, SlidersCommand::Locked).range(0..=100),
            ),
            shown(
                t!("caption-meter"),
                meter(f64::from(self.level), 0.0..=100.0)
                    .high(80.0)
                    .accessible_name(t!("sliders-meter"))
            ),
            shown(
                t!("caption-progress"),
                progress(f64::from(self.level) / 100.0).accessible_name(t!("sliders-progress"))
            ),
            shown(
                t!("caption-busy"),
                wrap![
                    progress::busy().accessible_name(t!("sliders-busy")),
                    progress::ring().accessible_name(t!("sliders-busy"))
                ]
            ),
        ]
    }

    fn run(&mut self, command: SlidersCommand, _cx: &mut Cx<Sliders>) {
        match command {
            SlidersCommand::Level(level) => self.level = level,
            SlidersCommand::Locked(_) => {}
        }
    }

    fn command_state(&self, command: &SlidersCommand) -> CommandState {
        match command {
            SlidersCommand::Locked(_) => CommandState::unavailable(t!("unavailable-reason")),
            _ => CommandState::available(),
        }
    }
}
