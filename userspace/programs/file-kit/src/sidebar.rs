// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The folders of the home as the sidebar has them: in which order they
//! stand and which of them show. Atlas draws its sidebar by it, and the
//! page of Settings where a person puts the folders in order lists the same.
//!
//! It goes by the settings alone (`sidebar` in files.json(5)), so that a
//! folder that does not show has a reason there: it was hidden, or new
//! folders do not join by themselves and nobody put it in yet.

use crate::places::{Place, Places};
use crate::settings::Sidebar;

/// The folders that every home is made with, in the order they have here
/// until the person gives them another.
const MADE: [Place; 7] = [
    Place::Desktop,
    Place::Documents,
    Place::Downloads,
    Place::Music,
    Place::Pictures,
    Place::Videos,
    Place::Development,
];

/// A folder of the home.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InHome {
    /// Its path.
    pub path: String,
    /// Whether the sidebar shows it.
    pub shows: bool,
}

/// The folders `folders` of the home, which come by name, in the order of
/// the sidebar: as the person put them, then those that every home is made
/// with, then the others by name.
#[must_use]
pub fn of_home(folders: Vec<String>, sidebar: &Sidebar, places: &Places) -> Vec<InHome> {
    let ordered = |path: &String| sidebar.order.iter().position(|its| its == path);
    let place = |path: &String| {
        let made = MADE.iter().position(|made| Some(*made) == places.place(path));
        (ordered(path).unwrap_or(usize::MAX), made.unwrap_or(usize::MAX))
    };
    // One that nobody put in and that not every home has is a new one.
    let is_new = |path: &String| ordered(path).is_none() && places.place(path).is_none();
    let mut folders = folders;
    // Those that are equal stay as they came, by name.
    folders.sort_by_key(place);
    let folder = |path: String| InHome {
        shows: !sidebar.hidden.contains(&path) && (sidebar.join || !is_new(&path)),
        path,
    };
    folders.into_iter().map(folder).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Files;

    fn listed(sidebar: &Sidebar) -> Vec<(String, bool)> {
        let folders = ["applications", "documents", "music", "notes", "work"];
        let folders = folders.map(|name| format!("/users/dana/{name}")).to_vec();
        let all = of_home(folders, sidebar, &Places::new("/users/dana"));
        all.into_iter().map(|its| (its.path.replace("/users/dana/", ""), its.shows)).collect()
    }

    fn sidebar(join: bool, order: &[&str], hidden: &[&str]) -> Sidebar {
        let paths = |names: &[&str]| names.iter().map(|its| format!("/users/dana/{its}")).collect();
        let order = paths(order);
        Sidebar { join, order, hidden: paths(hidden), ..Files::default().sidebar }
    }

    #[test]
    fn the_folders_stand_as_the_person_put_them_and_then_as_every_home_has_them() {
        let all = |order: &[&str], hidden: &[&str]| listed(&sidebar(true, order, hidden));
        let show = |names: [&str; 5]| names.map(|name| (name.to_owned(), true)).to_vec();
        assert_eq!(all(&[], &[]), show(["documents", "music", "applications", "notes", "work"]));
        let moved = all(&["work", "music", "gone"], &["music"]);
        let mut expected = show(["work", "music", "documents", "applications", "notes"]);
        expected[1].1 = false;
        assert_eq!(moved, expected, "one that is hidden keeps its place");
    }

    #[test]
    fn a_new_folder_waits_for_the_person_where_it_does_not_join() {
        let shown = |order: &[&str]| {
            let all = listed(&sidebar(false, order, &[]));
            all.into_iter().filter_map(|(name, shows)| shows.then_some(name)).collect::<Vec<_>>()
        };
        assert_eq!(shown(&[]), ["documents", "music", "applications"]);
        assert_eq!(shown(&["work"]), ["work", "documents", "music", "applications"]);
    }
}
