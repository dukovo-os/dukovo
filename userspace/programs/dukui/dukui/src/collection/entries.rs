// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A list's entries from top to bottom (sections 13.1 and 13.4): its
//! items, and in a list with sections each section's header before its
//! items, which a folded section does not show.
//!
//! Sections cost one entry each: their counts, and the heights of the
//! folded sections' items, are summed once when they change, and a section
//! is found by a binary search, so a million items in a thousand sections
//! place as fast as without them, however many are folded. Items and
//! headers each keep their own [`Heights`], by the item's index and the
//! section's, so folding a section moves no measurement.

use std::ops::Range;

use super::heights::Heights;

/// One entry of a list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Entry {
    /// The header of section `n`.
    Header(usize),
    /// The item at index `n` of the list's items.
    Item(usize),
}

/// A list's entries and where each sits.
#[derive(Clone, Debug)]
pub(crate) struct Entries {
    /// The room above the first entry and below the last, which scrolls
    /// with them.
    pad: f64,
    items: Heights,
    /// The sections, if the list has them.
    sections: Option<Sections>,
}

/// A list's sections.
#[derive(Clone, Debug)]
struct Sections {
    headers: Heights,
    /// The index of each section's first item, then the number of items.
    starts: Vec<usize>,
    folded: Vec<bool>,
    /// The entries before each section's header, then every entry.
    before: Vec<usize>,
    /// The height of the items of the folded sections before each
    /// section, then of every folded section's items. Only the items that
    /// show are measured, so it changes only with the folds, the items and
    /// the estimate.
    hidden: Vec<f64>,
}

impl Entries {
    /// `count` items in no sections, each taken to be `estimate` tall.
    pub(crate) fn new(count: usize, estimate: f64) -> Entries {
        Entries { pad: 0.0, items: Heights::new(count, estimate), sections: None }
    }

    /// The items fall into sections of `counts` items each, first to last,
    /// the sections `folded` names folded, their headers taken to be
    /// `estimate` tall. Counts that do not add up to the items are cut,
    /// or the last section takes the rest; with no sections at all, the
    /// items show with no header. The headers measured keep their heights
    /// when sections come or go at the end, so a section added moves
    /// nothing above it.
    pub(crate) fn set_sections(&mut self, counts: &[usize], folded: &[bool], estimate: f64) {
        if counts.is_empty() {
            self.sections = None;
            return;
        }
        let total = self.items.len();
        let mut starts = Vec::with_capacity(counts.len() + 1);
        let mut start = 0;
        for count in counts {
            starts.push(start.min(total));
            start = start.saturating_add(*count);
        }
        starts.push(total);
        let headers = match self.sections.take() {
            Some(mut sections) => {
                sections.headers.resize(counts.len());
                sections.headers
            }
            None => Heights::new(counts.len(), estimate),
        };
        let mut sections = Sections {
            headers,
            starts,
            folded: folded.to_vec(),
            before: Vec::new(),
            hidden: Vec::new(),
        };
        sections.folded.resize(counts.len(), false);
        self.sections = Some(sections);
        self.count();
    }

    /// The list has no sections.
    pub(crate) fn clear_sections(&mut self) {
        self.sections = None;
    }

    /// `count` items in place of these, taken to be the estimate tall
    /// until they are measured; the sections stay until set again.
    pub(crate) fn reset(&mut self, count: usize) {
        self.items.reset(count);
        self.count();
    }

    /// `count` items in place of these, of which only the positions in
    /// `places` hold items the list did not hold before: they are taken to
    /// be the estimate tall until they are measured. The rest keep the
    /// heights their positions had, which are right for the rows an insert
    /// or a removal did not move and close for those it moved by one place,
    /// and are measured again when they show. A change that reaches more
    /// than a fourth of the items forgets them all, as forgetting one by one
    /// then costs more than measuring again.
    pub(crate) fn reset_places(&mut self, count: usize, places: &[Range<usize>]) {
        let changed: usize = places.iter().map(ExactSizeIterator::len).sum();
        if changed.saturating_mul(4) > count {
            self.items.reset(count);
        } else {
            self.items.resize(count);
            for range in places {
                self.items.forget(range.clone());
            }
        }
        self.count();
    }

    /// Every entry: each section's header, and the items of each section
    /// not folded.
    pub(crate) fn len(&self) -> usize {
        match &self.sections {
            Some(sections) => sections.before.last().copied().unwrap_or(0),
            None => self.items.len(),
        }
    }

    pub(crate) fn items(&self) -> usize {
        self.items.len()
    }

    /// How many sections there are.
    pub(crate) fn sections(&self) -> usize {
        self.sections.as_ref().map_or(0, |sections| sections.folded.len())
    }

    /// The height an item not measured yet is taken to have.
    pub(crate) fn estimate(&self) -> f64 {
        self.items.estimate()
    }

    /// Whether every item is as tall as the estimate.
    pub(crate) fn uniform(&self) -> bool {
        self.items.uniform()
    }

    /// Every item not measured yet is taken to be `estimate` tall, as the
    /// first one measured was; and each header `header`, if given.
    pub(crate) fn set_estimates(&mut self, estimate: f64, header: Option<f64>) {
        self.items.set_estimate(estimate);
        if let (Some(sections), Some(header)) = (&mut self.sections, header) {
            sections.headers.set_estimate(header);
        }
        self.count();
    }

    /// The entry at index `entry`.
    pub(crate) fn entry(&self, entry: usize) -> Entry {
        let Some(sections) = &self.sections else { return Entry::Item(entry) };
        let section = sections.before.partition_point(|before| *before <= entry).saturating_sub(1);
        let into = entry - sections.before[section];
        if into == 0 {
            Entry::Header(section)
        } else {
            Entry::Item(sections.starts[section] + into - 1)
        }
    }

    /// The index of `entry`, if it shows: an item of a folded section
    /// does not.
    pub(crate) fn index_of(&self, entry: Entry) -> Option<usize> {
        let Some(sections) = &self.sections else {
            return match entry {
                Entry::Item(item) if item < self.items.len() => Some(item),
                Entry::Item(_) | Entry::Header(_) => None,
            };
        };
        match entry {
            Entry::Header(section) => sections.before.get(section).copied(),
            Entry::Item(item) => {
                if item >= self.items.len() {
                    return None;
                }
                let section = sections.of_item(item);
                if sections.folded[section] {
                    return None;
                }
                Some(sections.before[section] + 1 + item - sections.starts[section])
            }
        }
    }

    /// The section that the item `item` is in, in a list with sections.
    pub(crate) fn section_of(&self, item: usize) -> Option<usize> {
        self.sections.as_ref().map(|sections| sections.of_item(item))
    }

    /// The items of section `section`.
    pub(crate) fn section_items(&self, section: usize) -> Range<usize> {
        match &self.sections {
            Some(sections) if section + 1 < sections.starts.len() => {
                sections.starts[section]..sections.starts[section + 1]
            }
            _ => 0..self.items.len(),
        }
    }

    /// Whether section `section` is folded.
    pub(crate) fn folded(&self, section: usize) -> bool {
        self.sections.as_ref().is_some_and(|sections| sections.folded.get(section) == Some(&true))
    }

    /// Folds or unfolds section `section`.
    pub(crate) fn fold(&mut self, section: usize, folded: bool) {
        let Some(sections) = &mut self.sections else { return };
        if let Some(was) = sections.folded.get_mut(section)
            && *was != folded
        {
            *was = folded;
            self.count();
        }
    }

    /// Leaves `pad` above the first entry and below the last.
    pub(crate) fn set_pad(&mut self, pad: f64) {
        self.pad = pad;
    }

    /// The top of entry `entry`, or the bottom of the last for `len()`.
    pub(crate) fn top(&self, entry: usize) -> f64 {
        self.pad + self.run(entry)
    }

    /// The height of the entries before `entry` together.
    fn run(&self, entry: usize) -> f64 {
        let Some(sections) = &self.sections else { return self.items.top(entry) };
        if entry >= self.len() {
            return self.section_top(sections, sections.folded.len());
        }
        let section = sections.before.partition_point(|before| *before <= entry) - 1;
        let into = entry - sections.before[section];
        let top = self.section_top(sections, section);
        if into == 0 {
            return top;
        }
        let first = sections.starts[section];
        top + sections.headers.height(section) + self.items.top(first + into - 1)
            - self.items.top(first)
    }

    /// The top of the header after entry `entry`'s section, where the
    /// section ends; none for the last section, or without sections.
    pub(crate) fn next_header_top(&self, entry: usize) -> Option<f64> {
        let sections = self.sections.as_ref()?;
        let section = sections.before.partition_point(|before| *before <= entry).checked_sub(1)?;
        (section + 1 < sections.folded.len())
            .then(|| self.pad + self.section_top(sections, section + 1))
    }

    /// The height of entry `entry`.
    pub(crate) fn height(&self, entry: usize) -> f64 {
        match self.entry(entry) {
            Entry::Header(section) => {
                self.sections.as_ref().map_or(0.0, |sections| sections.headers.height(section))
            }
            Entry::Item(item) => self.items.height(item),
        }
    }

    /// The height of every entry together, and the room around them.
    pub(crate) fn total(&self) -> f64 {
        2.0 * self.pad + self.run(self.len())
    }

    /// Where the last entry ends.
    pub(crate) fn bottom(&self) -> f64 {
        self.pad + self.run(self.len())
    }

    /// The entry that `y` falls in: the first above the entries, the last
    /// below them.
    pub(crate) fn at(&self, y: f64) -> usize {
        let y = y - self.pad;
        let Some(sections) = &self.sections else { return self.items.at(y) };
        let count = sections.folded.len();
        if count == 0 {
            return 0;
        }
        // The last section whose header's top is at or above `y`.
        let (mut low, mut high) = (0, count);
        while high - low > 1 {
            let middle = (low + high) / 2;
            if self.section_top(sections, middle) <= y {
                low = middle;
            } else {
                high = middle;
            }
        }
        let section = low;
        let header = sections.before[section];
        let below_header = self.section_top(sections, section) + sections.headers.height(section);
        let items = sections.starts[section]..sections.starts[section + 1];
        if y < below_header || sections.folded[section] || items.is_empty() {
            return header;
        }
        let within = self.items.top(items.start) + (y - below_header);
        let item = self.items.at(within).clamp(items.start, items.end - 1);
        header + 1 + item - items.start
    }

    /// Entry `entry` measured `height` tall. Returns how much taller it is
    /// than it was taken to be.
    pub(crate) fn measure(&mut self, entry: usize, height: f64) -> f64 {
        match self.entry(entry) {
            Entry::Header(section) => {
                self.sections.as_mut().map_or(0.0, |s| s.headers.measure(section, height))
            }
            Entry::Item(item) => self.items.measure(item, height),
        }
    }

    /// The top of section `section`'s header, or the bottom of the last
    /// section for the number of sections: the headers and the items of
    /// unfolded sections above it, in O(log n).
    fn section_top(&self, sections: &Sections, section: usize) -> f64 {
        let first = sections.starts[section.min(sections.folded.len())];
        sections.headers.top(section) + self.items.top(first) - sections.hidden[section]
    }

    /// Counts the entries before each section again, and sums the heights
    /// of the folded sections' items.
    fn count(&mut self) {
        let Some(sections) = &mut self.sections else { return };
        sections.before.clear();
        sections.hidden.clear();
        let (mut before, mut hidden) = (0, 0.0);
        for (section, folded) in sections.folded.iter().enumerate() {
            sections.before.push(before);
            sections.hidden.push(hidden);
            let items = sections.starts[section]..sections.starts[section + 1];
            if *folded {
                hidden += self.items.top(items.end) - self.items.top(items.start);
                before += 1;
            } else {
                before += 1 + items.len();
            }
        }
        sections.before.push(before);
        sections.hidden.push(hidden);
    }
}

impl Sections {
    /// The section the item `item` is in.
    fn of_item(&self, item: usize) -> usize {
        let sections = self.folded.len();
        // The last section starting at or before the item; empty sections
        // before it start there too, and hold none of it.
        self.starts[..sections].partition_point(|start| *start <= item).saturating_sub(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Three sections of 3, 0 and 4 items, items 10 tall and headers 30.
    fn sectioned() -> Entries {
        let mut entries = Entries::new(7, 10.0);
        entries.set_sections(&[3, 0, 4], &[false, false, false], 30.0);
        entries
    }

    #[test]
    fn a_list_without_sections_is_its_items() {
        let entries = Entries::new(5, 12.0);
        assert_eq!((entries.len(), entries.total()), (5, 60.0));
        assert_eq!(entries.entry(3), Entry::Item(3));
        assert_eq!(entries.index_of(Entry::Item(3)), Some(3));
        assert_eq!(entries.index_of(Entry::Header(0)), None);
        assert_eq!(entries.at(25.0), 2);
    }

    #[test]
    fn each_section_s_header_comes_before_its_items_and_an_empty_section_shows_its_header() {
        let entries = sectioned();
        assert_eq!(entries.len(), 10);
        let shown: Vec<Entry> = (0..10).map(|entry| entries.entry(entry)).collect();
        use Entry::{Header, Item};
        assert_eq!(
            shown,
            [
                Header(0),
                Item(0),
                Item(1),
                Item(2),
                Header(1),
                Header(2),
                Item(3),
                Item(4),
                Item(5),
                Item(6)
            ]
        );
        for (entry, at) in shown.iter().zip(0..) {
            assert_eq!(entries.index_of(*entry), Some(at));
        }
        assert_eq!((entries.section_of(2), entries.section_of(3)), (Some(0), Some(2)));
        assert_eq!(entries.section_items(2), 3..7);
    }

    #[test]
    fn a_section_ends_where_the_next_header_starts() {
        let entries = sectioned();
        assert_eq!(entries.next_header_top(1), Some(60.0));
        assert_eq!(entries.next_header_top(4), Some(90.0));
        assert_eq!(entries.next_header_top(6), None);
        assert_eq!(Entries::new(5, 12.0).next_header_top(2), None);
    }

    #[test]
    fn tops_heights_and_the_entry_at_a_place_agree() {
        let mut entries = sectioned();
        entries.measure(2, 25.0);
        entries.measure(4, 40.0);
        let mut top = 0.0;
        for entry in 0..entries.len() {
            assert_eq!(entries.top(entry), top, "the top of {entry}");
            assert_eq!(entries.at(top), entry, "at the top of {entry}");
            assert_eq!(entries.at(top + entries.height(entry) - 0.5), entry);
            top += entries.height(entry);
        }
        assert_eq!(entries.total(), top);
        assert_eq!((entries.at(-10.0), entries.at(1e9)), (0, entries.len() - 1));
    }

    #[test]
    fn a_folded_section_hides_its_items_and_keeps_their_heights() {
        let mut entries = sectioned();
        entries.measure(1, 18.0);
        entries.fold(0, true);
        assert!(entries.folded(0));
        assert_eq!(entries.len(), 7);
        assert_eq!(entries.index_of(Entry::Item(1)), None, "folded away");
        assert_eq!(entries.entry(1), Entry::Header(1));
        assert_eq!(entries.top(1), 30.0, "right under the folded section's header");
        assert_eq!(entries.total(), 30.0 * 3.0 + 40.0);
        assert_eq!(entries.at(35.0), 1);
        entries.fold(0, false);
        assert_eq!(entries.height(1), 18.0, "the measurement came back with the items");
        assert_eq!(entries.total(), 30.0 * 3.0 + 18.0 + 10.0 * 6.0);
    }

    #[test]
    fn a_million_items_in_a_thousand_sections_place_by_binary_search() {
        let mut entries = Entries::new(1_000_000, 20.0);
        entries.set_sections(&[1_000; 1_000], &[false; 1_000], 28.0);
        let entry = entries.index_of(Entry::Item(654_321)).unwrap();
        assert_eq!(entry, 654 * 1_001 + 1 + 321);
        let top = entries.top(entry);
        assert_eq!(top, 655.0 * 28.0 + 654_321.0 * 20.0);
        assert_eq!(entries.at(top + 1.0), entry);
        assert_eq!(entries.entry(entries.at(654.0 * (28.0 + 20_000.0))), Entry::Header(654));
    }

    #[test]
    fn a_place_among_a_thousand_folded_sections_is_found_in_a_few_steps() {
        let mut entries = Entries::new(1_000_000, 20.0);
        entries.set_sections(&[1_000; 1_000], &[true; 1_000], 28.0);
        entries.fold(999, false);
        super::super::heights::TOPS.set(0);
        let entry = entries.at(999.0 * 28.0 + 28.0 + 15.0 * 20.0 + 1.0);
        assert_eq!(entries.entry(entry), Entry::Item(999_015));
        assert_eq!(entries.top(entry), 999.0 * 28.0 + 28.0 + 15.0 * 20.0);
        let tops = super::super::heights::TOPS.get();
        assert!(tops < 100, "{tops} tops, where a walk past the folded sections takes thousands");
    }

    #[test]
    fn folded_heights_follow_a_new_estimate_and_new_items() {
        let mut entries = sectioned();
        entries.fold(0, true);
        entries.set_estimates(12.0, None);
        assert_eq!(entries.top(1), 30.0);
        assert_eq!(entries.total(), 30.0 * 3.0 + 12.0 * 4.0);
        entries.reset_places(8, std::slice::from_ref(&(7..8)));
        assert_eq!(entries.total(), 30.0 * 3.0 + 12.0 * 4.0, "the item past the counts is cut");
        entries.set_sections(&[3, 0, 5], &[true, false, false], 30.0);
        assert_eq!(entries.total(), 30.0 * 3.0 + 12.0 * 5.0);
    }

    #[test]
    fn with_no_sections_given_the_items_show_with_no_header() {
        let mut entries = Entries::new(5, 10.0);
        entries.set_sections(&[], &[], 20.0);
        assert_eq!((entries.len(), entries.total()), (5, 50.0));
        assert_eq!(entries.entry(0), Entry::Item(0));
    }

    #[test]
    fn a_section_added_at_the_end_keeps_the_heights_of_the_headers_above() {
        let mut entries = sectioned();
        entries.measure(0, 44.0);
        let below = entries.top(4);
        entries.set_sections(&[3, 0, 3, 1], &[false; 4], 30.0);
        assert_eq!(entries.top(4), below, "the second header stays where it was");
        assert_eq!(entries.height(0), 44.0);
    }

    #[test]
    fn counts_that_do_not_add_up_are_cut_to_the_items() {
        let mut entries = Entries::new(5, 10.0);
        entries.set_sections(&[3, 9], &[], 20.0);
        assert_eq!(entries.section_items(1), 3..5);
        assert_eq!(entries.len(), 7);
        entries.clear_sections();
        assert_eq!(entries.len(), 5);
    }
}
