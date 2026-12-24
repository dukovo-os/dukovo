// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What can be done to the icons. A change names them and not their places
//! in the list, so that it holds for the list that the file has by the time
//! it is written.
//!
//! The apps are a list in desktop.json(5), which [`Change::apply`] changes.
//! Where the others stand is [`kept`](super::kept) apart from it.

use settings_file::desktop::{At, ICONS_MOST, Item};

use super::Id;

/// A change of the icons.
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    /// An app comes, at a place of the grid if it has one, and in the
    /// list before the icon `before`.
    Add {
        /// Its launcher.
        launcher: String,
        /// Where it stands.
        at: Option<At>,
        /// The app it goes before, or none for the end.
        before: Option<String>,
    },
    /// Icons stand at places of the grid.
    Place(Vec<(Id, At)>),
    /// Apps move in the list to before another, as those of a list that is
    /// arranged by itself.
    Insert {
        /// Theirs, in their order.
        launchers: Vec<String>,
        /// The app they go before, or none for the end.
        before: Option<String>,
    },
    /// Icons go, and others get these places, so that none of them moves
    /// into a cell that is left.
    Remove(Vec<Id>, Vec<(Id, At)>),
    /// Icons come back: each app to its place of the list, and these others.
    PutBack(Vec<(usize, Item)>, Vec<Id>),
    /// An app gets a name of the person's, or loses it.
    Rename(String, Option<String>),
    /// The apps come in this order, and no icon keeps a place of its own.
    Order(Vec<String>),
}

/// Where in `items` the icon of `launcher` is, or the end.
fn before(items: &[Item], launcher: Option<&str>) -> usize {
    let found = |id| items.iter().position(|item| item.launcher == id);
    launcher.and_then(found).unwrap_or(items.len())
}

/// Gives those of `items` that `places` names the places it has for them.
fn place(items: &mut [Item], places: &[(Id, At)]) {
    for (id, at) in places {
        if let Some(item) = items.iter_mut().find(|item| id.app() == Some(&item.launcher)) {
            item.at = Some(*at);
        }
    }
}

impl Change {
    /// Does it to `items`. What it names that is not there is passed over,
    /// and a list never gets longer than [`ICONS_MOST`].
    pub fn apply(&self, items: &mut Vec<Item>) {
        match self {
            Change::Add { launcher, at, before: next } => {
                let there = items.iter().any(|item| item.launcher == *launcher);
                if !there && items.len() < ICONS_MOST {
                    let item = Item { at: *at, ..Item::new(launcher) };
                    items.insert(before(items, next.as_deref()), item);
                }
            }
            Change::Place(places) => place(items, places),
            Change::Insert { launchers, before: next } => {
                let mut moved = Vec::new();
                for launcher in launchers {
                    if let Some(at) = items.iter().position(|item| item.launcher == *launcher) {
                        moved.push(items.remove(at));
                    }
                }
                let at = before(items, next.as_deref());
                items.splice(at..at, moved);
            }
            Change::Remove(ids, places) => {
                place(items, places);
                items.retain(|item| !ids.iter().any(|id| id.app() == Some(&item.launcher)));
            }
            Change::PutBack(back, _) => {
                for (at, item) in back {
                    let there = items.iter().any(|other| other.launcher == item.launcher);
                    if !there && items.len() < ICONS_MOST {
                        items.insert((*at).min(items.len()), item.clone());
                    }
                }
            }
            Change::Rename(launcher, name) => {
                if let Some(item) = items.iter_mut().find(|item| item.launcher == *launcher) {
                    item.name.clone_from(name);
                }
            }
            Change::Order(order) => {
                let rank = |item: &Item| {
                    order.iter().position(|id| *id == item.launcher).unwrap_or(order.len())
                };
                items.sort_by_key(rank);
                for item in items.iter_mut().filter(|item| order.contains(&item.launcher)) {
                    item.at = None;
                }
            }
        }
    }

    /// The apps of `ids` that `items` has, each with its place in the list,
    /// for [`Change::PutBack`].
    #[must_use]
    pub fn taken(items: &[Item], ids: &[Id]) -> Vec<(usize, Item)> {
        let is_taken = |item: &Item| ids.iter().any(|id| id.app() == Some(&item.launcher));
        let taken = items.iter().enumerate().filter(|(_, item)| is_taken(item));
        taken.map(|(at, item)| (at, item.clone())).collect()
    }

    /// Whether something of it is written in desktop.json(5), which has the
    /// apps and the switches of the others.
    #[must_use]
    pub fn is_of_settings(&self) -> bool {
        let is_app = |(id, _): &(Id, At)| id.app().is_some();
        match self {
            Change::Place(places) => places.iter().any(is_app),
            Change::Remove(ids, places) => {
                let there = |id: &Id| id.app().is_some() || id.switch().is_some();
                ids.iter().any(there) || places.iter().any(is_app)
            }
            Change::PutBack(items, others) => !items.is_empty() || !others.is_empty(),
            Change::Add { .. } | Change::Insert { .. } | Change::Rename(..) | Change::Order(_) => {
                true
            }
        }
    }

    /// The places that it gives to icons.
    #[must_use]
    pub fn places(&self) -> &[(Id, At)] {
        match self {
            Change::Place(places) | Change::Remove(_, places) => places,
            _ => &[],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(ids: &[&str]) -> Vec<Item> {
        ids.iter().map(|id| Item::new(id)).collect()
    }

    fn ids(items: &[Item]) -> Vec<&str> {
        items.iter().map(|item| item.launcher.as_str()).collect()
    }

    fn done(list: &[&str], change: &Change) -> Vec<Item> {
        let mut list = items(list);
        change.apply(&mut list);
        list
    }

    #[test]
    fn an_app_is_added_once_and_before_what_is_named() {
        let add = |launcher: &str, before: Option<&str>| Change::Add {
            launcher: launcher.into(),
            at: None,
            before: before.map(str::to_owned),
        };
        assert_eq!(ids(&done(&["a", "b"], &add("c", Some("b")))), ["a", "c", "b"]);
        assert_eq!(ids(&done(&["a", "b"], &add("c", Some("gone")))), ["a", "b", "c"]);
        assert_eq!(ids(&done(&["a", "b"], &add("a", None))), ["a", "b"]);
        let many: Vec<String> = (0..ICONS_MOST).map(|at| format!("a/{at}")).collect();
        let mut full: Vec<Item> = many.iter().map(|id| Item::new(id)).collect();
        add("b", None).apply(&mut full);
        assert_eq!(full.len(), ICONS_MOST);
    }

    #[test]
    fn what_was_removed_comes_back_where_it_was() {
        let mut list = items(&["a", "b", "c", "d"]);
        let gone = vec![Id::App("b".into()), Id::App("d".into())];
        let taken = Change::taken(&list, &gone);
        Change::Remove(gone, Vec::new()).apply(&mut list);
        assert_eq!(ids(&list), ["a", "c"]);
        Change::PutBack(taken, Vec::new()).apply(&mut list);
        assert_eq!(ids(&list), ["a", "b", "c", "d"]);
    }

    #[test]
    fn moved_icons_keep_their_order_before_the_one_named() {
        let change =
            Change::Insert { launchers: vec!["d".into(), "a".into()], before: Some("c".into()) };
        assert_eq!(ids(&done(&["a", "b", "c", "d"], &change)), ["b", "d", "a", "c"]);
    }

    #[test]
    fn an_order_puts_the_named_first_and_takes_their_places_away() {
        let mut list = items(&["a", "hidden", "b"]);
        list[0].at = Some(At::new(2.0, 2.0));
        list[1].at = Some(At::new(3.0, 0.0));
        Change::Order(vec!["b".into(), "a".into()]).apply(&mut list);
        assert_eq!(ids(&list), ["b", "a", "hidden"]);
        assert_eq!(list[1].at, None);
        assert_eq!(list[2].at, Some(At::new(3.0, 0.0)), "one that does not show keeps its own");
    }

    #[test]
    fn a_name_comes_and_goes() {
        let named = done(&["a"], &Change::Rename("a".into(), Some("Mine".into())));
        assert_eq!(named[0].name.as_deref(), Some("Mine"));
        let mut list = named;
        Change::Rename("a".into(), None).apply(&mut list);
        assert_eq!(list[0].name, None);
    }
}
