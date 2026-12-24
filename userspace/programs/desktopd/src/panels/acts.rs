// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a line of a menu does, whichever panel shows it.

use dukui::prelude::*;
use dukui::shell::ScreenId;

use super::super_menu::{self, At};
use super::{edit, leave, remove, run};
use crate::desk::{Desk, DeskCommand};
use crate::menus::Action;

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
        Action::Run => run::open(screen, desk, cx),
        Action::Edit(menu, lines) => edit::open(menu, lines, screen, None, desk, cx),
        Action::Session(ask) if leave::asks_first(ask) => leave::open(ask, screen, desk, cx),
        action => {
            cx.send(desk, DeskCommand::Do(action));
        }
    }
}
