// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The tabs, in the title bar, and the row under them with Back, Forward
//! and the address. Both lie on the glass of the window's frame.

use dukui::drag::DataKind;
use dukui::icon;
use dukui::menu;
use dukui::prelude::*;
use dukui::style::Token;
use file_kit::menus::Does;
use file_kit::places::Where;

use super::{address, drops, name_of, search};
use crate::commands::{About, AtlasCommand, OnTab, Said};
use crate::halves::Halves;
use crate::history::Along;
use crate::look::{Face, Sign, press, sign, sized};
use crate::pane::Pane;
use crate::tabs::{Tab, TabId};
use crate::window::Atlas;
use crate::words;

/// The icon of a tab, in points.
const TAB_ICON: f64 = 14.0;
/// How large the glass balls of Back and Forward are, and their arrows.
const BALL: f64 = 26.0;
const BALL_ICON: f64 = 14.0;
/// The cross of a tab, and the plus behind the last.
const SIGN: f64 = 9.0;
/// The widest a tab is, in points.
const WIDEST_TAB: f64 = 190.0;
/// The most places that Back and Forward list.
const PLACES: usize = 12;
/// How high a tab is, and the room at both ends of what it says.
const TAB: (f64, f64) = (24.0, 8.0);

/// What a tab takes: files for its folder, and a tab for its place.
fn taken() -> [DataKind; 3] {
    let [files, paths] = drops::files();
    [files, paths, DataKind::own::<String>()]
}

/// The id that no tab has, for a tab that is dropped behind the last.
const BEHIND: TabId = TabId(u64::MAX);

/// The row of tabs, if there is one: with a single tab the window has a
/// title instead, unless the person wants the row always.
pub fn tabs(atlas: &Atlas) -> Element<AtlasCommand> {
    if atlas.tabs.count() == 1 && !atlas.common.get().files().tab_row {
        return Element::empty();
    }
    let mut row: Vec<_> = atlas.tabs.iter().map(|each| tab(atlas, each)).collect();
    let more = AtlasCommand::Key(Does::NewTab);
    let words = more.message().unwrap_or_else(words::none);
    row.push(
        press(Face::Sign, words, more)
            .by_pointer()
            .holds(row![sign(Sign::Plus, SIGN, Token::Text)].padding(6.0))
            .key("more")
            .drop(&[DataKind::own::<String>()], |data| {
                AtlasCommand::Tab(BEHIND, OnTab::Dropped(data))
            }),
    );
    row![dukui::layout::row(row).spacing(2.0).align(Align::End), spacer()]
}

fn tab(atlas: &Atlas, tab: &Tab<Halves>) -> Element<AtlasCommand> {
    let common = atlas.common.get();
    let pane = tab.holds.used();
    let (name, icon) = name_of(pane, common.places(), atlas.now);
    let icon = if matches!(pane.place(), Where::Administrator(_)) { "shield" } else { icon };
    let shown = tab.id == atlas.tabs.shown().id;
    let id = tab.id;
    // A pinned tab is its icon alone.
    let words = (!tab.pinned).then(|| text(name.clone()).single_line().shrink_priority(1));
    let close = (!tab.pinned).then(|| {
        let words = t!("atlas-close-tab", name = name.clone());
        let close = AtlasCommand::Tab(id, OnTab::Close);
        press(Face::Sign, words, close)
            .by_pointer()
            .holds(row![sign(Sign::Cross, SIGN, Token::Muted)].padding(3.0))
    });
    let content = row![sized(icon::decorative(icon), TAB_ICON), words, close]
        .spacing(Space::Label)
        .align(Align::Center);
    let content = content.padding(Inset::default().horizontal(TAB.1));
    let turn = |by: isize| AtlasCommand::Tab(atlas.tabs.beside(id, by), OnTab::Show);
    press(Face::Tab { shown }, name.clone(), AtlasCommand::Tab(id, OnTab::Show))
        .middle(AtlasCommand::Tab(id, OnTab::Close))
        .beside([turn(-1), turn(1)])
        .at_once()
        .holds(content)
        .max_width(WIDEST_TAB)
        .height(Length::Fixed(TAB.0))
        // On the tab itself: a press that a part around it did not take
        // drags nothing.
        .drag(move |atlas: &Atlas| atlas.tab_drag(id))
        .tooltip(name)
        .context_menu(menu_of_tab(atlas, tab))
        .key(id)
        .drop(&taken(), move |data| AtlasCommand::Tab(id, OnTab::Dropped(data)))
        .spring_loaded(move || AtlasCommand::Tab(id, OnTab::Show))
        .springs_for(&[DataKind::Files])
}

fn menu_of_tab(atlas: &Atlas, tab: &Tab<Halves>) -> ContextMenu<AtlasCommand> {
    let common = atlas.common.get();
    let around = atlas.around(&common, tab.holds.used(), &[], &[]);
    let around = file_kit::menus::Around { pinned: tab.pinned, ..around };
    atlas.context(&common, around.tab(), &About::Tab(tab.id))
}

/// Back, Forward and the address. With two folders side by side each has
/// an address of its own, and their names stand here.
pub fn header(atlas: &Atlas) -> Element<AtlasCommand> {
    let pane = atlas.used();
    let rest =
        if atlas.halves().are_two() { both_names(atlas) } else { address::address(atlas, pane) };
    let row = row![
        ball(atlas, pane, Along::Back),
        ball(atlas, pane, Along::Forward),
        rest,
        search::field(atlas, pane),
    ];
    let row = row.spacing(Space::Related).align(Align::Center);
    let row = row.padding(Inset::default().horizontal(2.0).bottom(5.0)).extend_glass();
    // A window with one tab has no row of them: a tab of another window is
    // dropped here.
    row.drop(&[DataKind::own::<String>()], |data| AtlasCommand::Tab(BEHIND, OnTab::Dropped(data)))
        .drop_unmarked()
}

fn both_names(atlas: &Atlas) -> Element<AtlasCommand> {
    let common = atlas.common.get();
    let mut names = atlas.halves().iter().map(|pane| name_of(pane, common.places(), atlas.now).0);
    let (left, right) = (names.next(), names.next());
    let none = words::none;
    let both = t!(
        "atlas-side-by-side",
        left = left.unwrap_or_else(none),
        right = right.unwrap_or_else(none)
    );
    text(both).single_line().width(Length::Fill)
}

/// Back or Forward. Its menu lists the places it goes to.
pub(crate) fn ball(atlas: &Atlas, pane: &Pane, along: Along) -> Element<AtlasCommand> {
    let (does, icon) = match along {
        Along::Back => (Does::Back, "arrow-previous"),
        Along::Forward => (Does::Forward, "arrow-next"),
    };
    let command = AtlasCommand::Key(does);
    let words = command.message().unwrap_or_else(words::none);
    press(Face::Ball, words.clone(), command)
        .refused(atlas.cannot_walk(along))
        .holds(sized(icon::decorative(icon), BALL_ICON))
        .width(Length::Fixed(BALL))
        .height(Length::Fixed(BALL))
        .tooltip(words)
        .context_menu(places_along(atlas, pane, along))
}

fn places_along(atlas: &Atlas, pane: &Pane, along: Along) -> ContextMenu<AtlasCommand> {
    let common = atlas.common.get();
    menu::Menu::untitled(|entries| {
        for (steps, place) in pane.history().list(along).take(PLACES).enumerate() {
            let (words, icon) = super::name_at(place, common.places(), atlas.now);
            let go = AtlasCommand::Pane(pane.id(), Said::Walk(along, steps + 1));
            entries.push(item(AtlasCommand::choice(words, icon, go)));
        }
    })
}
