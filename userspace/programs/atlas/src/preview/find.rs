// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Finding words in a text that is looked at: where they are, and which of
//! the places is the one in front.

use std::ops::Range;

/// The most places that are found: nobody goes through more, and one letter
/// is found everywhere.
const MOST: usize = 9_999;

/// What is looked for in a text.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Find {
    /// What was typed.
    typed: String,
    /// Where it is, in bytes.
    places: Vec<Range<usize>>,
    /// Which of them is in front.
    at: usize,
}

impl Find {
    /// What was typed.
    #[must_use]
    pub fn typed(&self) -> &str {
        &self.typed
    }

    /// Looks for `typed` in `text`. The place in front is the first one from
    /// where the last one was, so that it stays while more is typed.
    pub fn look_for(&mut self, typed: String, text: &str) {
        let from = self.chosen().map_or(0, |place| place.start);
        self.places = places(text, &typed);
        self.at = self.places.iter().position(|place| place.start >= from).unwrap_or(0);
        self.typed = typed;
    }

    /// Goes to the place after this one, or to the one before; after the
    /// last comes the first.
    pub fn go(&mut self, on: bool) {
        let all = self.places.len().max(1);
        self.at = (self.at + if on { 1 } else { all - 1 }) % all;
    }

    /// The place in front.
    #[must_use]
    pub fn chosen(&self) -> Option<Range<usize>> {
        self.places.get(self.at).cloned()
    }

    /// The number of the place in front, from 1, and how many there are.
    #[must_use]
    pub fn count(&self) -> (usize, usize) {
        let all = self.places.len();
        ((self.at + 1).min(all), all)
    }
}

/// Where `words` are in `text`, large letters or small. No place reaches
/// into another.
fn places(text: &str, words: &str) -> Vec<Range<usize>> {
    let words: Vec<char> = words.chars().flat_map(char::to_lowercase).collect();
    let mut places: Vec<Range<usize>> = Vec::new();
    let mut from = 0;
    for (start, _) in text.char_indices() {
        if words.is_empty() || places.len() == MOST {
            break;
        }
        if start >= from
            && let Some(len) = begins_with(&text[start..], &words)
        {
            from = start + len;
            places.push(start..from);
        }
    }
    places
}

/// How many bytes of `text` the letters `words` are that it begins with.
fn begins_with(text: &str, words: &[char]) -> Option<usize> {
    let mut left = words;
    for (at, letter) in text.char_indices() {
        if left.is_empty() {
            return Some(at);
        }
        for small in letter.to_lowercase() {
            left = left.strip_prefix(&[small])?;
        }
    }
    left.is_empty().then_some(text.len())
}

#[cfg(test)]
mod tests {
    use super::{Find, places};

    #[test]
    fn words_are_found_whatever_their_letters_and_once_each() {
        assert_eq!(places("Duke, duke and DUKE", "duke"), [0..4, 6..10, 15..19]);
        assert_eq!(places("aaaa", "aa"), [0..2, 2..4]);
        assert_eq!(places("Größe GRÖßE", "größe"), [0..7, 8..15]);
        assert!(places("Duke", "").is_empty() && places("Duke", "dukes").is_empty());
    }

    #[test]
    fn the_place_in_front_stays_while_more_is_typed_and_goes_around() {
        let text = "walk Duke, wash Duke, walk again";
        let mut find = Find::default();
        find.look_for("wa".into(), text);
        find.go(true);
        assert_eq!((find.chosen(), find.count()), (Some(11..13), (2, 3)));
        find.look_for("was".into(), text);
        assert_eq!((find.chosen(), find.count()), (Some(11..14), (1, 1)));
        find.look_for("walk".into(), text);
        assert_eq!((find.chosen(), find.count()), (Some(22..26), (2, 2)));
        find.go(true);
        assert_eq!(find.count(), (1, 2));
        find.go(false);
        assert_eq!(find.count(), (2, 2));
        find.look_for("cat".into(), text);
        find.go(true);
        assert_eq!((find.chosen(), find.count()), (None, (0, 0)));
    }
}
