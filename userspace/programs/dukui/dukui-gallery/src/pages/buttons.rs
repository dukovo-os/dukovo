// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Buttons page.

use std::time::Duration;

use dukui::menu;
use dukui::prelude::*;
use dukui::style::ControlSize;

use crate::code::LookCommand;

use super::choices::Size;
use super::{beside, shown, unavailable};

/// How long the button that erases is held.
const HOLD: Duration = Duration::from_secs(1);

#[derive(Default)]
pub struct Buttons {
    pressed: u32,
    bold: bool,
    size: Size,
}

#[derive(Commands)]
#[commands(uses(LookCommand))]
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
    /// Counts one press of the button that destroys.
    #[command(destructive)]
    Delete,
    /// Counts one hold of the button that erases.
    Erase,
    /// Counts one press of the button that warns.
    Halt,
    /// Starts an install, shown as under way.
    Install,
    /// Counts one stopping of the install.
    Stop,
    /// Turns the toggle button on or off.
    Bold(bool),
    /// Shows an unavailable toggle button.
    LockedBold(bool),
    /// Picks a size in the menu.
    Size(Size),
    /// Counts from none again.
    Begin,
    /// Sets the count, on a slider in the menu.
    SetCount(u32),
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
                        button(ButtonsCommand::Save).ball(),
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
                    text(t!("buttons-count", count = self.pressed)),
                ],
            ),
            shown(
                t!("caption-held"),
                wrap![
                    button(ButtonsCommand::Delete),
                    button(ButtonsCommand::Erase).destructive().hold(HOLD),
                ]
            ),
            shown(t!("caption-warns"), button(ButtonsCommand::Halt).warns().into_element()),
            shown(
                t!("caption-working"),
                wrap![
                    button(ButtonsCommand::Install)
                        .progress(Some(0.4))
                        .on_stop(ButtonsCommand::Stop),
                    button(ButtonsCommand::Install).progress(None).on_stop(ButtonsCommand::Stop),
                ]
            ),
            beside(
                t!("caption-on"),
                toggle(self.bold, ButtonsCommand::Bold).as_button(),
                toggle(true, ButtonsCommand::LockedBold).as_button(),
            ),
            beside(
                t!("caption-options"),
                wrap![
                    toggle(self.bold, ButtonsCommand::Bold).as_option(),
                    menu_button(
                        t!("buttons-size"),
                        menu![
                            t!("buttons-size"),
                            menu::radio_items(self.size, ButtonsCommand::Size)
                        ]
                    )
                    .as_option(),
                    button(ButtonsCommand::Save).primary(),
                ],
                toggle(true, ButtonsCommand::LockedBold).as_option(),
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
                t!("caption-entries"),
                menu_button(
                    t!("buttons-entries"),
                    menu![
                        t!("buttons-entries"),
                        menu::check_item(self.bold, ButtonsCommand::Bold),
                        menu::separator(),
                        menu::heading(t!("buttons-size")),
                        menu::radio_items(self.size, ButtonsCommand::Size),
                        menu::separator(),
                        menu::slider_item(self.pressed.min(20), 0..=20, ButtonsCommand::SetCount),
                        submenu![
                            t!("buttons-more"),
                            menu::radio_item(self.pressed == 0, ButtonsCommand::Begin),
                            menu::item(ButtonsCommand::Press),
                        ],
                    ]
                ),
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
            | ButtonsCommand::Delete
            | ButtonsCommand::Erase
            | ButtonsCommand::Halt
            | ButtonsCommand::Install
            | ButtonsCommand::Stop
            | ButtonsCommand::Save => self.pressed += 1,
            ButtonsCommand::Bold(bold) => self.bold = bold,
            ButtonsCommand::Size(size) => self.size = size,
            ButtonsCommand::Begin => self.pressed = 0,
            ButtonsCommand::SetCount(count) => self.pressed = count,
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
