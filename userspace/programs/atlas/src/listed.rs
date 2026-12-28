// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A list of files on the screen: the rows of one place, what is chosen
//! among them, and which of them are in sight.
//!
//! A pane has one for the place it is at. In Columns it has one more for
//! each folder beside that. What a person does in any of them is said with
//! the [`ListId`] of the list, and everything that a row can do is the same
//! in all.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use dukui::layout::Edge;
use dukui::{Cx, Keys, Selection, Visible};
use file_kit::list::{Folder, Heard, Item, News, Only, Phase};
use file_kit::names::Name;
use file_kit::order::Order;
use file_kit::places::Where;
use file_kit::search::Search;
use file_kit::views::View;

use crate::pane::With;
use crate::window::Atlas;

/// The name of a list, for the focus and to scroll it. A place that is read
/// anew has a new list, which begins at the top.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ListId(u64);

/// The rows of a place, and how they stand.
pub struct Listed {
    id: ListId,
    place: Where,
    /// None for the drives and for other computers, which are no files, and
    /// while the pane rests.
    rows: Option<Folder>,
    /// What is chosen, by the keys of the rows.
    pub chosen: Selection<Name>,
    /// The rows on the screen.
    seen: Option<Visible<Name>>,
}

impl Listed {
    /// The list of `place`, of which nothing is read yet.
    #[must_use]
    pub fn unread(place: Where) -> Listed {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Listed {
            id: ListId(NEXT.fetch_add(1, Ordering::Relaxed)),
            place,
            rows: None,
            chosen: Selection::default(),
            seen: None,
        }
    }

    /// Reads the place as `view` has it and follows it from now on, unless
    /// it does. What its folders hold is counted if it `counts`.
    pub fn read(&mut self, view: &View, counts: bool, with: With<'_>) {
        let common = with.common;
        let mut setup = common.setup(view, with.hidden, with.now);
        setup.sizes &= counts;
        if let Some(chooser) = with.chooser {
            setup.only = chooser.only();
        }
        if let Some(rows) = &self.rows {
            rows.count_folders(setup.sizes);
            return;
        }
        self.rows = match &self.place {
            Where::Folder(path) => Some(Folder::new(path, setup)),
            Where::Administrator(path) => {
                Some(Folder::as_administrator(path, common.docd().clone(), setup))
            }
            Where::Earlier(was) => Some(Folder::new(was.path(), setup)),
            Where::Trash => Some(Folder::trash(common.docd().clone(), setup)),
            Where::Recent => Some(Folder::recent(common.docd().clone(), setup)),
            Where::Shared => Some(Folder::shared(common.shared_file().into(), setup)),
            Where::Search(search) => {
                Some(Folder::search(common.finder().clone(), Arc::clone(search), setup))
            }
            Where::Computer => {
                // The free room is what is looked at here.
                common.drives().ask_room();
                None
            }
            Where::Photos(_) | Where::Network => None,
        };
    }

    /// Its name.
    #[must_use]
    pub fn id(&self) -> ListId {
        self.id
    }

    /// Whose rows these are.
    #[must_use]
    pub fn place(&self) -> &Where {
        &self.place
    }

    /// The path of the folder it lists, whoever looks at it.
    #[must_use]
    pub fn path(&self) -> Option<&str> {
        self.place.path()
    }

    /// The path of the folder that `item`, a row of it, is in: of a search
    /// each may be in another.
    #[must_use]
    pub fn folder_of<'a>(&'a self, item: &'a Item) -> Option<&'a str> {
        if item.is_gathered() {
            file_work::split(&item.key).map(|(folder, _)| folder)
        } else {
            self.path()
        }
    }

    /// The path of its row `item`, where that is a file or a folder.
    #[must_use]
    pub fn path_of(&self, item: &Item) -> Option<String> {
        self.folder_of(item).map(|folder| item.path(folder))
    }

    /// The rows, while they are read or followed.
    #[must_use]
    pub fn rows(&self) -> Option<&Folder> {
        self.rows.as_ref()
    }

    /// The rows, to be changed.
    pub fn rows_mut(&mut self) -> Option<&mut Folder> {
        self.rows.as_mut()
    }

    /// The keys of the rows, in order.
    #[must_use]
    pub fn keys(&self) -> Keys<Name> {
        self.rows.as_ref().map_or_default(Folder::keys)
    }

    /// The row with the key `key`.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&Arc<Item>> {
        self.rows.as_ref()?.get(key)
    }

    /// What is chosen, in the order in which it was.
    #[must_use]
    pub fn chosen_items(&self) -> Vec<Arc<Item>> {
        let keys = self.chosen.keys();
        keys.iter().filter_map(|key| self.get(key).cloned()).collect()
    }

    /// The rows that are chosen, in the order in which they stand. It goes
    /// through all rows: work that is asked for is given these, and what is
    /// drawn makes do with [`Listed::chosen_items`].
    #[must_use]
    pub fn chosen_rows(&self) -> Vec<Arc<Item>> {
        if self.chosen.is_empty() {
            return Vec::new();
        }
        let keys = self.keys();
        let chosen = keys.iter().filter(|key| self.chosen.contains(key));
        chosen.filter_map(|key| self.get(key).cloned()).collect()
    }

    /// The rows on the screen.
    pub fn seen(&self) -> impl Iterator<Item = &Name> {
        self.seen.iter().flat_map(|seen| seen.keys().iter())
    }

    /// Those that come next as the person scrolls, the nearest first.
    pub fn ahead(&self) -> impl Iterator<Item = &Name> {
        self.seen.iter().flat_map(|seen| seen.ahead().iter())
    }

    /// The first row that is on the screen.
    #[must_use]
    pub fn first_seen(&self) -> Option<&Name> {
        self.seen.as_ref().and_then(Visible::first)
    }

    /// The first row that is chosen and on the screen.
    #[must_use]
    pub fn chosen_in_sight(&self) -> Option<&Name> {
        self.seen.as_ref()?.keys().iter().find(|key| self.chosen.contains(key))
    }

    /// These rows are on the screen now.
    pub fn sees(&mut self, seen: Visible<Name>) {
        if let Some(rows) = &self.rows {
            rows.on_screen(&seen);
        }
        self.seen = Some(seen);
    }

    /// Takes in what the reader found, and says what that did to the rows,
    /// and whether the place is read from now on.
    pub fn hear(&mut self, news: News, cx: &mut Cx<Atlas>) -> (Heard, bool) {
        let Some(rows) = &mut self.rows else { return (Heard::default(), false) };
        let was_read = *rows.phase() == Phase::Ready;
        let heard = rows.hear(news, cx);
        let is_read = *rows.phase() == Phase::Ready;
        for key in &heard.gone {
            self.chosen.remove(key);
        }
        (heard, is_read && !was_read)
    }

    /// The rows `keys` went elsewhere, as docd said.
    pub fn take_out(&mut self, keys: &[Name], cx: &mut Cx<Atlas>) {
        let Some(rows) = &mut self.rows else { return };
        for key in rows.take_out(keys, cx).gone {
            self.chosen.remove(&key);
        }
    }

    /// Sorts the rows by `order` and shows the first of them, which are at
    /// `start`. The list stays there while the order is made and while what
    /// it goes by is still read. Returns whether they had another order.
    pub fn sort(&mut self, order: Order, start: Edge, cx: &mut Cx<Atlas>) -> bool {
        let Some(rows) = self.rows.as_mut().filter(|rows| rows.order() != order) else {
            return false;
        };
        rows.set_order(order, cx);
        cx.scroll_to(self.id, start);
        true
    }

    /// Looks for `search`, where it looked for something else, with the best
    /// that fits at the top.
    pub fn look_for(&mut self, search: Arc<Search>, cx: &mut Cx<Atlas>) {
        self.place = Where::Search(Arc::clone(&search));
        if let Some(rows) = &mut self.rows {
            rows.look_for(search);
            cx.scroll_to(self.id, Edge::Top);
        }
    }

    /// Shows hidden files, or does not. A search says itself whether it
    /// finds them.
    pub fn show_hidden(&mut self, show: bool, cx: &mut Cx<Atlas>) {
        if matches!(self.place, Where::Search(_)) {
            return;
        }
        let Some(rows) = &mut self.rows else { return };
        for key in rows.show_hidden(show, cx).gone {
            self.chosen.remove(&key);
        }
    }

    /// Shows `only` these files, and folders.
    pub fn show_only(&mut self, only: Only, cx: &mut Cx<Atlas>) {
        let Some(rows) = &mut self.rows else { return };
        for key in rows.show_only(only, cx).gone {
            self.chosen.remove(&key);
        }
    }
}
