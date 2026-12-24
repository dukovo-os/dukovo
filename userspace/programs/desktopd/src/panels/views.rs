// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the panels over everything share: opening them for a key, and the
//! parts they are made of ([`parts`]).

pub(super) mod parts;

use dukui::layout::Size;
use dukui::prelude::*;
use dukui::shell::{ScreenId, ShellKey, ShellKeyKind, ShellKeyPhase};

use super::{app_icon, overview as overview_panel, spread as spread_panel, switcher};
use crate::desk::{Desk, DeskCommand, SpreadInput, ViewCommand};
use crate::icons::Side;
use crate::overview::Input;
use crate::views::{Entry, View};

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
        (ShellKeyKind::Overview, ShellKeyPhase::Pressed) => {
            overview(key.screen, None, desk, cx);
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

/// Opens Spread on every screen for the person, who is on `screen`.
pub(super) fn spread<T: Component>(screen: ScreenId, desk: &Shared<Desk>, cx: &mut Cx<T>) {
    let (kind, phase) = (ShellKeyKind::Spread, ShellKeyPhase::Pressed);
    spread_all(ShellKey { kind, phase, number: 0, screen }, desk, cx);
}

/// Opens the desktops' overview on `screen`, with the name of the desktop at
/// `naming` ready to type, or closes it when it is open.
pub(super) fn overview<T: Component>(
    screen: ScreenId,
    naming: Option<usize>,
    desk: &Shared<Desk>,
    cx: &mut Cx<T>,
) {
    let text = system::accessibility().text_size();
    let made = {
        let held = desk.get();
        held.overview_for(screen, text, naming).map(|view| (view, held.views_opened()))
    };
    let Some((view, opened)) = made else {
        cx.send(desk, DeskCommand::View(ViewCommand::Overview(Input::Leave)));
        return;
    };
    cx.open_window(overview_panel::on(view.clone(), opened + 1, desk));
    let view = View::Overview(Box::new(view));
    cx.send(desk, DeskCommand::View(ViewCommand::Open(Box::new(view))));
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
        cx.open_window(spread_panel::on(screen, view.clone(), opened + 1, desk));
    }
    cx.send(desk, DeskCommand::View(ViewCommand::Open(Box::new(View::Spread(view)))));
}

/// The name of the app of `entry`, or "Program" for one without.
pub(super) fn app_name(entry: &Entry) -> Text {
    if entry.app.is_empty() { t!("a-program") } else { Text::data(&entry.app) }
}

/// The title of `entry`, with that it does not answer unless it says so.
pub(super) fn title(entry: &Entry) -> Text {
    let title = Text::data(&entry.title);
    let says_so = entry.title.to_lowercase().contains("not answering");
    if entry.stuck && !says_so { t!("window-stuck-title", title = title) } else { title }
}

/// What the screen reader calls the window of `entry`.
pub(super) fn spoken(entry: &Entry) -> Text {
    let name = t!("window-name", title = Text::data(&entry.title), app = app_name(entry));
    let name = if entry.minimized { t!("window-minimized", name = name) } else { name };
    if entry.stuck { t!("window-stuck", name = name) } else { name }
}

/// The icon of `entry`'s app, `size` across.
pub(super) fn icon<C>(desk: &Desk, entry: &Entry, size: f64) -> Element<C> {
    let id = entry.key.launcher();
    let large = size > Side::Bar.points()
        && id.is_some_and(|id| desk.icons().get(id, Side::Large).is_some());
    app_icon(desk, id, if large { Side::Large } else { Side::Bar }, size)
}
