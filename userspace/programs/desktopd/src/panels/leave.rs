// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The dialog before the machine shuts down or starts again, wherever that
//! was asked from. Everyone's work ends then, so it is never one press.

use dukui::prelude::*;
use dukui::shell::ScreenId;
use dukui::{Attributes, Commands};

use super::dialog::{self, Dialog, dialog};
use crate::desk::{Desk, DeskCommand};
use crate::menus::Action;
use crate::session::Ask;

/// What reaches the dialog.
#[derive(Clone, Debug, PartialEq)]
enum LeaveCommand {
    /// Do it.
    Go(Ask),
    /// Do nothing.
    Cancel,
}

impl Commands for LeaveCommand {
    fn id(&self) -> &'static str {
        match self {
            LeaveCommand::Go(_) => "leave.go",
            LeaveCommand::Cancel => "leave.cancel",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(match self {
            LeaveCommand::Go(ask) => ask.name(),
            LeaveCommand::Cancel => t!("cancel"),
        })
    }
}

/// The dialog while it is open.
struct Leave {
    desk: Shared<Desk>,
    ask: Ask,
    /// Whether the restart is for the updates that wait, which are
    /// installed before it.
    updates: bool,
}

/// Whether `ask` ends everyone's work, so that the person is asked first.
pub(super) fn asks_first(ask: Ask) -> bool {
    matches!(ask, Ask::Restart | Ask::ShutDown)
}

/// Opens the dialog for `ask` on `screen`.
pub(super) fn open<T: Component>(ask: Ask, screen: ScreenId, desk: &Shared<Desk>, cx: &mut Cx<T>) {
    show(ask, false, screen, desk, cx);
}

/// Opens the dialog that restarts into the updates that wait on `screen`.
pub(super) fn open_to_update<T: Component>(screen: ScreenId, desk: &Shared<Desk>, cx: &mut Cx<T>) {
    show(Ask::Restart, true, screen, desk, cx);
}

fn show<T: Component>(
    ask: Ask,
    updates: bool,
    screen: ScreenId,
    desk: &Shared<Desk>,
    cx: &mut Cx<T>,
) {
    let panel = dialog::panel(&desk.get(), screen, "leave", true);
    let leave = Leave { desk: desk.clone(), ask, updates };
    cx.open_window(Window::new(leave).panel(panel).unique(ask.word()));
}

impl Component for Leave {
    type Command = LeaveCommand;

    fn view(&self) -> Element<LeaveCommand> {
        let (icon, heading) = match self.ask {
            Ask::Restart if self.updates => ("view-refresh", t!("update-restart-asks")),
            Ask::Restart => ("view-refresh", t!("restart-asks")),
            _ => ("computer", t!("shut-down-asks")),
        };
        dialog(
            &self.desk.get(),
            Dialog {
                title: self.ask.name(),
                picture: dialog::picture(icon),
                heading,
                says: vec![text(t!("leave-says")).caption().into_element()],
                buttons: vec![
                    button(LeaveCommand::Cancel).into_element(),
                    button(LeaveCommand::Go(self.ask)).primary().initial_focus(),
                ],
                close: LeaveCommand::Cancel,
            },
        )
    }

    fn run(&mut self, command: LeaveCommand, cx: &mut Cx<Leave>) {
        if let LeaveCommand::Go(ask) = command {
            cx.send(
                &self.desk,
                if self.updates {
                    DeskCommand::update("restart")
                } else {
                    DeskCommand::Do(Action::Session(ask))
                },
            );
        }
        cx.close_window();
    }
}
