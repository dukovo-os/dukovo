// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a line of a menu does, whichever panel shows it.

use dukui::prelude::*;
use dukui::shell::ScreenId;

use super::super_menu::{self, At};
use super::{leave, remove, views};
use crate::desk::{Desk, DeskCommand};
use crate::menus::{Action, RowAct};

/// Does what `action` asks, from a panel on `screen`: what opens a panel
/// opens it there, and the rest is the desk's.
pub(super) fn act<T: Component>(
    action: Action,
    screen: ScreenId,
    desk: &Shared<Desk>,
    cx: &mut Cx<T>,
) {
    match action {
        Action::Search => super_menu::open(&At::Top, screen, desk, cx),
        Action::AllApps => super_menu::open(&At::All, screen, desk, cx),
        Action::Details(id) => super_menu::open(&At::Details(id), screen, desk, cx),
        Action::Uninstall(id) => remove::open(id, screen, desk, cx),
        Action::Session(ask) if leave::asks_first(ask) => leave::open(ask, screen, desk, cx),
        Action::EveryWindow => views::spread(screen, desk, cx),
        Action::Row(screen, RowAct::Name(place) | RowAct::NameShown(place)) => {
            views::overview(screen, Some(place as usize), desk, cx);
        }
        Action::Row(screen, RowAct::EveryDesktop) => views::overview(screen, None, desk, cx),
        action => {
            cx.send(desk, DeskCommand::Do(action));
        }
    }
}
