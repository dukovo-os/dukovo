// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the panels over everything share: opening them for a key, and the
//! parts they are made of ([`parts`]).

pub(super) mod parts;

use dukui::Commands;
use dukui::layout::Size;
use dukui::prelude::*;
use dukui::shell::{ScreenId, ShellKey, ShellKeyKind, ShellKeyPhase};

use self::parts::{Lie, at};
use super::{app_icon, lay, overview as overview_panel, spread as spread_panel, switcher};
use crate::desk::{Desk, DeskCommand, SpreadInput, ViewCommand};
use crate::icons::Side;
use crate::look::{Words, words};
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

/// What there is of the screen `id` for a panel over the windows, in its
/// lengths, which the person's text size makes larger: the taskbar's rows
/// too, but not the columns of one at a side.
fn room(desk: &Desk, id: ScreenId) -> Option<Size> {
    let text = system::accessibility().text_size();
    let height = desk.screen(id)?.size.height;
    let (width, _) = lay::work_area(desk, id).size();
    Some(Size::new(f64::from(width) / text, f64::from(height) / text))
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

/// The title of `entry`, with that it is paused, or does not answer unless
/// it says so.
pub(super) fn title(entry: &Entry) -> Text {
    let title = Text::data(&entry.title);
    if entry.paused {
        return t!("window-paused-title", title = title);
    }
    let says_so = entry.title.to_lowercase().contains("not answering");
    if entry.stuck && !says_so { t!("window-stuck-title", title = title) } else { title }
}

/// What the screen reader calls the window of `entry`.
pub(super) fn spoken(entry: &Entry) -> Text {
    let name = t!("window-name", title = Text::data(&entry.title), app = app_name(entry));
    let name = if entry.minimized { t!("window-minimized", name = name) } else { name };
    let name = if entry.private { t!("window-private", name = name) } else { name };
    let name = if entry.edited { t!("window-edited", name = name) } else { name };
    match (entry.paused, entry.stuck) {
        (true, _) => t!("window-paused", name = name),
        (_, true) => t!("window-stuck", name = name),
        _ => name,
    }
}

/// How large the icon is that stands in place of a picture.
const LARGE_ICON: f64 = 40.0;

/// The narrowest picture that says that its window's contents are hidden.
const HIDDEN_LEAST: f64 = 100.0;

/// The icon of `entry`'s app over `why` it shows no picture.
pub(super) fn instead<C: Commands>(desk: &Desk, entry: &Entry, why: Words) -> Element<C> {
    let why = why.style(TextStyle::caption()).centered().into_element();
    let icon = icon(desk, entry, LARGE_ICON);
    col![icon, why].spacing(4.0).align(Align::Center).into_element()
}

/// What stands in place of the picture of a window whose contents are not
/// shown: only its icon where `width` does not hold the words.
pub(super) fn hidden<C: Commands>(
    desk: &Desk,
    entry: &Entry,
    width: f64,
    why: Words,
) -> Element<C> {
    if width < HIDDEN_LEAST {
        return icon(desk, entry, LARGE_ICON);
    }
    instead(desk, entry, why)
}

/// What lies on the plate that the window server draws where a private window
/// stands, `size` large: the same as in place of its preview, with a halo, as
/// the plate has the colors of the window's frame.
pub(super) fn on_plate<C: Commands>(desk: &Desk, entry: &Entry, size: Size) -> Element<C> {
    if !entry.private {
        return spacer().width(Length::Fill).height(Length::Fill);
    }
    let shown = hidden(desk, entry, size.width, words(t!("contents-hidden")).halo());
    let whole = Rect::new(Point::new(0.0, 0.0), size);
    at(size, false, vec![(whole, Lie::Middle, shown)])
}

/// The icon of `entry`'s app, `size` across.
pub(super) fn icon<C: Commands>(desk: &Desk, entry: &Entry, size: f64) -> Element<C> {
    let id = entry.key.launcher();
    let large = size > Side::Bar.points()
        && id.is_some_and(|id| desk.icons().get(id, Side::Large).is_some());
    app_icon(desk, id, if large { Side::Large } else { Side::Bar }, size)
}
