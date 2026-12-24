// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Choices page.

use dukui::prelude::*;

use super::beside;

pub struct Choices {
    checked: bool,
    on: bool,
    size: Size,
    days: Vec<Day>,
}

impl Default for Choices {
    fn default() -> Choices {
        Choices { checked: true, on: true, size: Size::Small, days: vec![Day::Saturday] }
    }
}

#[derive(Commands)]
pub enum ChoicesCommand {
    /// Ticks or clears the check box.
    Check(bool),
    /// Turns the switch on or off.
    Switch(bool),
    /// Picks one size.
    Pick(Size),
    /// Picks a size in the segmented control.
    Segment(Size),
    /// Picks a size in the combo box.
    Drop(Size),
    /// Picks any of the days.
    Days(Vec<Day>),
    /// Shows an unavailable toggle.
    Locked(bool),
    /// Shows an unavailable choice of one.
    LockedSize(Size),
    /// Shows an unavailable choice of several.
    LockedDays(Vec<Day>),
}

#[derive(CommandArg, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    Small,
    Large,
}

#[derive(CommandArg, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Day {
    Saturday,
    Sunday,
}

impl Component for Choices {
    type Command = ChoicesCommand;

    fn view(&self) -> Element<ChoicesCommand> {
        col![
            beside(
                t!("caption-check"),
                toggle(self.checked, ChoicesCommand::Check),
                toggle(true, ChoicesCommand::Locked),
            ),
            beside(
                t!("caption-switch"),
                toggle(self.on, ChoicesCommand::Switch).switch(),
                toggle(true, ChoicesCommand::Locked).switch(),
            ),
            beside(
                t!("caption-radio"),
                choice(self.size, ChoicesCommand::Pick).radio(),
                choice(self.size, ChoicesCommand::LockedSize).radio(),
            ),
            beside(
                t!("caption-segmented"),
                choice(self.size, ChoicesCommand::Segment).segmented(),
                choice(self.size, ChoicesCommand::LockedSize).segmented(),
            ),
            beside(
                t!("caption-dropdown"),
                choice(self.size, ChoicesCommand::Drop).combo(),
                choice(self.size, ChoicesCommand::LockedSize).combo(),
            ),
            beside(
                t!("caption-several"),
                choices(self.days.clone(), ChoicesCommand::Days),
                choices(self.days.clone(), ChoicesCommand::LockedDays),
            ),
        ]
    }

    fn run(&mut self, command: ChoicesCommand, _cx: &mut Cx<Choices>) {
        match command {
            ChoicesCommand::Check(checked) => self.checked = checked,
            ChoicesCommand::Switch(on) => self.on = on,
            ChoicesCommand::Pick(size)
            | ChoicesCommand::Segment(size)
            | ChoicesCommand::Drop(size) => self.size = size,
            ChoicesCommand::Days(days) => self.days = days,
            ChoicesCommand::Locked(_)
            | ChoicesCommand::LockedSize(_)
            | ChoicesCommand::LockedDays(_) => {}
        }
    }

    fn command_state(&self, command: &ChoicesCommand) -> CommandState {
        match command {
            ChoicesCommand::Locked(_)
            | ChoicesCommand::LockedSize(_)
            | ChoicesCommand::LockedDays(_) => CommandState::unavailable(t!("unavailable-reason")),
            _ => CommandState::available(),
        }
    }
}
