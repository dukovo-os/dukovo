// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Buttons page.

use dukui::menu;
use dukui::prelude::*;
use dukui::style::ControlSize;

use super::{beside, shown, unavailable};

#[derive(Default)]
pub struct Buttons {
    pressed: u32,
    bold: bool,
}

#[derive(Commands)]
pub enum ButtonsCommand {
    /// Counts one press.
    #[command(icon = "edit-copy")]
    Press,
    /// Counts one press of the icon button.
    #[command(icon = "go-home")]
    Home,
    /// Counts one press of the button with a badge.
    Inbox,
    /// Counts one press of the split button.
    #[command(icon = "document-print")]
    Send,
    /// Counts one press of the main button.
    #[command(icon = "document-save")]
    Save,
    /// Shows an unavailable button.
    #[command(icon = "edit-delete")]
    Locked,
    /// Turns the toggle button on or off.
    Bold(bool),
    /// Shows an unavailable toggle button.
    LockedBold(bool),
}

impl Component for Buttons {
    type Command = ButtonsCommand;

    fn view(&self) -> Element<ButtonsCommand> {
        col![
            shown(
                t!("caption-rest"),
                col![
                    wrap![
                        button(ButtonsCommand::Press),
                        button(ButtonsCommand::Save).primary(),
                        button(ButtonsCommand::Home).icon_only(),
                        button(ButtonsCommand::Inbox).badge(3),
                    ],
                    unavailable(wrap![
                        button(ButtonsCommand::Locked),
                        unavailable(button(ButtonsCommand::Locked).primary()),
                        button(ButtonsCommand::Locked)
                            .icon_only()
                            .into_element()
                            .accessible_name(t!("buttons-locked-icon")),
                        button(ButtonsCommand::Locked)
                            .badge(3)
                            .into_element()
                            .accessible_name(t!("buttons-locked-badge")),
                    ]),
                ],
            ),
            text(t!("buttons-count", count = self.pressed)),
            beside(
                t!("caption-on"),
                toggle(self.bold, ButtonsCommand::Bold).as_button(),
                toggle(true, ButtonsCommand::LockedBold).as_button(),
            ),
            beside(
                t!("caption-menus"),
                wrap![
                    menu_button(
                        t!("buttons-more"),
                        menu![
                            t!("buttons-more"),
                            menu::item(ButtonsCommand::Press),
                            menu::item(ButtonsCommand::Save)
                        ]
                    ),
                    split_button(
                        ButtonsCommand::Send,
                        menu![t!("buttons-more"), menu::item(ButtonsCommand::Press)]
                    ),
                ],
                wrap![
                    menu_button(
                        t!("buttons-more"),
                        menu![t!("buttons-more"), menu::item(ButtonsCommand::Locked)]
                    ),
                    col![split_button(
                        ButtonsCommand::Locked,
                        menu![t!("buttons-more"), menu::item(ButtonsCommand::Locked)]
                    )]
                    .accessible_name(t!("buttons-locked-split")),
                ],
            ),
            shown(
                t!("caption-row"),
                col![button_row![
                    button(ButtonsCommand::Press),
                    button(ButtonsCommand::Save).primary(),
                ]]
                .accessible_name(t!("caption-row")),
            ),
            shown(
                t!("caption-over-scene"),
                card(
                    button_row![
                        button(ButtonsCommand::Press),
                        button(ButtonsCommand::Save).prominent(),
                    ]
                    .accessible_name(t!("caption-over-scene"))
                    .control_size(ControlSize::Scene)
                )
                .over_scene(),
            ),
        ]
    }

    fn run(&mut self, command: ButtonsCommand, _cx: &mut Cx<Buttons>) {
        match command {
            ButtonsCommand::Press
            | ButtonsCommand::Home
            | ButtonsCommand::Inbox
            | ButtonsCommand::Send
            | ButtonsCommand::Save => self.pressed += 1,
            ButtonsCommand::Bold(bold) => self.bold = bold,
            ButtonsCommand::Locked | ButtonsCommand::LockedBold(_) => {}
        }
    }

    fn command_state(&self, command: &ButtonsCommand) -> CommandState {
        match command {
            ButtonsCommand::Locked | ButtonsCommand::LockedBold(_) => {
                CommandState::unavailable(t!("unavailable-reason"))
            }
            _ => CommandState::available(),
        }
    }
}
