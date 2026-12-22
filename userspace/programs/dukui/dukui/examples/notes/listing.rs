// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The notes one window lists, as appendix A.1 and section 13.6 keep them:
//! the window's search and order, and a `Sorted` of the notes that match,
//! in that order, with the day each falls under.
//!
//! The window asks `NoteList` to place every note again when its search or
//! order changes, and only the notes a command touched otherwise, so typing
//! in one note's title costs each window one note's place, however many
//! notes there are. The budget test counts those places with [`placed`].

use std::collections::HashMap;
use std::sync::Arc;

use dukui::text::contains;
use dukui::{Component, Cx, Keys, Rebuilding, Sorted};

use crate::library::Library;
use crate::order::{NoteOrder, NoteSection, NoteSortKey};
use crate::store::{Note, NoteId};

#[cfg(all(test, feature = "testing"))]
thread_local! {
    /// How many notes `place` has placed on this thread.
    static PLACED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many notes the list has placed on this thread since it started: the
/// count the budget test reads, since a placement is what a change costs.
#[cfg(all(test, feature = "testing"))]
pub fn placed() -> usize {
    PLACED.with(std::cell::Cell::get)
}

// ANCHOR: list
/// The notes of one window's list: which match its search, in its order.
pub struct NoteList {
    search: String,
    order: NoteOrder,
    visible: Sorted<NoteId, NoteSortKey, NoteSection>,
}

impl NoteList {
    /// An empty list in the newest-first order with no search, which
    /// [`NoteList::place_all`] fills.
    pub fn new() -> NoteList {
        NoteList {
            search: String::new(),
            order: NoteOrder::default(),
            visible: Sorted::with_sections(NoteSortKey::section),
        }
    }

    /// The notes that match, in order, as the window's list reads them.
    pub fn keys(&self) -> Keys<NoteId> {
        self.visible.keys()
    }

    /// Each day's or group's section with how many notes it holds, in order.
    pub fn sections(&self) -> &[(NoteSection, usize)] {
        self.visible.sections()
    }

    /// The text a note must hold to be listed; none when it is empty.
    pub fn search(&self) -> &str {
        &self.search
    }

    /// How many notes match.
    #[cfg(all(test, feature = "testing"))]
    pub fn len(&self) -> usize {
        self.visible.len()
    }

    /// Sets the search the next placing matches notes against. The list
    /// keeps its notes until they are placed again.
    pub fn set_search(&mut self, search: String) {
        self.search = search;
    }

    /// Sets the order the next placing sorts by. The list keeps its order
    /// until the notes are placed again.
    pub fn set_order(&mut self, order: NoteOrder) {
        self.order = order;
    }

    /// The order the notes were last placed in, or will be.
    pub fn order(&self) -> NoteOrder {
        self.order
    }

    /// Places every note at once, for a window's first list and for the
    /// notes read from disk: the list is whole as soon as this returns.
    pub fn place_all(&mut self, library: &Library) {
        let (search, order) = (&self.search, self.order);
        let notes = &library.notes;
        self.visible.rebuild(notes.keys(), |id| place(notes, *id, search, order));
    }

    /// Places every note again on the CPU pool, for a new search or a new
    /// order. The list keeps showing the old order until the new one lands,
    /// which shows the window again.
    pub fn place_all_later<'a, T: Component>(
        &mut self,
        cx: &'a mut Cx<T>,
        library: &Library,
    ) -> Rebuilding<'a, T, NoteId> {
        let notes = Arc::clone(&library.notes);
        let (search, order) = (self.search.clone(), self.order);
        let keys: Vec<NoteId> = notes.keys().copied().collect();
        self.visible.rebuild_later(cx, keys, move |id| place(&notes, *id, &search, order))
    }

    /// Places again only `keys`, the notes a command made, changed or
    /// deleted, each in O(log n).
    pub fn place(&mut self, library: &Library, keys: &Keys<NoteId>) {
        let (search, order) = (&self.search, self.order);
        let notes = &library.notes;
        self.visible.update(keys.iter(), |id| place(notes, *id, search, order));
    }
}

// ANCHOR_END: list

/// Where a note goes in a list, or `None` when it is gone or does not match
/// `search`. A note's text is read only while there is a search.
fn place(
    notes: &HashMap<NoteId, Note>,
    id: NoteId,
    search: &str,
    order: NoteOrder,
) -> Option<NoteSortKey> {
    #[cfg(all(test, feature = "testing"))]
    PLACED.with(|placed| placed.set(placed.get() + 1));
    let note = notes.get(&id)?;
    let matches = contains(&note.title, search) || contains(&note.text, search);
    matches.then(|| order.sort_key(note))
}

#[cfg(all(test, feature = "testing"))]
mod tests {
    use dukui::testing;

    use super::*;
    use crate::library::NoteCommand;
    use crate::tests::{delete, loaded_library, sample_notes};

    /// A list that places every note of `library` at once.
    fn whole(library: &Library) -> NoteList {
        let mut list = NoteList::new();
        list.place_all(library);
        list
    }

    fn titles(list: &NoteList, library: &Library) -> Vec<String> {
        list.keys().iter().map(|id| library.notes[id].title.clone()).collect()
    }

    #[test]
    fn placing_the_notes_a_command_touched_gives_the_list_placing_every_note_gives() {
        let mut library = loaded_library(sample_notes());
        let mut list = whole(&library);
        let commands = [
            NoteCommand::SetPinned { note: NoteId(3), pinned: true },
            NoteCommand::SetTitle { note: NoteId(1), title: "Zebra".into() },
            delete(NoteId(2)),
            NoteCommand::New,
        ];
        for command in commands {
            let touched = testing::run(&mut library, command).touched::<NoteId>();
            list.place(&library, &Keys::from(touched));
            let fresh = whole(&library);
            assert_eq!(list.keys().to_vec(), fresh.keys().to_vec());
            assert_eq!(list.sections(), fresh.sections());
        }
        assert_eq!(list.len(), 3);
    }

    #[test]
    fn placing_one_note_places_one_note() {
        let mut library = loaded_library(sample_notes());
        let mut list = whole(&library);
        let touched = testing::run(&mut library, delete(NoteId(2))).touched::<NoteId>();
        let before = placed();
        list.place(&library, &Keys::from(touched));
        assert_eq!(placed() - before, 1);
    }

    #[test]
    fn a_search_lists_the_notes_whose_title_or_text_holds_it_in_any_case() {
        let mut library = loaded_library(sample_notes());
        let said = NoteCommand::SetText { note: NoteId(2), text: "Visit the Market".into() };
        testing::run(&mut library, said);
        let mut list = NoteList::new();
        list.set_search("MARKET".to_owned());
        list.place_all(&library);
        assert_eq!(titles(&list, &library), ["Plans"]);
        list.set_search("groc".to_owned());
        list.place_all(&library);
        assert_eq!(titles(&list, &library), ["Groceries"]);
    }

    #[test]
    fn a_note_whose_text_stops_matching_leaves_the_list() {
        let mut library = loaded_library(sample_notes());
        let said = NoteCommand::SetText { note: NoteId(2), text: "market".into() };
        testing::run(&mut library, said);
        let mut list = NoteList::new();
        list.set_search("market".to_owned());
        list.place_all(&library);
        assert_eq!(list.len(), 1);
        let cleared = NoteCommand::SetText { note: NoteId(2), text: String::new() };
        let touched = testing::run(&mut library, cleared).touched::<NoteId>();
        list.place(&library, &Keys::from(touched));
        assert_eq!(list.len(), 0);
    }

    #[test]
    fn a_new_order_takes_effect_when_the_notes_are_placed_again() {
        let mut notes = sample_notes();
        notes[0].title = "Recipes".to_owned();
        notes[2].title = "Groceries".to_owned();
        let library = loaded_library(notes);
        let mut list = whole(&library);
        assert_eq!(titles(&list, &library), ["Recipes", "Plans", "Groceries"]);
        list.set_order(NoteOrder::Title);
        assert_eq!(titles(&list, &library), ["Recipes", "Plans", "Groceries"]);
        list.place_all(&library);
        assert_eq!(titles(&list, &library), ["Groceries", "Plans", "Recipes"]);
        assert_eq!(list.sections(), [(NoteSection::Rest, 3)]);
    }
}
