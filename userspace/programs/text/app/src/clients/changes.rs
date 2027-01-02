// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The edits that an AI client's change makes to a text, and the lines
//! before and after it, for the card and for the marks beside the lines.
//!
//! A passage is named by the text it has: one that is not there, or there
//! more than once, changes nothing.

use std::fmt::Write as _;
use std::ops::Range;

use dukui::TextDocument;
use dukui::prelude::*;

use crate::checks::said;
use crate::kinds::Kind;

/// How many passages one change has at the most.
const PASSAGES: usize = 100;

/// Ranges of a text in its order, and what takes their places.
pub type Edits = Vec<(Range<usize>, String)>;

/// A passage and what takes its place.
#[derive(Clone, Debug, PartialEq, CommandArg)]
pub struct Replacement {
    /// The passage as it stands in the text, with enough around it that it
    /// is there once.
    pub old: String,
    /// What takes its place.
    pub new: String,
}

/// Lines that are changed together.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hunk {
    /// The number of the first of them before, from 0.
    pub was: usize,
    /// The number of the first of them after.
    pub is: usize,
    /// The lines before, each with its line break.
    pub before: Vec<String>,
    /// The lines after.
    pub after: Vec<String>,
}

/// The edits that replace `passages` of `text`.
///
/// # Errors
///
/// Why they replace nothing.
pub fn replace(text: &TextDocument, passages: &[Replacement]) -> Result<Edits, Text> {
    if passages.is_empty() || passages.len() > PASSAGES {
        return Err(t!("text-client-how-many"));
    }
    let whole = text.to_string();
    let mut edits = Edits::new();
    for (at, Replacement { old, new }) in passages.iter().enumerate() {
        let mut places = whole.match_indices(old.as_str()).map(|(start, _)| start);
        let place = places.next().filter(|_| !old.is_empty());
        let Some(start) = place else {
            return Err(t!("text-client-not-there", number = at + 1));
        };
        if places.next().is_some() {
            return Err(t!("text-client-there-twice", number = at + 1));
        }
        edits.push((start..start + old.len(), new.clone()));
    }
    edits.sort_by_key(|(range, _)| range.start);
    if edits.windows(2).any(|two| two[0].0.end > two[1].0.start) {
        return Err(t!("text-client-overlap"));
    }
    edits.retain(|(range, new)| whole[range.clone()] != **new);
    if edits.is_empty() { Err(t!("text-client-same")) } else { Ok(edits) }
}

/// The edit that puts `new` before the line `line` of `text`, from 1.
///
/// # Errors
///
/// Why there is no such place.
pub fn insert(text: &TextDocument, line: u32, new: &str) -> Result<Edits, Text> {
    let of = text.lines().len();
    let line = usize::try_from(line).unwrap_or(usize::MAX);
    if new.is_empty() {
        return Err(t!("text-client-same"));
    }
    if line == 0 || line > of + 1 {
        return Err(t!("text-client-no-line", count = of));
    }
    let at = if line > of { text.len() } else { text.line_start(line - 1) };
    let ends_open = at > 0 && !text.slice(0..at).ends_with('\n');
    let new = if ends_open { format!("\n{new}") } else { new.to_owned() };
    Ok(vec![(at..at, new)])
}

/// The edits that tidy up `text`.
///
/// # Errors
///
/// Why there are none.
pub fn tidy(text: &TextDocument, kind: Kind, indent: Indent) -> Result<Edits, Text> {
    let edits = text_checks::tidy(&text.to_string(), kind.checked(), as_checked(indent));
    match edits {
        Ok(edits) if edits.is_empty() => Err(t!("text-tidy-already")),
        Ok(edits) => Ok(edits),
        Err(why) => Err(said(why.id(), Vec::new())),
    }
}

/// The level of indentation as the checks have it.
pub fn as_checked(indent: Indent) -> text_checks::Indent {
    match indent {
        Indent::Spaces(count) => text_checks::Indent::Spaces(count),
        Indent::Tabs => text_checks::Indent::Tab,
    }
}

/// The lines of `text` that `edits` change, before and after.
pub fn hunks(text: &TextDocument, edits: &Edits) -> Vec<Hunk> {
    let mut hunks: Vec<Hunk> = Vec::new();
    let mut shift = 0_isize;
    let mut edits = edits.iter().peekable();
    while let Some((range, new)) = edits.next() {
        let first = text.line_of(range.start);
        let start = text.line_start(first);
        let mut last = text.line_of(range.end);
        let mut after = format!("{}{new}", text.slice(start..range.start));
        let mut at = range.end;
        while let Some((range, new)) = edits.next_if(|(range, _)| text.line_of(range.start) <= last)
        {
            after.push_str(&text.slice(at..range.start));
            after.push_str(new);
            (at, last) = (range.end, text.line_of(range.end));
        }
        let end = text.line_start(last) + text.line(last).unwrap_or_default().len();
        after.push_str(&text.slice(at..end));
        let before = text.slice(start..end);
        let (mut before, mut after) = (lines(&before), lines(&after));
        let is = first.saturating_add_signed(shift);
        shift += after.len().cast_signed() - before.len().cast_signed();
        // What stays as it is around them.
        while before.last().is_some() && before.last() == after.last() {
            before.pop();
            after.pop();
        }
        let same = before.iter().zip(&after).take_while(|(before, after)| before == after).count();
        before.drain(..same);
        after.drain(..same);
        let hunk = Hunk { was: first + same, is: is + same, before, after };
        match hunks.last_mut() {
            Some(above) if above.was + above.before.len() == hunk.was => {
                above.before.extend(hunk.before);
                above.after.extend(hunk.after);
            }
            _ => hunks.push(hunk),
        }
    }
    hunks
}

fn lines(text: &str) -> Vec<String> {
    text.split_inclusive('\n').map(str::to_owned).collect()
}

/// `hunks` for a card: each line with its number, and whether it goes or
/// comes. Lines that end in another way alone are there too.
pub fn shown(hunks: &[Hunk]) -> String {
    let mut shown = String::new();
    for hunk in hunks {
        for (sign, first, lines) in [('−', hunk.was, &hunk.before), ('+', hunk.is, &hunk.after)] {
            for (at, line) in lines.iter().enumerate() {
                let line = line.strip_suffix('\n').unwrap_or(line);
                let _ = writeln!(shown, "{sign} {} {line}", first + at + 1);
            }
        }
    }
    shown
}

#[cfg(test)]
mod tests {
    use dukui::{Edit, EditKind};

    use super::*;

    fn passage(old: &str, new: &str) -> Replacement {
        Replacement { old: old.into(), new: new.into() }
    }

    fn why(edits: Result<Edits, Text>) -> String {
        edits.unwrap_err().in_english().replace(['\u{2068}', '\u{2069}'], "")
    }

    #[test]
    fn a_passage_is_replaced_where_it_stands_once() {
        let text = TextDocument::from("one\ntwo\ntwo and a half\nthree\n");
        let edits = replace(&text, &[passage("three", "four"), passage("one", "1")]).unwrap();
        assert_eq!(edits, [(0..3, "1".to_owned()), (23..28, "four".to_owned())]);
        assert!(why(replace(&text, &[passage("two", "2")])).contains("more than once"));
        assert!(why(replace(&text, &[passage("five", "5")])).contains("Passage 1"));
        assert!(why(replace(&text, &[passage("", "5")])).contains("Passage 1"));
        let over = [passage("one\ntwo\nt", "x"), passage("two and", "y")];
        assert!(why(replace(&text, &over)).contains("overlap"));
        assert!(replace(&text, &[passage("one", "one")]).is_err());
        assert!(replace(&text, &[]).is_err());
    }

    #[test]
    fn text_goes_before_a_line_or_at_the_end() {
        let text = TextDocument::from("one\ntwo");
        assert_eq!(insert(&text, 1, "zero\n").unwrap(), [(0..0, "zero\n".to_owned())]);
        assert_eq!(insert(&text, 2, "x\n").unwrap(), [(4..4, "x\n".to_owned())]);
        assert_eq!(insert(&text, 3, "three\n").unwrap(), [(7..7, "\nthree\n".to_owned())]);
        assert!(insert(&text, 0, "x").is_err() && insert(&text, 4, "x").is_err());
    }

    #[test]
    fn a_card_has_the_lines_before_and_after() {
        let text = TextDocument::from("a = 1\nb = 2\nc = 3\nd = 4\ne = 5\n");
        let edits =
            replace(&text, &[passage("1", "0\nz = 9"), passage("3\nd", "4\nd"), passage("5", "6")]);
        let hunks = hunks(&text, &edits.unwrap());
        assert_eq!(
            shown(&hunks),
            "− 1 a = 1\n+ 1 a = 0\n+ 2 z = 9\n− 3 c = 3\n+ 4 c = 4\n− 5 e = 5\n+ 6 e = 6\n"
        );
        assert_eq!(super::super::lines_of(&hunks), 4);
    }

    #[test]
    fn a_card_shows_a_change_of_line_breaks_alone() {
        let text = TextDocument::from("a\r\nb");
        let breaks = hunks(&text, &replace(&text, &[passage("\r\n", "\n")]).unwrap());
        // The card writes what does not show in its own way.
        assert_eq!(shown(&breaks), "− 1 a\r\n+ 1 a\n");
        let last = hunks(&text, &insert(&text, 3, "\n").unwrap());
        assert_eq!(shown(&last), "− 2 b\n+ 2 b\n+ 3 \n");
    }

    #[test]
    fn the_numbers_after_are_those_of_the_text_that_comes_of_it() {
        let text = TextDocument::from("one\ntwo\nthree\nfour\n");
        let edits = replace(&text, &[passage("one\n", ""), passage("three", "3\n3")]).unwrap();
        let hunks = hunks(&text, &edits);
        let mut after = text.clone();
        after.apply(Edit::new(edits, EditKind::Replace, true)).unwrap();
        for hunk in hunks {
            for (at, line) in hunk.after.iter().enumerate() {
                assert_eq!(after.line(hunk.is + at).unwrap().trim_end(), line.trim_end());
            }
        }
    }
}
