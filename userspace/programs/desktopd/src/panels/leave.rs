// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The dialog before the machine shuts down or starts again, wherever that
//! was asked from. Everyone's work ends then, so it is never one press.

use dukui::prelude::*;
use dukui::shell::ScreenId;
use dukui::{Attributes, Commands};

use super::dialog::{self, Dialog, dialog};
use crate::desk::{Desk, DeskCommand, StartupCommand};
use crate::for_clients::ForClients;
use crate::menus::Action;
use crate::session::Ask;

/// What reaches the dialog.
#[derive(Clone, Debug, PartialEq)]
enum LeaveCommand {
    /// Do it.
    Go(Ask),
    /// Do nothing.
    Cancel,
    /// The desktop's state changed, so that the dialog is drawn again.
    Changed,
    /// Have the apps that are open be opened again, or not.
    OpenAgain(bool),
}

impl SetsValue<bool> for LeaveCommand {
    fn with_value(self, value: bool) -> LeaveCommand {
        match self {
            LeaveCommand::OpenAgain(_) => LeaveCommand::OpenAgain(value),
            other => other,
        }
    }
}

impl Commands for LeaveCommand {
    fn id(&self) -> &'static str {
        match self {
            LeaveCommand::Go(_) => "leave.go",
            LeaveCommand::Cancel => "leave.cancel",
            LeaveCommand::Changed => "leave.changed",
            LeaveCommand::OpenAgain(_) => "leave.open-again",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(match self {
            LeaveCommand::Changed => return None,
            LeaveCommand::Go(ask) => ask.name(),
            LeaveCommand::Cancel => t!("cancel"),
            LeaveCommand::OpenAgain(_) => t!("open-again-switch"),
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

/// Opens the dialog for `ask` on `screen` for a command of an AI client's
/// that the person said yes to: the same dialog as from the power menu, so
/// that they still say the last word over what is not saved.
pub(crate) fn ask_from_client(
    ask: Ask,
    screen: ScreenId,
    desk: &Shared<Desk>,
    cx: &mut ModelCx<ForClients>,
) {
    cx.open_window(window(ask, false, screen, desk));
}

fn show<T: Component>(
    ask: Ask,
    updates: bool,
    screen: ScreenId,
    desk: &Shared<Desk>,
    cx: &mut Cx<T>,
) {
    cx.open_window(window(ask, updates, screen, desk));
}

fn window(ask: Ask, updates: bool, screen: ScreenId, desk: &Shared<Desk>) -> Window<Leave> {
    let panel = dialog::panel(&desk.get(), screen, "leave", true);
    let leave = Leave { desk: desk.clone(), ask, updates };
    Window::new(leave).panel(panel).unique(ask.word())
}

impl Component for Leave {
    type Command = LeaveCommand;

    fn view(&self) -> Element<LeaveCommand> {
        let (icon, heading) = match self.ask {
            Ask::Restart if self.updates => ("view-refresh", t!("update-restart-asks")),
            Ask::Restart => ("view-refresh", t!("restart-asks")),
            _ => ("computer", t!("shut-down-asks")),
        };
        let desk = self.desk.get();
        let mut says = vec![text(t!("leave-says")).caption().into_element()];
        // Where everyone's file fixes it there is nothing to choose.
        if !desk.settings().is_fixed("session.open_again") {
            let on = desk.settings().session.open_again;
            says.push(toggle(on, LeaveCommand::OpenAgain).into_element());
        }
        dialog(
            &desk,
            Dialog {
                title: self.ask.name(),
                picture: dialog::picture(icon),
                heading,
                says,
                buttons: vec![
                    button(LeaveCommand::Cancel).into_element(),
                    button(LeaveCommand::Go(self.ask)).primary().initial_focus(),
                ],
                close: LeaveCommand::Cancel,
            },
        )
    }

    fn subscriptions(&self) -> Subscriptions<LeaveCommand> {
        subscriptions![changes(&self.desk, LeaveCommand::Changed)]
    }

    fn run(&mut self, command: LeaveCommand, cx: &mut Cx<Leave>) {
        if command == LeaveCommand::Changed {
            return;
        }
        if let LeaveCommand::OpenAgain(on) = command {
            let keep = StartupCommand::Keep(on);
            cx.send(&self.desk, DeskCommand::Startup(keep));
            return;
        }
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
