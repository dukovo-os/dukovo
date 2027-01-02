// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Words looked for in a text: the places that have them, and the one the
//! person is at. An app's find bar holds a [`Find`] and shows it with
//! `rich_text(..).find(..)`.

use std::ops::Range;
use std::sync::Arc;

use super::{BlockKind, RichText};

/// The most places that are kept. Nobody goes through more, and a letter
/// stands in a long text a million times.
const MOST: usize = 100_000;

/// The places in a [`RichText`] that have the words a person looks for, and
/// the one the person is at.
///
/// ```
/// use dukui::rich::{Find, RichText};
///
/// let text = RichText::from_markdown("# Print\n\nTo *print*, press Print.");
/// let mut find = Find::new(&text, "print");
/// assert_eq!((find.chosen(), find.count()), (Some(0), 3));
/// find.go_back();
/// assert_eq!(find.chosen(), Some(2));
/// ```
#[derive(Clone, Debug, Default)]
pub struct Find {
    places: Arc<[Place]>,
    chosen: usize,
}

/// Where words were found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Place {
    pub(crate) block: usize,
    /// Which cell of a table, counted row by row; 0 for all else.
    pub(crate) cell: usize,
    pub(crate) range: Range<usize>,
}

impl PartialEq for Find {
    fn eq(&self, other: &Find) -> bool {
        self.chosen == other.chosen
            && (Arc::ptr_eq(&self.places, &other.places) || self.places == other.places)
    }
}

impl Find {
    /// Looks for `words` in `text`, in whichever case their letters are, and
    /// begins at the first place. No words are in no place.
    #[must_use]
    pub fn new(text: &RichText, words: &str) -> Find {
        Find::looking(text, words, false)
    }

    /// Looks for `words` with their letters in the case they have.
    #[must_use]
    pub fn in_case(text: &RichText, words: &str) -> Find {
        Find::looking(text, words, true)
    }

    fn looking(text: &RichText, words: &str, in_case: bool) -> Find {
        let mut places = Vec::new();
        let mut look = |block, cell, within: &str| {
            let left = MOST - places.len();
            let found = found(within, words, in_case).take(left);
            places.extend(found.map(|range| Place { block, cell, range }));
        };
        for (number, block) in text.blocks().iter().enumerate() {
            match block.kind() {
                BlockKind::Code(code) => look(number, 0, code.text()),
                BlockKind::Source(source) => look(number, 0, source),
                BlockKind::Table(table) => {
                    for row in 0..table.rows() {
                        for (column, words) in table.words_of(row).iter().enumerate() {
                            look(number, row * table.columns().len() + column, words.text());
                        }
                    }
                }
                kind => {
                    if let Some(words) = kind.words() {
                        look(number, 0, words.text());
                    }
                }
            }
        }
        Find { places: places.into(), chosen: 0 }
    }

    /// How many places have the words.
    #[must_use]
    pub fn count(&self) -> usize {
        self.places.len()
    }

    /// Which place the person is at, counted from 0, or none where nothing
    /// was found.
    #[must_use]
    pub fn chosen(&self) -> Option<usize> {
        (!self.places.is_empty()).then_some(self.chosen)
    }

    /// Goes to the next place, and from the last to the first.
    pub fn go_on(&mut self) {
        self.chosen = if self.chosen + 1 < self.places.len() { self.chosen + 1 } else { 0 };
    }

    /// Goes back to the place before, and from the first to the last.
    pub fn go_back(&mut self) {
        self.chosen = self.chosen.checked_sub(1).unwrap_or(self.places.len().max(1) - 1);
    }

    /// Goes to the place that `before` is at, for the same words in a text
    /// that changed since: the one with its number where there are as many,
    /// or else the next from there.
    ///
    /// ```
    /// use dukui::rich::{Find, RichText};
    ///
    /// let mut before = Find::new(&RichText::from_markdown("one two one"), "one");
    /// before.go_on();
    /// let mut find = Find::new(&RichText::from_markdown("one **two** one"), "one");
    /// find.stay_at(&before);
    /// assert_eq!(find.chosen(), Some(1));
    /// ```
    pub fn stay_at(&mut self, before: &Find) {
        let Some(place) = before.place() else { return };
        let of = |place: &Place| (place.block, place.cell, place.range.start);
        self.chosen = if self.count() == before.count() {
            before.chosen
        } else {
            let next = self.places.partition_point(|it| of(it) < of(place));
            next.min(self.count().max(1) - 1)
        };
    }

    /// The places in the cells `cells` of `block` that touch the bytes
    /// `bytes`, each with whether it is the chosen one. The bytes are those of
    /// one cell; for several they are all.
    pub(crate) fn within(
        &self,
        block: usize,
        cells: Range<usize>,
        bytes: Range<usize>,
    ) -> impl Iterator<Item = (&Place, bool)> {
        let start = (block, cells.start, bytes.start);
        // They are in the order of the text and apart, and so are their ends.
        let is_before = |place: &Place| (place.block, place.cell, place.range.end) <= start;
        let first = self.places.partition_point(is_before);
        let is_here = move |place: &&Place| {
            (place.block, place.cell) < (block, cells.end) && place.range.start < bytes.end
        };
        let here = self.places[first..].iter().take_while(is_here);
        here.enumerate().map(move |(at, place)| (place, first + at == self.chosen))
    }

    /// All of the places.
    #[cfg(test)]
    pub(super) fn places(&self) -> &[Place] {
        &self.places
    }

    /// The place the person is at.
    pub(crate) fn place(&self) -> Option<&Place> {
        self.places.get(self.chosen)
    }
}

/// Where `words` are in `text`, one after the other.
fn found<'t>(text: &'t str, words: &'t str, in_case: bool) -> impl Iterator<Item = Range<usize>> {
    let first = words.chars().next();
    let mut at = 0;
    std::iter::from_fn(move || {
        let first = first?;
        while let Some(character) = text[at..].chars().next() {
            let next = at + character.len_utf8();
            let is_first = is_same(character, first, in_case);
            if is_first && let Some(len) = len_of(&text[at..], words, in_case) {
                let range = at..at + len;
                at = range.end;
                return Some(range);
            }
            at = next;
        }
        None
    })
}

/// How many bytes of `text` say `words`, for a text that begins with them.
fn len_of(text: &str, words: &str, in_case: bool) -> Option<usize> {
    let mut rest = text.chars();
    let begins = words
        .chars()
        .all(|character| rest.next().is_some_and(|other| is_same(other, character, in_case)));
    begins.then(|| text.len() - rest.as_str().len())
}

fn is_same(one: char, other: char, in_case: bool) -> bool {
    one == other || !in_case && one.to_lowercase().eq(other.to_lowercase())
}
