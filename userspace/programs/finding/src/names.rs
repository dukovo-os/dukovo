// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which of many names hold a word, and where in the name it is.
//!
//! The names stand folded in one piece of memory, one after the other, and
//! every question goes through all of them. That is faster than any index
//! of parts: 200,000 names are about 4 MB, which a processor reads in a
//! millisecond or two, and a word of one letter costs no more than one of
//! ten.

use std::collections::BTreeSet;

use memchr::memmem;

use crate::letters::{self, Part, cut, fold_letter};

/// What stands after each name: no byte of any text.
const END: u8 = 0xff;

/// How long a typed word is at least for one letter of it to be wrong.
const NEAR_LEAST: usize = 5;

/// Where in a name a word is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Place {
    /// Nowhere.
    #[default]
    None,
    /// Inside another word.
    Inside,
    /// At the start of a word of the name.
    Word,
}

/// Names, folded as a search sees them. Each has the number of names that
/// were added before it.
#[derive(Clone, Debug, Default)]
pub struct Names {
    /// Each name, with [`END`] after it.
    text: Vec<u8>,
    /// Where each name ends in `text`.
    ends: Vec<u32>,
    /// A bit for each byte of `text`: whether a word of the name starts
    /// there.
    starts: Vec<u64>,
    /// The name that is added, folded, for its memory to be used again.
    folded: String,
}

impl Names {
    /// Adds `name`. Returns its number, or none when there is no more room:
    /// the names have 4 GiB together at the most.
    pub fn add(&mut self, name: &str) -> Option<usize> {
        let mut folded = std::mem::take(&mut self.folded);
        folded.clear();
        let from = self.text.len();
        let mut before = Kind::Between;
        let mut letters = name.chars().peekable();
        while let Some(letter) = letters.next() {
            let kind = Kind::of(letter);
            let next = letters.peek().map(|&next| Kind::of(next));
            if kind.starts_word(before, next) {
                self.mark(from + folded.len());
            }
            if kind != Kind::Mark {
                before = kind;
            }
            fold_letter(letter, &mut folded);
        }
        let end = u32::try_from(from + folded.len()).ok();
        if let Some(end) = end {
            self.text.extend_from_slice(folded.as_bytes());
            self.text.push(END);
            self.ends.push(end);
        }
        self.folded = folded;
        end.map(|_| self.ends.len() - 1)
    }

    fn mark(&mut self, at: usize) {
        if self.starts.len() <= at / 64 {
            self.starts.resize(at / 64 + 1, 0);
        }
        self.starts[at / 64] |= 1 << (at % 64);
    }

    /// How many names there are.
    #[must_use]
    pub fn len(&self) -> usize {
        self.ends.len()
    }

    /// Whether there are none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.ends.is_empty()
    }

    /// Takes all names away and keeps the memory for the next ones.
    pub fn clear(&mut self) {
        self.text.clear();
        self.ends.clear();
        self.starts.clear();
    }

    /// Name `number`, folded.
    #[must_use]
    pub fn name(&self, number: usize) -> &str {
        // Each name was text when it was added.
        std::str::from_utf8(&self.text[self.place(number)]).unwrap_or_default()
    }

    /// The bytes of `text` that name `number` has.
    fn place(&self, number: usize) -> std::ops::Range<usize> {
        let start = number.checked_sub(1).map_or(0, |before| self.ends[before] as usize + 1);
        start..self.ends[number] as usize
    }

    fn is_start(&self, at: usize) -> bool {
        self.starts.get(at / 64).is_some_and(|bits| bits >> (at % 64) & 1 == 1)
    }

    /// The first start of a word of a name at or after `from`, before
    /// `end`.
    fn next_start(&self, from: usize, end: usize) -> Option<usize> {
        let mut at = from;
        while at < end {
            let bits = self.starts.get(at / 64)? >> (at % 64);
            if bits != 0 {
                return Some(at + bits.trailing_zeros() as usize).filter(|&at| at < end);
            }
            at = (at / 64 + 1) * 64;
        }
        None
    }

    /// Where each name has `word`, which is folded. A word of no letter is
    /// nowhere.
    #[must_use]
    pub fn places(&self, word: &str) -> Vec<Place> {
        let mut places = vec![Place::None; self.len()];
        if word.is_empty() {
            return places;
        }
        let finder = memmem::Finder::new(word);
        let (mut number, mut from) = (0, 0);
        while let Some(at) = finder.find(&self.text[from..]) {
            let at = from + at;
            while (self.ends[number] as usize) < at {
                number += 1;
            }
            let place = if self.is_start(at) { Place::Word } else { Place::Inside };
            places[number] = places[number].max(place);
            // There is no better place further on in this name.
            let end = self.ends[number] as usize;
            from = if place == Place::Word { end + 1 } else { at + 1 };
        }
        places
    }

    /// Every place in the names where `word` is, which is folded, as bytes
    /// of them together. Where it starts a word, those places alone.
    #[must_use]
    pub(crate) fn all_places(&self, word: &str) -> Vec<std::ops::Range<usize>> {
        if word.is_empty() {
            return Vec::new();
        }
        let places: Vec<usize> = memmem::find_iter(&self.text, word).collect();
        let is_start = |at: &&usize| self.is_start(**at);
        let starts = places.iter().any(|at| is_start(&at));
        let places = places.iter().filter(|at| !starts || is_start(at));
        places.map(|&at| at..at + word.len()).collect()
    }

    /// Where each name has the typed word `typed`, folded: as it was typed,
    /// or, where signs stand in it, each of its parts at the start of a
    /// word, so that `tax-2026` finds "Tax 2026.ods".
    #[must_use]
    pub fn places_of_typed(&self, typed: &str) -> Vec<Place> {
        let mut places = self.places(typed);
        let mut parts = Vec::new();
        cut(typed, |_, part| parts.push(part.to_owned()));
        if parts.len() < 2 {
            return places;
        }
        let mut of_parts = vec![Place::Word; self.len()];
        for part in &parts {
            for (all, one) in of_parts.iter_mut().zip(self.places(part)) {
                *all = (*all).min(one);
            }
        }
        for (place, of_parts) in places.iter_mut().zip(of_parts) {
            if of_parts == Place::Word {
                *place = (*place).max(of_parts);
            }
        }
        places
    }

    /// The names that have a word which begins as `typed` does but for one
    /// letter: another in its place, one too many, one too few, or two that
    /// changed places. None for a `typed` of under five letters.
    #[must_use]
    pub fn near(&self, typed: &str) -> BTreeSet<usize> {
        let typed: Vec<char> = typed.chars().collect();
        let mut near = BTreeSet::new();
        if typed.len() < NEAR_LEAST {
            return near;
        }
        for number in 0..self.len() {
            let name = self.place(number);
            let mut from = name.start;
            while let Some(at) = self.next_start(from, name.end) {
                // Each name was text, and each start is one of a letter.
                let word = std::str::from_utf8(&self.text[at..name.end]).unwrap_or_default();
                if is_near(&typed, word) {
                    near.insert(number);
                    break;
                }
                from = at + 1;
            }
        }
        near
    }

    /// How name `number` goes on after `text`, folded, where it begins with
    /// it; signs and spaces between words are all one.
    #[must_use]
    pub fn begins(&self, number: usize, text: &str) -> Begins {
        let Some(rest) = after(self.name(number), text) else { return Begins::Not };
        match rest.strip_prefix('.') {
            Some(ending) if !ending.contains('.') => Begins::Whole,
            _ if rest.is_empty() => Begins::Whole,
            _ => Begins::More,
        }
    }
}

/// Whether a name begins with a text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Begins {
    /// It does not.
    Not,
    /// It does, and goes on.
    More,
    /// It is that text, or that and an ending.
    Whole,
}

/// What stands in `name` after `text`, if it begins with that.
fn after<'a>(name: &'a str, text: &str) -> Option<&'a str> {
    let is_between = |letter: char| Part::of(letter) == Part::None;
    // A sign that a name begins with, as in ".profile", is passed over.
    let mut name =
        if text.starts_with(is_between) { name } else { name.trim_start_matches(is_between) };
    let mut text = text;
    loop {
        let (a, b) = (name.trim_start_matches(is_between), text.trim_start_matches(is_between));
        if b.is_empty() {
            // Signs at the end are meant: "c++" is no "c".
            return name.strip_prefix(text);
        }
        // One of the two has a word's end here, and the other none.
        if (a.len() == name.len()) != (b.len() == text.len()) {
            return None;
        }
        let mut letters = a.chars();
        for letter in b.chars().take_while(|&letter| !is_between(letter)) {
            if letters.next() != Some(letter) {
                return None;
            }
        }
        name = letters.as_str();
        text = b.trim_start_matches(|letter| !is_between(letter));
    }
}

/// Whether `name` begins as `typed` does but for one letter. Where the two
/// part first, it is that letter or none.
fn is_near(typed: &[char], name: &str) -> bool {
    let mut name: &[char] = &name.chars().take(typed.len() + 1).collect::<Vec<_>>();
    let mut typed = typed;
    while let ([a, typed_rest @ ..], [b, name_rest @ ..]) = (typed, name) {
        if a != b {
            break;
        }
        (typed, name) = (typed_rest, name_rest);
    }
    let [wrong, rest @ ..] = typed else { return true };
    name.starts_with(rest)
        || name.get(1..).is_some_and(|after| after.starts_with(typed) || after.starts_with(rest))
        || matches!((name, rest), ([a, b, name @ ..], [next, rest @ ..])
            if a == next && b == wrong && name.starts_with(rest))
}

/// What a letter is to the words of a name, which are parted by capitals
/// and digits, too: "IMG2026TaxReport" has four.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Between,
    Capital,
    Small,
    Digit,
    Unparted,
    Mark,
}

impl Kind {
    fn of(letter: char) -> Kind {
        match Part::of(letter) {
            Part::None => Kind::Between,
            Part::Mark => Kind::Mark,
            Part::Unparted => Kind::Unparted,
            Part::Letter if letter.is_numeric() => Kind::Digit,
            Part::Letter if letter.is_uppercase() => Kind::Capital,
            Part::Letter => Kind::Small,
        }
    }

    /// Whether a word starts with this letter, which is between `before`
    /// and `next`.
    fn starts_word(self, before: Kind, next: Option<Kind>) -> bool {
        match self {
            Kind::Between | Kind::Mark => false,
            Kind::Unparted => true,
            // "PDFFile" is "PDF" and "File".
            Kind::Capital => before != Kind::Capital || next == Some(Kind::Small),
            Kind::Small => !matches!(before, Kind::Small | Kind::Capital),
            Kind::Digit => before != Kind::Digit,
        }
    }
}

/// `text`, folded, with one space where it has any.
#[must_use]
pub fn plain(text: &str) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    letters::fold(&words.join(" "))
}

#[cfg(test)]
mod tests {
    use super::{Begins, Names, Place};

    fn names(all: &[&str]) -> Names {
        let mut names = Names::default();
        for (number, name) in all.iter().enumerate() {
            assert_eq!(names.add(name), Some(number));
        }
        names
    }

    #[test]
    fn a_word_is_found_at_its_best_place_in_a_name() {
        let names = names(&[
            "Tax 2026.ods",
            "syntax.txt",
            "Income tax.pdf",
            "syntax and tax.md",
            "_tax",
            "Letter.odt",
            "",
        ]);
        let expected = [
            Place::Word,
            Place::Inside,
            Place::Word,
            Place::Word,
            Place::Word,
            Place::None,
            Place::None,
        ];
        assert_eq!(names.places("tax"), expected);
        assert_eq!(names.places("ods")[0], Place::Word);
        assert_eq!(names.places("zzz"), [Place::None; 7]);
        // Nothing is found across two names.
        assert!(names.places("odssyn").iter().all(|&place| place == Place::None));
        assert_eq!(names.places(""), [Place::None; 7]);
    }

    #[test]
    fn capitals_and_digits_part_the_words_of_a_name() {
        let names = names(&["IMG2026TaxReport.jpg", "PDFFile", "東京都の税金"]);
        for (word, place) in [
            ("img", Place::Word),
            ("2026", Place::Word),
            ("026", Place::Inside),
            ("tax", Place::Word),
            ("report", Place::Word),
            ("eport", Place::Inside),
            ("jpg", Place::Word),
        ] {
            assert_eq!(names.places(word)[0], place, "{word}");
        }
        assert_eq!(names.places("file")[1], Place::Word);
        assert_eq!(names.places("df")[1], Place::Inside);
        assert_eq!(names.places("税金")[2], Place::Word);
    }

    #[test]
    fn signs_in_a_typed_word_stand_for_any() {
        let names = names(&["Tax 2026.ods", "2026-tax", "tax-2026.md", "C++ notes", "C notes"]);
        let expected = [Place::Word, Place::Word, Place::Word, Place::None, Place::None];
        assert_eq!(names.places_of_typed("tax-2026"), expected);
        // Signs with no letters after them are looked for as they are.
        let cpp = names.places_of_typed("c++");
        assert_eq!(cpp[3..], [Place::Word, Place::None]);
    }

    #[test]
    fn one_letter_may_be_wrong_in_a_long_word() {
        let names = names(&["Budget 2026.ods", "The receipt.pdf", "Bucket list", "Bud"]);
        let near = |typed| names.near(typed).into_iter().collect::<Vec<_>>();
        for typed in ["budgat", "buget", "budgget", "bugdet", "budget", "budgett", "udget"] {
            assert_eq!(near(typed), [0], "{typed}");
        }
        assert_eq!(near("reciept"), [1]);
        assert_eq!(near("budzett"), [0; 0]);
        // Too short to be sure what was meant.
        assert_eq!(near("budk"), [0; 0]);
        assert_eq!(near("buckt"), [2]);
    }

    #[test]
    fn a_name_begins_with_a_text_whatever_signs_are_between() {
        for (text, name, expected) in [
            ("tax", "tax", Begins::Whole),
            ("tax", "tax.ods", Begins::Whole),
            ("tax ods", "tax.ods", Begins::Whole),
            ("tax.", "tax.ods", Begins::More),
            ("tax", "tax.tar.gz", Begins::More),
            ("tax", "taxi", Begins::More),
            ("tax", "tax (2)", Begins::More),
            ("tax-20", "tax 2026", Begins::More),
            ("r & d", "r&d plan", Begins::More),
            ("profile", ".profile", Begins::Whole),
            (".profile", ".profile", Begins::Whole),
            ("c++", "c++.pdf", Begins::Whole),
            ("c++", "c", Begins::Not),
            ("tax 2026", "taxes 2026", Begins::Not),
            ("tax2026", "tax 2026", Begins::Not),
            ("tax", "a tax", Begins::Not),
            ("taxi", "tax", Begins::Not),
        ] {
            assert_eq!(names(&[name]).begins(0, text), expected, "{text} and {name}");
        }
    }

    #[test]
    fn a_name_may_hold_anything() {
        // Marks alone, signs that turn the direction, and a name that ends
        // where 64 bytes do.
        let long = "x".repeat(63);
        let names = names(&["\u{301}\u{301}", "\u{202e}gpj.exe", &long, "end"]);
        assert_eq!(names.places("gpj")[1], Place::Word);
        assert_eq!(names.places("end")[3], Place::Word);
        assert_eq!(names.places("xx")[2], Place::Word);
    }
}
