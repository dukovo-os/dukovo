// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The windows of a file, in the order of the first page that each shows.
//!
//! A program may map one file in tens of thousands of small pieces, and
//! every run of its pages that goes to the disk walks the windows that show
//! some of it. So the windows are kept in groups of at most [`GROUP`], each
//! of which knows how far into the file one of its windows reaches: a walk
//! passes over the groups that end before its pages, and ends at the first
//! window that starts after them.

use core::ops::Range;

use radix_block::mem::{self, KArc, KVec, NoMemory};

use super::Window;

/// The most windows a group holds.
pub(crate) const GROUP: usize = 64;

/// Where a window is in its file's list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Place {
    /// The first page it shows, which stays.
    first: u64,
    /// Its number, which no other window of the file ever has.
    number: u64,
}

struct Entry {
    place: Place,
    /// The page after the last that it shows.
    end: u64,
    window: KArc<dyn Window>,
}

/// Windows that follow one another.
struct Group {
    /// The page after the last that one of them shows.
    end: u64,
    /// In the order of their places, and at least one.
    entries: KVec<Entry>,
}

impl Group {
    /// What its `end` has to be.
    fn reach(&self) -> u64 {
        self.entries.iter().map(|entry| entry.end).max().unwrap_or(0)
    }
}

/// The windows that show a file.
pub(crate) struct List {
    /// The number of the next window.
    next: u64,
    groups: KVec<Group>,
}

impl List {
    pub(crate) fn new() -> List {
        List { next: 0, groups: mem::vec() }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.groups.is_empty()
    }

    /// The group that holds the window at `place`, or would, and where in
    /// it the window is or would go.
    fn find(&self, place: Place) -> (usize, Result<usize, usize>) {
        let starts = |group: &Group| group.entries.first().is_some_and(|e| e.place <= place);
        let group = self.groups.partition_point(starts).saturating_sub(1);
        let at = self.groups.get(group).map_or(Err(0), |group| {
            group.entries.binary_search_by_key(&place, |entry| entry.place)
        });
        (group, at)
    }

    /// Adds `window`, which shows `pages`.
    pub(crate) fn add(
        &mut self,
        window: KArc<dyn Window>,
        pages: Range<u64>,
    ) -> Result<Place, NoMemory> {
        let place = Place { first: pages.start, number: self.next };
        let entry = Entry { place, end: pages.end, window };
        let (mut group, at) = self.find(place);
        let mut at = at.unwrap_or_else(|at| at);
        match self.groups.get(group) {
            None => {
                let mut entries = mem::vec();
                mem::push(&mut entries, entry)?;
                mem::push(&mut self.groups, Group { end: pages.end, entries })?;
            }
            Some(found) => {
                if found.entries.len() == GROUP {
                    self.split(group)?;
                    if at > GROUP / 2 {
                        (group, at) = (group + 1, at - GROUP / 2);
                    }
                }
                let group = &mut self.groups[group];
                mem::insert(&mut group.entries, at, entry)?;
                group.end = group.end.max(pages.end);
            }
        }
        self.next += 1;
        Ok(place)
    }

    /// Gives the second half of the full group at `at` a group of its own,
    /// after it.
    fn split(&mut self, at: usize) -> Result<(), NoMemory> {
        let entries = mem::vec_with_capacity(GROUP)?;
        mem::insert(&mut self.groups, at + 1, Group { end: 0, entries })?;
        let (before, after) = self.groups.split_at_mut(at + 1);
        let (lower, upper) = (&mut before[at], &mut after[0]);
        while lower.entries.len() > GROUP / 2
            && let Some(entry) = lower.entries.pop()
        {
            // It has the capacity for all of a group.
            let _ = upper.entries.push_within_capacity(entry);
        }
        upper.entries.reverse();
        lower.end = lower.reach();
        upper.end = upper.reach();
        Ok(())
    }

    /// Takes the window at `place` out, if it is there.
    pub(crate) fn remove(&mut self, place: Place) -> Option<KArc<dyn Window>> {
        let (at, Ok(entry)) = self.find(place) else { return None };
        let group = &mut self.groups[at];
        let gone = group.entries.remove(entry);
        if group.entries.is_empty() {
            self.groups.remove(at);
        } else if gone.end == group.end {
            group.end = group.reach();
        }
        Some(gone.window)
    }

    /// Has the window at `place` show the file as far as page `end`, if it
    /// does not show more already.
    pub(crate) fn grow(&mut self, place: Place, end: u64) {
        if let (at, Ok(entry)) = self.find(place) {
            let group = &mut self.groups[at];
            let entry = &mut group.entries[entry];
            entry.end = entry.end.max(end);
            group.end = group.end.max(end);
        }
    }

    /// Calls `each` with every window that shows some of `pages`, and with
    /// the pages that it shows.
    pub(crate) fn walk(&self, pages: &Range<u64>, mut each: impl FnMut(&dyn Window, Range<u64>)) {
        for group in self.groups.iter().filter(|group| group.end > pages.start) {
            for Entry { place, end, window } in &group.entries {
                if place.first >= pages.end {
                    return;
                }
                let both = place.first.max(pages.start)..pages.end.min(*end);
                if !both.is_empty() {
                    each(&**window, both);
                }
            }
        }
    }

    /// Checks what the list says of itself.
    #[cfg(test)]
    pub(crate) fn check(&self) {
        let places: std::vec::Vec<_> =
            self.groups.iter().flat_map(|group| &group.entries).map(|entry| entry.place).collect();
        assert!(places.is_sorted_by(|a, b| a < b), "out of order");
        for group in &self.groups {
            assert!((1..=GROUP).contains(&group.entries.len()), "a group's size");
            assert_eq!(group.end, group.reach());
        }
    }
}
