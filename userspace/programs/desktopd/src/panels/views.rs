// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the panels over everything share: opening them for a key, and the
//! parts they are made of ([`parts`]).

pub(super) mod parts;

use dukui::layout::Size;
use dukui::prelude::*;
use dukui::shell::{ScreenId, ShellKey, ShellKeyKind, ShellKeyPhase};

use super::{spread, switcher};
use crate::desk::{Desk, DeskCommand, SpreadInput, ViewCommand};
use crate::views::View;

/// `key` of the desktop's own that shows the windows, from a panel of its
/// screen.
pub(super) fn open<T: Component>(key: ShellKey, desk: &Shared<Desk>, cx: &mut Cx<T>) {
    match (key.kind, key.phase) {
        (ShellKeyKind::Switch | ShellKeyKind::SwitchApp, ShellKeyPhase::Held) => {
            switch(key, desk, cx);
        }
        (ShellKeyKind::Spread | ShellKeyKind::SpreadApp, ShellKeyPhase::Pressed) => {
            spread_all(key, desk, cx);
        }
        _ => {}
    }
}

/// The size of the screen `id` in the lengths of a panel, which the person's
/// text size makes larger.
fn room(desk: &Desk, id: ScreenId) -> Option<Size> {
    let text = system::accessibility().text_size();
    let screen = desk.screen(id)?;
    Some(Size::new(f64::from(screen.size.width) / text, f64::from(screen.size.height) / text))
}

/// Opens Alt+Tab's panel, if there is something for it to list.
fn switch<T: Component>(key: ShellKey, desk: &Shared<Desk>, cx: &mut Cx<T>) {
    let made = {
        let held = desk.get();
        let room = room(&held, key.screen);
        room.and_then(|room| held.switcher_for(key, room)).map(|view| (view, held.views_opened()))
    };
    let Some((view, opened)) = made else { return };
    let window = switcher::on(view.clone(), opened + 1, desk, &desk.get());
    cx.open_window(window);
    cx.send(desk, DeskCommand::View(ViewCommand::Open(Box::new(View::Switcher(view)))));
}

/// Opens Spread on every screen, or closes it when it is open.
fn spread_all<T: Component>(key: ShellKey, desk: &Shared<Desk>, cx: &mut Cx<T>) {
    let text = system::accessibility().text_size();
    let made = {
        let held = desk.get();
        held.spread_for(key, text).map(|view| (view, held.views_opened()))
    };
    let Some((view, opened)) = made else {
        cx.send(desk, DeskCommand::View(ViewCommand::Spread(SpreadInput::Leave)));
        return;
    };
    // The panel of the key's screen opens last, which is the one that keeps
    // the keyboard.
    let mut boards: Vec<ScreenId> = view.boards().iter().map(|board| board.screen).collect();
    boards.sort_by_key(|&screen| screen == view.screen());
    for screen in boards {
        cx.open_window(spread::on(screen, view.clone(), opened + 1, desk));
    }
    cx.send(desk, DeskCommand::View(ViewCommand::Open(Box::new(View::Spread(view)))));
}
