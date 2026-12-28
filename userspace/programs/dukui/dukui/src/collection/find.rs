// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Typing to find (section 13.1): letters typed while a list has the focus
//! move it to the first item, from the focused one on, whose name starts
//! with them. A list with `.row_name` searches every item by it; one
//! without searches the rows it described, by the names the screen reader
//! reads.
//!
//! A search over more than [`SLICED`] items runs in slices of at most
//! [`SLICE`] a frame, so typing stays within its budget over a million
//! names and the focus moves in the frame the match is found. What the
//! person does before that waits for the rest of the search, in one longer
//! frame: it is meant for the item whose name was typed. Letters typed
//! within [`TYPED_TOGETHER`] of the last make one word, which shows
//! at the list's foot meanwhile; a pause starts another.

use std::time::Duration;

use crate::Text;
use crate::i18n::pieces::starts_with;

/// How long after a letter the next one still adds to the word, as the
/// platforms' lists take it.
pub(crate) const TYPED_TOGETHER: Duration = Duration::from_millis(1_000);

/// The most a slice of a search takes in one frame.
pub(crate) const SLICE: Duration = Duration::from_millis(2);

/// A search over more items than this runs in slices.
pub(crate) const SLICED: usize = 10_000;

/// How many names a slice reads between looks at the clock.
const BETWEEN_LOOKS: usize = 64;

/// What a search found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Found {
    /// The item at this index.
    At(usize),
    /// Nothing yet: the search goes on in the next frame.
    Searching,
    /// No item's name starts with the word.
    Nothing,
}

/// A list's word typed so far, and the search for it.
#[derive(Clone, Debug, Default)]
pub(crate) struct Find {
    /// What was typed, in lower case.
    word: String,
    /// The same as it was typed, which the list shows until `shown_until`
    /// by the app's clock.
    typed: String,
    shown_until: Option<Duration>,
    /// When the last letter came, in nanoseconds.
    typed_at: u64,
    /// The search under way: where it started and where it goes on.
    search: Option<Search>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Search {
    start: usize,
    /// How many items from the start it has read.
    read: usize,
}

impl Find {
    /// Adds `text`, typed at `time`, to the word, or starts a word with it
    /// after a pause, and starts the search at the item `from`: the
    /// focused one, or the one after it when one letter repeats, so
    /// pressing it again steps through the items that start with it.
    pub(crate) fn typed(&mut self, text: &str, time: u64, from: usize) {
        let pause = u64::try_from(TYPED_TOGETHER.as_nanos()).unwrap_or(u64::MAX);
        if time.saturating_sub(self.typed_at) > pause {
            self.word.clear();
            self.typed.clear();
        }
        self.typed_at = time;
        let lower = text.to_lowercase();
        let repeated = !self.word.is_empty()
            && self.word.chars().all(|letter| lower.chars().all(|typed| typed == letter));
        let start = if repeated { from + 1 } else { from };
        if !repeated {
            self.word.push_str(&lower);
            self.typed.push_str(text);
        }
        self.search = Some(Search { start, read: 0 });
    }

    /// Shows the word from `now`, by the app's clock, until a pause ends it.
    pub(crate) fn show(&mut self, now: Duration) {
        self.shown_until = Some(now + TYPED_TOGETHER);
    }

    /// The word that shows, as it was typed.
    pub(crate) fn shown(&self) -> Option<Text> {
        self.shown_until.map(|_| Text::data(&self.typed))
    }

    /// When the word stops showing, by the app's clock.
    pub(crate) fn shown_until(&self) -> Option<Duration> {
        self.shown_until
    }

    /// Takes the word away once its time is over at `now`. Returns whether
    /// it did.
    pub(crate) fn hide(&mut self, now: Duration) -> bool {
        self.shown_until.take_if(|until| *until <= now).is_some()
    }

    /// Whether the person is typing a word at `time`: one was begun and
    /// no pause has ended it, so a space goes on with it.
    pub(crate) fn typing(&self, time: u64) -> bool {
        let pause = u64::try_from(TYPED_TOGETHER.as_nanos()).unwrap_or(u64::MAX);
        !self.word.is_empty() && time.saturating_sub(self.typed_at) <= pause
    }

    /// Ends the search with no answer, for a person who points at the item
    /// they mean instead.
    pub(crate) fn stop(&mut self) {
        self.search = None;
    }

    /// Whether a search waits for its next slice.
    pub(crate) fn searching(&self) -> bool {
        self.search.is_some()
    }

    /// The word typed so far.
    pub(crate) fn word(&self) -> &str {
        &self.word
    }

    /// Goes on with the search over `count` items, reading each one's name
    /// with `name_of`, from the start round to the item before it; over
    /// more than [`SLICED`] items, until `elapsed` says a slice has run.
    pub(crate) fn search(
        &mut self,
        count: usize,
        mut name_of: impl FnMut(usize) -> Option<String>,
        elapsed: impl Fn() -> Duration,
    ) -> Found {
        let Some(mut search) = self.search else { return Found::Nothing };
        if count == 0 || self.word.is_empty() {
            self.search = None;
            return Found::Nothing;
        }
        let sliced = count > SLICED;
        let began = search.read;
        while search.read < count {
            let this_slice = search.read - began;
            if sliced && this_slice > 0 && this_slice % BETWEEN_LOOKS == 0 && elapsed() >= SLICE {
                self.search = Some(search);
                return Found::Searching;
            }
            let index = (search.start + search.read) % count;
            search.read += 1;
            if name_of(index).is_some_and(|name| starts_with(&name, &self.word)) {
                self.search = None;
                return Found::At(index);
            }
        }
        self.search = None;
        Found::Nothing
    }
}

impl Find {
    /// Goes on with the search among the items `named`, each with its
    /// name, in the items' order: from the first at or after the start,
    /// round to the one before it.
    pub(crate) fn search_among(&mut self, named: &[(usize, String)]) -> Found {
        let Some(search) = self.search.take() else { return Found::Nothing };
        if self.word.is_empty() {
            return Found::Nothing;
        }
        let first = named.partition_point(|(item, _)| *item < search.start);
        let (before, after) = named.split_at(first);
        after
            .iter()
            .chain(before)
            .find(|(_, name)| starts_with(name, &self.word))
            .map_or(Found::Nothing, |(item, _)| Found::At(*item))
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    const FRUIT: [&str; 6] = ["Apple", "apricot", "Banana", "blueberry", "Cherry", "Avocado"];

    fn name(index: usize) -> Option<String> {
        FRUIT.get(index).map(|name| (*name).to_owned())
    }

    fn quick() -> Duration {
        Duration::ZERO
    }

    #[test]
    fn a_name_that_begins_with_a_value_is_found_as_it_reads() {
        let names = ["nas", "\u{2068}Dana\u{2069} on \u{2068}nas\u{2069}"];
        let mut find = Find::default();
        find.typed("dana on n", 0, 0);
        let name = |index: usize| names.get(index).map(|name| (*name).to_owned());
        assert_eq!(find.search(names.len(), name, quick), Found::At(1));
        find.typed("dana on n", TYPED_TOGETHER.as_nanos() as u64 * 2, 0);
        assert_eq!(find.search_among(&[(4, names[1].to_owned())]), Found::At(4));
    }

    #[test]
    fn letters_of_any_alphabet_are_found_whatever_their_case() {
        let named = ["Cafe", "CAFÉ Noir", "Straße", "Ωmega"].map(str::to_owned);
        let named: Vec<(usize, String)> = named.into_iter().enumerate().collect();
        let found = |word: &str| {
            let mut find = Find::default();
            find.typed(word, 0, 0);
            find.search_among(&named)
        };
        assert_eq!(found("café n"), Found::At(1));
        assert_eq!(found("Café"), Found::At(1));
        assert_eq!(found("cafe"), Found::At(0));
        assert_eq!(found("straß"), Found::At(2));
        assert_eq!(found("ω"), Found::At(3));
        assert_eq!(found("cafes"), Found::Nothing, "a name shorter than the word");
    }

    #[test]
    fn letters_typed_together_find_the_first_name_from_the_focus_on() {
        let mut find = Find::default();
        find.typed("b", 0, 0);
        assert_eq!(find.search(FRUIT.len(), name, quick), Found::At(2));
        find.typed("l", 100_000_000, 2);
        assert_eq!(find.word(), "bl");
        assert_eq!(find.search(FRUIT.len(), name, quick), Found::At(3), "the word grew");
    }

    #[test]
    fn a_repeated_letter_steps_through_its_names_and_wraps_round() {
        let mut find = Find::default();
        find.typed("a", 0, 0);
        assert_eq!(find.search(FRUIT.len(), name, quick), Found::At(0));
        find.typed("a", 200_000_000, 0);
        assert_eq!(find.search(FRUIT.len(), name, quick), Found::At(1));
        find.typed("A", 400_000_000, 1);
        assert_eq!(find.search(FRUIT.len(), name, quick), Found::At(5));
        find.typed("a", 600_000_000, 5);
        assert_eq!(find.search(FRUIT.len(), name, quick), Found::At(0), "round to the top");
    }

    #[test]
    fn a_pause_starts_a_new_word_and_no_match_finds_nothing() {
        let mut find = Find::default();
        find.typed("c", 0, 0);
        assert_eq!(find.search(FRUIT.len(), name, quick), Found::At(4));
        find.typed("b", 2_000_000_000, 4);
        assert_eq!(find.word(), "b");
        assert_eq!(find.search(FRUIT.len(), name, quick), Found::At(2));
        find.typed("z", 2_100_000_000, 2);
        assert_eq!(find.search(FRUIT.len(), name, quick), Found::Nothing);
        assert!(!find.searching());
    }

    #[test]
    fn a_search_among_some_names_starts_at_the_focus_and_wraps_round() {
        let named: Vec<(usize, String)> = [(3, "Cherry"), (8, "cranberry"), (12, "Banana")]
            .map(|(at, name)| (at, name.into()))
            .into();
        let mut find = Find::default();
        find.typed("c", 0, 5);
        assert_eq!(find.search_among(&named), Found::At(8), "the first from the focus on");
        find.typed("c", 2_000_000_000, 9);
        assert_eq!(find.search_among(&named), Found::At(3), "round to the top");
        find.typed("z", 4_000_000_000, 0);
        assert_eq!(find.search_among(&named), Found::Nothing);
        assert!(!find.searching());
    }

    #[test]
    fn a_word_is_being_typed_until_a_pause_ends_it() {
        let mut find = Find::default();
        assert!(!find.typing(0), "nothing is typed at first");
        find.typed("c", 1_000, 0);
        assert!(find.typing(500_000_000));
        assert!(!find.typing(2_000_000_000), "a pause ends the word");
    }

    #[test]
    fn a_search_over_a_million_names_reads_a_slice_a_frame_and_finds_the_last() {
        let count = 1_000_000;
        let read = Cell::new(0_usize);
        let name_of = |index: usize| {
            read.set(read.get() + 1);
            Some(if index == count - 1 { "zebra".to_owned() } else { format!("item {index}") })
        };
        // A clock that has a slice run out after every 4,096 names.
        let elapsed = || if read.get().is_multiple_of(4_096) { SLICE } else { Duration::ZERO };
        let mut find = Find::default();
        find.typed("z", 0, 0);
        let mut slices = 1;
        loop {
            match find.search(count, name_of, elapsed) {
                Found::Searching => slices += 1,
                found => {
                    assert_eq!(found, Found::At(count - 1));
                    break;
                }
            }
        }
        assert_eq!(read.get(), count, "each name read once");
        assert_eq!(slices, count.div_ceil(4_096), "a slice a frame");
    }

    #[test]
    fn a_short_list_is_searched_whole_whatever_the_clock_says() {
        let mut find = Find::default();
        find.typed("cherry", 0, 3);
        assert_eq!(find.search(FRUIT.len(), name, || SLICE * 10), Found::At(4));
    }
}
