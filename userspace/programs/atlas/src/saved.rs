// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is kept of a window's tabs: the places, the pins, the one that
//! shows and the two halves. A window that comes back after a sign-out is
//! made of it, and so is a tab that is dragged into another window. Nothing
//! of the files themselves is kept: each place is read again, without
//! holding up the start, and a tab whose place is gone or whose computer
//! does not answer says so in its place.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use dukui::{Restore, Shared, Stored};
use file_kit::places::Where;
use file_kit::search::Search;

use crate::address::path;
use crate::common::Common;
use crate::halves::Halves;
use crate::pane::Pane;
use crate::tabs::Tabs;
use crate::window::Atlas;

/// The most tabs that a window comes back with: what is saved can be changed
/// by any program of the person's.
const MOST_TABS: usize = 100;
/// How many places before the one it is at a tab takes along.
const MOST_BACK: usize = 15;

/// The number of the next window that is made.
static NEXT: AtomicU64 = AtomicU64::new(1);

/// A number that no other window of this run has.
pub(crate) fn number() -> u64 {
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// Keeps `number`, which a window that comes back had, from being given out
/// again.
pub(crate) fn take_number(number: u64) {
    NEXT.fetch_max(number.saturating_add(1), Ordering::Relaxed);
}

/// A place in words.
#[derive(Stored, Clone, Debug, Default, PartialEq)]
pub struct Place {
    /// The path of a folder, or the word for one of Atlas's own places.
    pub at: String,
    /// What is looked for from there, or nothing.
    pub words: String,
}

/// One view of a place.
#[derive(Stored, Clone, Debug, Default, PartialEq)]
pub struct View {
    /// Where it is.
    pub at: Place,
    /// Where it was before, the oldest first.
    pub back: Vec<Place>,
}

/// One tab.
#[derive(Stored, Clone, Debug, Default, PartialEq)]
pub struct Tab {
    /// Whether it is pinned.
    pub pinned: bool,
    /// The view on the left, which is the only one of most tabs.
    pub left: View,
    /// The view beside it, if there is one: none or one. A list, since what
    /// is dragged has no form for something left out.
    pub right: Vec<View>,
    /// Whether the right one is in use.
    pub on_right: bool,
}

/// What a window comes back with.
#[derive(Stored, Clone, Debug, Default, PartialEq)]
pub struct Window {
    /// Its number, by which its lasting name goes.
    pub number: u64,
    /// Its tabs, from the first.
    pub tabs: Vec<Tab>,
    /// The place of the one that shows.
    pub shown: u32,
}

fn place_of(place: &Where) -> Place {
    let word = |word: &str| Place { at: word.to_owned(), words: String::new() };
    match place {
        // A look as an administrator, or at an earlier moment, comes back as
        // the folder: neither asks anything of the person at sign-in.
        Where::Folder(path) | Where::Administrator(path) | Where::Photos(path) => word(path),
        Where::Earlier(was) => word(was.path()),
        Where::Computer => word("computer"),
        Where::Trash => word("trash"),
        Where::Recent => word("recent"),
        Where::Shared => word("shared"),
        Where::Network => word("network"),
        Where::Search(search) => Place { at: search.folder.clone(), words: search.typed.clone() },
    }
}

fn read(place: &Place, common: &Common) -> Where {
    let home = common.places().home();
    if !place.words.is_empty() {
        let from = Where::Folder(place.at.clone());
        let mut search = Search::begun_at(&from, common.places());
        search.typed.clone_from(&place.words);
        return Where::Search(Arc::new(search));
    }
    if place.at.starts_with('/') {
        return Where::Folder(place.at.clone());
    }
    path::own(&place.at, home).unwrap_or_else(|| Where::Folder(home.to_owned()))
}

fn view_of(pane: &Pane) -> View {
    let before = pane.history().list(crate::history::Along::Back).take(MOST_BACK);
    let mut back: Vec<Place> = before.map(place_of).collect();
    back.reverse();
    View { at: place_of(pane.place()), back }
}

fn pane_of(view: &View, common: &Common) -> Pane {
    let back = view.back.iter().take(MOST_BACK);
    let places: Vec<Where> =
        back.chain(std::iter::once(&view.at)).map(|place| read(place, common)).collect();
    Pane::along(places, common)
}

/// What is kept of a tab that holds `halves`.
pub(crate) fn tab_of(pinned: bool, halves: &Halves) -> Tab {
    let mut views = halves.iter().map(view_of);
    let left = views.next().unwrap_or_default();
    Tab { pinned, left, right: views.collect(), on_right: halves.is_on_right() }
}

/// The panes of the tab `tab`, which rest.
pub(crate) fn halves_of(tab: &Tab, common: &Common) -> Halves {
    let mut halves = Halves::of(pane_of(&tab.left, common));
    if let Some(right) = tab.right.first() {
        halves.put_beside(pane_of(right, common));
        if !tab.on_right {
            halves.cross();
        }
    }
    halves
}

/// What a tab that is dragged carries, which no other program is given.
#[derive(Stored, Clone, Debug, Default, PartialEq)]
pub struct Carried {
    /// The window it is dragged from.
    pub window: u64,
    /// Which of that window's tabs it is.
    pub id: u64,
    /// What it holds, for another window to make it of.
    pub tab: Tab,
}

impl Restore for Atlas {
    type Saved = Window;

    fn name(&self) -> String {
        format!("window-{}", self.number)
    }

    fn save(&self) -> Window {
        let tabs = self.tabs.iter().take(MOST_TABS).map(|tab| tab_of(tab.pinned, &tab.holds));
        let shown = self.tabs.place(self.tabs.shown().id).unwrap_or_default();
        Window {
            number: self.number,
            tabs: tabs.collect(),
            shown: u32::try_from(shown).unwrap_or_default(),
        }
    }

    /// A chooser answers a program that waits for it, which is gone by then.
    fn comes_back(&self) -> bool {
        self.chooser.is_none()
    }

    fn restore(saved: Window) -> Atlas {
        take_number(saved.number);
        let tabs = tabs_of(&saved);
        let atlas = Atlas::of_tabs(Shared::of_app(), Shared::of_app(), tabs, None);
        Atlas { number: saved.number, ..atlas }
    }
}

/// The tabs of the window `window`; one at Home if it has none.
pub(crate) fn tabs_of(window: &Window) -> Tabs<Halves> {
    let common: Shared<Common> = Shared::of_app();
    let common = common.get();
    let mut kept = window.tabs.iter().take(MOST_TABS);
    let first = kept.next().cloned().unwrap_or_default();
    let mut tabs = Tabs::of(halves_of(&first, &common));
    let id = tabs.shown().id;
    tabs.pin(id, first.pinned);
    for tab in kept {
        let id = tabs.take_in(halves_of(tab, &common), tabs.count());
        tabs.pin(id, tab.pinned);
    }
    let shown = tabs.iter().nth(window.shown as usize).map(|tab| tab.id);
    if let Some(shown) = shown {
        tabs.show(shown);
    }
    tabs
}
