// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The words of a question inside a text: which of them it holds, and the
//! line to show for them.
//!
//! A word is in a text when all its parts are, each as a whole word but
//! the last, which may go on: `invoice` finds "invoices". A last part of
//! one or two letters has to be whole too, or every text would be found
//! while a person begins to type. A word in quotes has its parts one after
//! the other, all of them whole.

use std::ops::Range;

use icu_properties::props::{DefaultIgnorableCodePoint, GeneralCategory};
use icu_properties::{CodePointMapData, CodePointSetData};
use serde::{Deserialize, Serialize};

use crate::letters::cut;
use crate::question::{Question, Word};

/// How many parts of one word count, which are the bits of a number.
const PARTS_MOST: usize = 64;

/// How many letters a part has at least that may go on in the text.
const GOES_ON_LEAST: usize = 3;

/// How many bytes of a line are shown.
const SHOWN: usize = 200;

/// How many bytes of it stand before the first word that was found.
const BEFORE: usize = 60;

/// A line of a text, to be shown.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    /// The line, or the part of it with the words, in one row.
    pub text: String,
    /// The bytes of it that are the words that were looked for.
    pub hits: Vec<Range<u32>>,
}

/// A word of a question as it is looked for inside.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sought {
    /// Its parts, folded. None for a sign.
    pub parts: Vec<String>,
    /// Whether the last part may go on.
    pub goes_on: bool,
    /// Whether the parts have to follow each other.
    pub exact: bool,
}

impl Sought {
    /// What `word` is inside a text.
    #[must_use]
    pub fn new(word: &Word) -> Sought {
        let mut parts = Vec::new();
        cut(&word.text, |_, part| {
            if parts.len() < PARTS_MOST {
                parts.push(part.to_owned());
            }
        });
        let long = parts.last().is_some_and(|last| last.chars().count() >= GOES_ON_LEAST);
        Sought { parts, goes_on: long && !word.exact, exact: word.exact }
    }

    /// The parts that `word` of a text is, by a bit for each.
    fn parts_that_are(&self, word: &str) -> u64 {
        let last = self.parts.len().saturating_sub(1);
        self.parts.iter().enumerate().fold(0, |bits, (at, part)| {
            let is = if self.goes_on && at == last { word.starts_with(part) } else { word == part };
            bits | u64::from(is) << at
        })
    }

    /// Goes on by one word of the text, from what [`Seen`] of it says to
    /// what it does after that.
    fn step(&self, seen: &mut Seen, word: &str) -> u64 {
        let are = self.parts_that_are(word);
        let Some(last) = self.parts.len().checked_sub(1) else { return 0 };
        if self.exact {
            // Each bit says that the parts up to it are the last words of
            // the text so far.
            seen.parts = (seen.parts << 1 | 1) & are;
            seen.all |= seen.parts >> last & 1 == 1;
        } else {
            seen.parts |= are;
            seen.all |= seen.parts == u64::MAX >> (63 - last);
        }
        are
    }
}

/// How much of a word a text had so far.
#[derive(Clone, Copy, Debug, Default)]
struct Seen {
    parts: u64,
    all: bool,
}

/// The words of a question as they are looked for inside texts.
#[derive(Clone, Debug)]
pub struct Wanted {
    /// Those that have to be there, in their order.
    pub wanted: Vec<Sought>,
    /// Those that must not be.
    pub unwanted: Vec<Sought>,
}

impl Wanted {
    /// The words of `question`.
    #[must_use]
    pub fn new(question: &Question) -> Wanted {
        Wanted {
            wanted: question.wanted().map(Sought::new).collect(),
            unwanted: question.unwanted().map(Sought::new).collect(),
        }
    }

    /// The words that have to be there which `text` holds, by a bit for
    /// each, the first the lowest; none when it holds one that must not be.
    #[must_use]
    pub fn held(&self, text: &str) -> Option<u16> {
        let sought: Vec<&Sought> = self.wanted.iter().chain(&self.unwanted).collect();
        let mut seen = vec![Seen::default(); sought.len()];
        cut(text, |_, word| {
            for (sought, seen) in sought.iter().zip(&mut seen) {
                sought.step(seen, word);
            }
        });
        let (wanted, unwanted) = seen.split_at(self.wanted.len());
        if unwanted.iter().any(|seen| seen.all) {
            return None;
        }
        Some(wanted.iter().enumerate().fold(0, |bits, (at, seen)| bits | u16::from(seen.all) << at))
    }

    /// The first line of `text` that has the most of the words; none when
    /// no line has any.
    #[must_use]
    pub fn line(&self, text: &str) -> Option<Line> {
        let mut best: Option<(u32, &str, Vec<Range<usize>>)> = None;
        for line in text.lines() {
            let (count, hits) = self.hits(line);
            if count > best.as_ref().map_or(0, |(most, ..)| *most) {
                best = Some((count, line, hits));
                if count as usize == self.wanted.len() {
                    break;
                }
            }
        }
        best.map(|(_, line, hits)| shown(line, &hits))
    }

    /// How many of the words `line` has, and where their parts are.
    fn hits(&self, line: &str) -> (u32, Vec<Range<usize>>) {
        let mut seen = vec![Seen::default(); self.wanted.len()];
        let mut places: Vec<Vec<Range<usize>>> = vec![Vec::new(); self.wanted.len()];
        let mut words = Vec::new();
        cut(line, |place, word| {
            words.push(place.clone());
            for ((sought, seen), places) in self.wanted.iter().zip(&mut seen).zip(&mut places) {
                let before = std::mem::take(&mut seen.all);
                let are = sought.step(seen, word);
                if sought.exact && seen.all {
                    let first = words.len() - sought.parts.len();
                    places.push(words[first].start..place.end);
                } else if !sought.exact && are != 0 {
                    places.push(place.clone());
                }
                seen.all |= before;
            }
        });
        let mut hits = Vec::new();
        let mut count = 0;
        for (seen, places) in seen.iter().zip(places) {
            if seen.all {
                count += 1;
                hits.extend(places);
            }
        }
        hits.sort_by_key(|hit| (hit.start, hit.end));
        (count, hits)
    }
}

/// `line` with one space where it has any and without what cannot be seen,
/// cut to what is shown around the first of `hits`, which are in their
/// order.
fn shown(line: &str, hits: &[Range<usize>]) -> Line {
    let first = hits.first().map_or(0, |hit| hit.start);
    let mut from = line.floor_char_boundary(first.saturating_sub(BEFORE));
    if from > 0 {
        // From the start of a word, if one is near.
        let space = line[from..first].find(char::is_whitespace);
        from += space.unwrap_or(0);
    }
    let mut shown = Line::default();
    if !line[..from].trim().is_empty() {
        shown.text.push('…');
    }
    let mut hits = hits.iter().filter(|hit| hit.start >= from).peekable();
    let mut open: Option<(usize, usize)> = None;
    let begin = shown.text.len();
    for (at, letter) in line[from..].char_indices().map(|(at, letter)| (from + at, letter)) {
        if let Some((start, _)) = open.filter(|(_, end)| *end <= at) {
            shown.hit(start);
            open = None;
        }
        if shown.text.len() >= SHOWN {
            shown.text.truncate(shown.text.trim_end().len());
            shown.text.push('…');
            break;
        }
        // Hits that overlap, as the pairs of a script without spaces do,
        // are one.
        while let Some(hit) = hits.next_if(|hit| hit.start <= at) {
            let (_, end) = open.get_or_insert((shown.text.len(), hit.end));
            *end = (*end).max(hit.end);
        }
        if is_unseen(letter) {
            continue;
        }
        if !letter.is_whitespace() && !letter.is_control() {
            shown.text.push(letter);
        } else if shown.text.len() > begin && !shown.text.ends_with(' ') {
            shown.text.push(' ');
        }
    }
    if let Some((start, _)) = open {
        shown.hit(start);
    }
    shown.text.truncate(shown.text.trim_end().len());
    shown
}

/// Whether `letter` shows nothing of itself, or turns the text around, so
/// that a line could read other than it is. The joiners and the forms of
/// emoji are how what is beside them is written.
fn is_unseen(letter: char) -> bool {
    !letter.is_ascii()
        && !matches!(letter, '\u{200c}' | '\u{200d}' | '\u{fe0e}' | '\u{fe0f}')
        && (CodePointMapData::<GeneralCategory>::new().get(letter) == GeneralCategory::Format
            || CodePointSetData::new::<DefaultIgnorableCodePoint>().contains(letter))
}

impl Line {
    /// Notes that what stands from `start` to the end was looked for.
    fn hit(&mut self, start: usize) {
        // A line is at most a few hundred bytes long.
        self.hits.push(start as u32..self.text.len() as u32);
    }
}

#[cfg(test)]
mod tests {
    use super::{Line, SHOWN, Wanted};
    use crate::question::Question;

    fn wanted(typed: &str) -> Wanted {
        Wanted::new(&Question::read(typed))
    }

    /// The line with a bracket around each hit.
    fn marked(line: &Line) -> String {
        let mut text = line.text.clone();
        for hit in line.hits.iter().rev() {
            text.insert(hit.end as usize, ']');
            text.insert(hit.start as usize, '[');
        }
        text
    }

    #[test]
    fn a_word_is_whole_or_goes_on_when_it_is_long_enough() {
        for (typed, text, held) in [
            ("invoice", "two Invoices", 1),
            ("invoice", "reinvoice", 0),
            ("in", "invoice", 0),
            ("in", "come IN", 1),
            ("tax due", "due: the taxes", 0b11),
            ("tax due", "the taxes", 0b01),
            ("tax-2026", "2026 was taxing", 0),
            ("tax-2026", "2026: tax", 1),
            ("café", "the CAFE", 1),
            ("東京都", "大東京都市", 1),
            ("東京都", "東京と京都", 1),
        ] {
            assert_eq!(wanted(typed).held(text), Some(held), "{typed} in {text}");
        }
    }

    #[test]
    fn words_in_quotes_follow_each_other() {
        for (typed, text, held) in [
            ("\"due in april\"", "It is due, in April.", 1),
            ("\"due in april\"", "due in the April", 0),
            ("\"due in april\"", "due in aprils", 0),
            ("\"a a b\"", "a a a b", 1),
            ("\"東京都\"", "東京と京都", 0),
            ("\"東京都\"", "大東京都市", 1),
        ] {
            assert_eq!(wanted(typed).held(text), Some(held), "{typed} in {text}");
        }
    }

    #[test]
    fn a_text_with_a_word_that_must_not_be_there_is_left_out() {
        assert_eq!(wanted("tax -draft").held("tax, drafted"), None);
        assert_eq!(wanted("tax -draft").held("tax"), Some(1));
    }

    #[test]
    fn a_sign_is_in_no_text() {
        assert_eq!(wanted("&").held("a & b"), Some(0));
        assert_eq!(wanted("&").line("a & b"), None);
    }

    #[test]
    fn the_line_is_the_first_with_the_most_words() {
        let text = "the tax\nnothing\n  the\ttax is   due in\u{a0}May, the tax!\ntax due";
        let line = wanted("tax due").line(text).unwrap();
        assert_eq!(marked(&line), "the [tax] is [due] in May, the [tax]!");
        assert_eq!(
            marked(&wanted("may tax").line(text).unwrap()),
            "the [tax] is due in [May], the [tax]!"
        );
        assert_eq!(wanted("april").line(text), None);
    }

    #[test]
    fn hits_that_touch_are_marked_as_one() {
        let line = wanted("東京都").line("大東京都市").unwrap();
        assert_eq!(marked(&line), "大[東京都]市");
        let line = wanted("\"due in\" -x").line("due due in, in due").unwrap();
        assert_eq!(marked(&line), "due [due in], in due");
    }

    #[test]
    fn a_line_reads_as_it_is() {
        let line = wanted("tax")
            .line("no \u{202e}xat\u{202c} ta\u{ad}x\u{200b}, \u{2066}می\u{200c}خواهم")
            .unwrap();
        assert_eq!(marked(&line), "no xat [tax], می\u{200c}خواهم");
    }

    #[test]
    fn a_long_line_is_cut_around_the_first_word() {
        let long = format!("{}tax {}", "é word ".repeat(300), "later ".repeat(300));
        let line = wanted("tax").line(&long).unwrap();
        assert!(line.text.starts_with("…") && line.text.ends_with('…'), "{}", line.text);
        assert!(line.text.len() <= SHOWN + 4, "{}", line.text);
        assert!(marked(&line).contains(" word [tax] later "), "{}", line.text);
        let solid = format!("{}税金{}", "漢".repeat(300), "字".repeat(300));
        let line = wanted("税金").line(&solid).unwrap();
        assert!(marked(&line).contains("漢[税金]字"), "{}", line.text);
    }
}
