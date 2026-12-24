// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the person changed of lists that the system has: the places of the
//! Super menu, and the lines of the menus. Only the changes are kept, so
//! that a place or a line that a later version brings still shows, where
//! it belongs.

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

use super::{PATH_MOST, names_a_launcher};
use crate::Reading;

/// How many places the person adds, orders or hides at the most: far more
/// than the menu is high.
pub const PLACES_MOST: usize = 64;

/// How many menus have lines that were taken out, and how many lines one
/// has of them, at the most: more than there are.
const MENUS_MOST: usize = 32;
const LINES_MOST: usize = 128;

/// How many bytes the word for a menu, a line or a place has at the most.
const WORD_MOST: usize = 128;

/// The places that the system has in the Super menu, in their order, each
/// with whether it shows as built. The desktop draws them and Settings
/// lists them, each with [`Places::all`]. All before `computer` are folders
/// of the person's home, or the home itself.
pub const SYSTEM_PLACES: [(&str, bool); 9] = [
    ("home", true),
    ("documents", true),
    ("pictures", true),
    ("music", true),
    ("downloads", true),
    ("computer", true),
    ("settings", true),
    ("help", true),
    ("run", false),
];

/// The last of the system's folders, which those that a person adds follow.
const LAST_FOLDER: &str = "downloads";

/// Whether `text` is a word that names a menu, a line of one or a place of
/// the system's. A task's line has its task's ID after a colon.
fn is_word(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= WORD_MOST
        && text.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"-_.:/@".contains(&byte))
        && !text.starts_with('/')
}

/// Whether `text` names a place: a word for one of the system's, or the
/// whole path of a folder.
fn is_place(text: &str) -> bool {
    let folder =
        text.starts_with('/') && text.len() <= PATH_MOST && !text.chars().any(char::is_control);
    folder || is_word(text)
}

/// `super_menu.places`: what the person changed of the places on the left
/// of the Super menu. A place is a word of the system's, such as
/// `settings`, or a folder's whole path.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Places {
    /// The places in the order the person gave them. One that is not here
    /// stands where the system has it, after the one before it there.
    pub order: Vec<String>,
    /// The places that do not show and would.
    pub hidden: Vec<String>,
    /// The places that show and would not: folders, and what is off as
    /// built.
    pub added: Vec<String>,
}

impl Places {
    /// The three lists, each with its key.
    fn lists(&self) -> [(&'static str, &Vec<String>); 3] {
        [("order", &self.order), ("hidden", &self.hidden), ("added", &self.added)]
    }

    /// As the file has it: a list that is empty is left out.
    #[must_use]
    pub fn value(&self) -> Value {
        let lists = self.lists().into_iter().filter(|(_, list)| !list.is_empty());
        lists.map(|(key, list)| (key.to_owned(), json!(list))).collect::<Map<_, _>>().into()
    }

    /// The places that show, in their order, of `system`, those that the
    /// system has, each with whether it shows as built.
    #[must_use]
    pub fn shown(&self, system: &[(&str, bool)]) -> Vec<String> {
        let all = self.all(system).into_iter();
        all.filter_map(|(place, shown)| shown.then_some(place)).collect()
    }

    /// Every place in its order, each with whether it shows: those of
    /// `system`, as [`Places::shown`] takes them, and the folders that the
    /// person added.
    #[must_use]
    pub fn all(&self, system: &[(&str, bool)]) -> Vec<(String, bool)> {
        let has = |list: &[String], place: &str| list.iter().any(|its| its == place);
        let shows = |place: &str, built: bool| {
            if has(&self.hidden, place) { false } else { built || has(&self.added, place) }
        };
        let is_systems = |place: &str| system.iter().any(|(its, _)| *its == place);
        let mut all: Vec<(String, bool)> = Vec::new();
        for place in &self.order {
            let built = system.iter().find(|(its, _)| its == place).map(|(_, built)| *built);
            let theirs = place.starts_with('/') && has(&self.added, place);
            if (built.is_some() || theirs) && !all.iter().any(|(its, _)| its == place) {
                all.push((place.clone(), shows(place, built.unwrap_or(true))));
            }
        }
        // One of the system's that the person's order does not have stands
        // after the one that is before it there.
        let mut after = 0;
        for &(place, built) in system {
            after = match all.iter().position(|(its, _)| its == place) {
                Some(at) => at + 1,
                None => {
                    all.insert(after, (place.to_owned(), shows(place, built)));
                    after + 1
                }
            };
        }
        // A folder that was added and never moved follows the system's
        // folders and those that follow them already.
        let last = all.iter().position(|(its, _)| its == LAST_FOLDER);
        let mut after = last.map_or(all.len(), |last| {
            let next = &all[last + 1..];
            last + 1 + next.iter().take_while(|(its, _)| its.starts_with('/')).count()
        });
        for place in self.added.iter().filter(|place| place.starts_with('/')) {
            if !is_systems(place) && !all.iter().any(|(its, _)| its == place) {
                all.insert(after, (place.clone(), shows(place, true)));
                after += 1;
            }
        }
        all
    }

    /// Has `place` show or not. `built` says whether it does as built,
    /// which a folder never does.
    pub fn show(&mut self, place: &str, built: bool, shown: bool) {
        self.hidden.retain(|its| its != place);
        if built {
            self.added.retain(|its| its != place);
            if !shown {
                self.hidden.push(place.to_owned());
            }
            return;
        }
        let there = self.added.iter().any(|its| its == place);
        // A folder stays among those that were added, so that it can be
        // turned on again where it was.
        let folder = place.starts_with('/');
        match (shown, there) {
            (true, false) => self.added.push(place.to_owned()),
            (false, true) if folder => self.hidden.push(place.to_owned()),
            (false, true) => self.added.retain(|its| its != place),
            _ => {}
        }
    }

    /// Takes the folder `place` out altogether.
    pub fn remove(&mut self, place: &str) {
        for list in [&mut self.order, &mut self.hidden, &mut self.added] {
            list.retain(|its| its != place);
        }
    }
}

/// `menus.hidden`: for each menu, by its word, the lines that the person
/// took out, by theirs.
pub type Hidden = BTreeMap<String, Vec<String>>;

impl Reading<'_> {
    /// `value`, which is to be a list of at most `most` words that `right`
    /// takes; `what` says what one of them is.
    fn words_of(
        &mut self,
        key: &str,
        value: &Value,
        (most, what): (usize, &str),
        right: impl Fn(&str) -> bool,
    ) -> Option<Vec<String>> {
        let Some(list) = value.as_array() else {
            self.complain(key, format_args!("is {value}, not a list"));
            return None;
        };
        let mut words: Vec<String> = Vec::new();
        for entry in list {
            let Some(word) = entry.as_str().filter(|word| right(word)) else {
                self.complain(key, format_args!("has {entry}, not {what}"));
                continue;
            };
            if words.iter().any(|its| its == word) {
                continue;
            }
            if words.len() == most {
                self.complain(key, format_args!("has more than {most} entries"));
                break;
            }
            words.push(word.to_owned());
        }
        Some(words)
    }

    /// `value`, which is to be the places of the Super menu. A list that it
    /// does not have is empty.
    pub(super) fn places(&mut self, key: &str, value: &Value) -> Option<Places> {
        const PLACE: (usize, &str) =
            (PLACES_MOST, "a place such as \"settings\" or a folder's whole path");
        let mut places = Places::default();
        for (within, value) in self.object(key, value)? {
            let key = format!("{key}.{within}");
            let list = match within.as_str() {
                "order" => &mut places.order,
                "hidden" => &mut places.hidden,
                "added" => &mut places.added,
                _ => {
                    self.complain(&key, "is not a setting the desktop knows");
                    continue;
                }
            };
            if let Some(words) = self.words_of(&key, value, PLACE, is_place) {
                *list = words;
            }
        }
        Some(places)
    }

    /// `value`, which is to be the lines taken out of each menu.
    pub(super) fn hidden_lines(&mut self, key: &str, value: &Value) -> Option<Hidden> {
        const LINE: (usize, &str) = (LINES_MOST, "a line's word such as \"details\"");
        let mut hidden = Hidden::new();
        for (menu, value) in self.object(key, value)? {
            if !is_word(menu) {
                self.complain(key, "has an entry whose key cannot be a menu's");
                continue;
            }
            if hidden.len() == MENUS_MOST {
                self.complain(key, format_args!("has more than {MENUS_MOST} menus"));
                break;
            }
            if let Some(lines) = self.words_of(&format!("{key}.{menu}"), value, LINE, is_word) {
                hidden.insert(menu.clone(), lines);
            }
        }
        Some(hidden)
    }

    /// `value`, which is to be a list of at most `most` launchers' IDs.
    pub(super) fn launchers(
        &mut self,
        key: &str,
        value: &Value,
        most: usize,
    ) -> Option<Vec<String>> {
        const LAUNCHER: &str = "a launcher such as \"org.dukovo.mosaic/main\" or \"terminal\"";
        self.words_of(key, value, (most, LAUNCHER), names_a_launcher)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A system with no folder.
    const SYSTEM: [(&str, bool); 3] = [("settings", true), ("help", true), ("run", false)];

    fn list(words: &[&str]) -> Vec<String> {
        words.iter().map(|&word| word.to_owned()).collect()
    }

    #[test]
    fn with_nothing_changed_the_places_are_the_system_s() {
        assert_eq!(Places::default().shown(&SYSTEM), ["settings", "help"]);
        let all = Places::default().all(&SYSTEM);
        assert_eq!(all[2], ("run".to_owned(), false));
    }

    #[test]
    fn a_place_that_a_later_version_brings_stands_where_the_system_has_it() {
        let order = list(&["help", "/data", "settings"]);
        let places = Places { order, added: list(&["/data"]), ..Places::default() };
        assert_eq!(places.shown(&SYSTEM), ["help", "/data", "settings"]);
        let later = [("home", true), ("settings", true), ("disks", true), ("help", true)];
        assert_eq!(places.shown(&later), ["home", "help", "/data", "settings", "disks"]);
    }

    #[test]
    fn a_place_goes_and_comes_back_to_where_it_was() {
        let mut places = Places::default();
        places.show("settings", true, false);
        places.show("run", false, true);
        places.show("/data", false, true);
        assert_eq!(places.shown(&SYSTEM), ["help", "run", "/data"]);
        places.show("/data", false, false);
        assert_eq!(places.all(&SYSTEM).last(), Some(&("/data".to_owned(), false)));
        places.show("settings", true, true);
        places.show("run", false, false);
        places.show("/data", false, true);
        assert_eq!(places.shown(&SYSTEM), ["settings", "help", "/data"]);
        places.remove("/data");
        assert_eq!(places, Places::default());
        assert_eq!(places.value(), json!({}));
    }

    #[test]
    fn a_folder_in_the_order_that_was_not_added_is_none() {
        let places = Places { order: list(&["/data", "gone", "help"]), ..Places::default() };
        assert_eq!(places.shown(&SYSTEM), ["settings", "help"]);
    }

    #[test]
    fn folders_that_are_added_follow_the_system_s_folders_one_after_the_other() {
        let shown = |places: &Places| places.shown(&SYSTEM_PLACES).join(" ");
        let mut places = Places { added: list(&["/a", "/b"]), ..Places::default() };
        assert_eq!(
            shown(&places),
            "home documents pictures music downloads /a /b computer settings help"
        );
        places.show("downloads", true, false);
        assert_eq!(shown(&places), "home documents pictures music /a /b computer settings help");
        // One that has its place keeps it, and the next goes behind it.
        places.order = list(&["home", "downloads", "/b", "computer", "documents"]);
        assert_eq!(shown(&places), "home /b /a computer settings help documents pictures music");
    }
}
