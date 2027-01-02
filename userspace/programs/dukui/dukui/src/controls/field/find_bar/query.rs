// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the person looks for, made into a pattern to search with.
//!
//! Words are a pattern too, one with no signs in it, so there is one search.
//! Patterns are Rust's: a search takes time in step with the text whatever
//! the pattern, and one that would grow past [`LARGEST`] is refused.
//! [`Wrong`] says what is not right with a pattern in the person's words;
//! when it points at the wrong letter, look at [`wrong`].
//!
//! A pattern whose matches can be of any length comes with a second one,
//! for a part of a document ([`cut`]): a match that reaches the part's end
//! with it may go on past there.

use regex_automata::meta::Regex;
use regex_automata::util::syntax;
use regex_syntax::ast::ErrorKind as Shape;
use regex_syntax::hir::{Hir, HirKind, Look, Repetition};
use regex_syntax::{Error, ParserBuilder};

use crate::Text;

/// The most memory one pattern is compiled into, in bytes: far more than
/// one written by hand takes, and less than `(\w{1000}){1000}` would.
const LARGEST: usize = 10 << 20;

/// How deep the groups of a pattern go: each level takes some of the stack.
const DEEPEST: u32 = 100;

/// What is looked for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::controls) struct Query {
    pub(in crate::controls) words: String,
    /// Whether capital letters count.
    pub(in crate::controls) case: bool,
    /// Whether only whole words are found.
    pub(in crate::controls) whole: bool,
    /// Whether `words` is a pattern.
    pub(in crate::controls) pattern: bool,
}

/// What is not right with a pattern.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::controls) struct Wrong {
    /// The message that says so.
    pub(super) message: &'static str,
    /// Which letter it is at, counted from 1.
    pub(super) letter: Option<usize>,
}

impl Wrong {
    pub(super) fn text(&self) -> Text {
        let text = Text::message(self.message);
        match self.letter {
            Some(letter) => text.arg("letter", letter as f64),
            None => text,
        }
    }
}

/// A pattern to search with.
#[derive(Clone, Debug)]
pub(in crate::controls) struct Pattern {
    pub(in crate::controls) regex: Regex,
    pub(super) longest: Longest,
}

/// How long the matches of a pattern can be.
#[derive(Clone, Debug)]
pub(super) enum Longest {
    /// This many bytes.
    Bytes(usize),
    /// Any length. The pattern finds what the other does in a part of a
    /// text, and where a match has begun at the part's end and is not over,
    /// it finds that one, up to there.
    Any(Regex),
}

impl Query {
    /// The pattern to search with.
    pub(in crate::controls) fn compile(&self) -> Result<Pattern, Wrong> {
        let written =
            if self.pattern { self.words.clone() } else { regex_syntax::escape(&self.words) };
        let mut hir = ParserBuilder::new()
            .nest_limit(DEEPEST)
            .case_insensitive(!self.case)
            .multi_line(true)
            .crlf(true)
            .build()
            .parse(&written)
            .map_err(|error| wrong(&written, &error))?;
        if self.whole {
            let edge = Hir::look;
            hir = Hir::concat(vec![
                edge(Look::WordStartHalfUnicode),
                hir,
                edge(Look::WordEndHalfUnicode),
            ]);
        }
        let longest = match hir.properties().maximum_len() {
            Some(bytes) => Longest::Bytes(bytes),
            None => Longest::Any(regex_of(&cut(&hir))?),
        };
        Ok(Pattern { regex: regex_of(&hir)?, longest })
    }
}

fn regex_of(hir: &Hir) -> Result<Regex, Wrong> {
    let config = Regex::config().nfa_size_limit(Some(LARGEST)).onepass_size_limit(Some(LARGEST));
    Regex::builder()
        .configure(config)
        .syntax(syntax::Config::new())
        .build_from_hir(hir)
        .map_err(|_| Wrong { message: "dukui-find-too-large", letter: None })
}

/// `hir` for a text that may go on: each letter and each place it asks for
/// is also there at the text's end. A match begun there goes on in this way
/// to its own end, in the order in which `hir` prefers one to another.
fn cut(hir: &Hir) -> Hir {
    let or_end = |hir: Hir| Hir::alternation(vec![hir, Hir::look(Look::End)]);
    match hir.kind() {
        HirKind::Empty => Hir::empty(),
        HirKind::Look(_) | HirKind::Class(_) => or_end(hir.clone()),
        // The text is cut between two letters.
        HirKind::Literal(literal) => match std::str::from_utf8(&literal.0) {
            Ok(text) => {
                let letters =
                    text.chars().map(|letter| Hir::literal(letter.to_string().into_bytes()));
                Hir::concat(letters.map(or_end).collect())
            }
            Err(_) => or_end(hir.clone()),
        },
        HirKind::Repetition(times) => {
            Hir::repetition(Repetition { sub: Box::new(cut(&times.sub)), ..times.clone() })
        }
        HirKind::Capture(group) => cut(&group.sub),
        HirKind::Alternation(ways) => Hir::alternation(ways.iter().map(cut).collect()),
        HirKind::Concat(parts) => Hir::concat(parts.iter().map(cut).collect()),
    }
}

/// What `error` says of the pattern `written`, and where.
fn wrong(written: &str, error: &Error) -> Wrong {
    let (message, start) = match error {
        Error::Parse(error) => {
            let message = match error.kind() {
                Shape::GroupUnclosed | Shape::ClassUnclosed => "dukui-find-never-closed",
                Shape::GroupUnopened => "dukui-find-never-opened",
                Shape::RepetitionMissing => "dukui-find-nothing-to-repeat",
                Shape::RepetitionCountUnclosed
                | Shape::RepetitionCountDecimalEmpty
                | Shape::RepetitionCountInvalid
                | Shape::DecimalEmpty
                | Shape::DecimalInvalid => "dukui-find-wrong-count",
                Shape::EscapeUnexpectedEof => "dukui-find-nothing-after-backslash",
                Shape::EscapeUnrecognized | Shape::ClassEscapeInvalid => {
                    "dukui-find-backslash-unknown"
                }
                Shape::ClassRangeInvalid | Shape::ClassRangeLiteral => "dukui-find-wrong-range",
                Shape::UnsupportedLookAround | Shape::UnsupportedBackreference => {
                    "dukui-find-no-looking-back"
                }
                Shape::NestLimitExceeded(_) => "dukui-find-too-large",
                _ => "dukui-find-wrong-here",
            };
            (message, error.span().start.offset)
        }
        Error::Translate(error) => ("dukui-find-wrong-here", error.span().start.offset),
        _ => return Wrong { message: "dukui-find-too-large", letter: None },
    };
    let before = written.get(..start).map_or(0, |before| before.chars().count());
    Wrong { message, letter: Some(before + 1) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wrong_of(pattern: &str) -> (&'static str, Option<usize>) {
        let query = Query { words: pattern.to_owned(), pattern: true, ..Query::default() };
        let wrong = query.compile().expect_err("the pattern is not right");
        (wrong.message, wrong.letter)
    }

    #[test]
    fn a_wrong_pattern_says_what_and_at_which_letter() {
        assert_eq!(wrong_of(r"port = (\d+"), ("dukui-find-never-closed", Some(8)));
        assert_eq!(wrong_of("ä)"), ("dukui-find-never-opened", Some(2)), "letters, not bytes");
        assert_eq!(wrong_of("[a-"), ("dukui-find-never-closed", Some(1)));
        assert_eq!(wrong_of("*"), ("dukui-find-nothing-to-repeat", Some(1)));
        assert_eq!(wrong_of("a{3"), ("dukui-find-wrong-count", Some(2)));
        assert_eq!(wrong_of("a\\"), ("dukui-find-nothing-after-backslash", Some(2)));
        assert_eq!(wrong_of("[z-a]"), ("dukui-find-wrong-range", Some(2)));
        assert_eq!(wrong_of(r"\p{Klingon}"), ("dukui-find-wrong-here", Some(1)));
        assert_eq!(wrong_of("a(?=b)"), ("dukui-find-no-looking-back", Some(2)));
        assert_eq!(wrong_of(r"(\w{1000}){1000}"), ("dukui-find-too-large", None));
        let deep = "(".repeat(10_000) + &")".repeat(10_000);
        assert_eq!(wrong_of(&deep).0, "dukui-find-too-large");
    }

    #[test]
    fn words_have_no_signs() {
        let query = Query { words: "a.b*(".to_owned(), ..Query::default() };
        let regex = query.compile().expect("words are always right").regex;
        assert!(regex.is_match("x A.B*( y") && !regex.is_match("axb"));
    }

    #[test]
    fn whole_words_may_start_with_a_sign() {
        let query = Query { words: "$fee".to_owned(), whole: true, ..Query::default() };
        let regex = query.compile().expect("words are always right").regex;
        assert!(regex.is_match("a $fee.") && !regex.is_match("$feet"));
    }

    #[test]
    fn a_match_that_is_not_over_at_the_end_is_found_up_to_there() {
        for (pattern, text, found) in [
            ("\"[^\"]*\"", "a \"b\" c \"d", [2..5, 8..10]),
            ("\"[^\"]*\"|\"", "a \"b\" c \"d", [2..5, 8..10]),
            ("a+", "aba", [0..1, 2..3]),
            ("a+", "ab", [0..1, 2..2]),
            ("[^y]*?x", "axb", [0..2, 2..3]),
            ("zwölf.*drei", "zwölf drei\nzw", [0..11, 12..14]),
            ("(ab|cde)*f{2,}", "affcdeabcd", [1..3, 3..10]),
            (r"x\b.*?y", "x yax", [0..3, 4..5]),
            ("x{0}ba*", "baab", [0..3, 3..4]),
        ] {
            let query = Query { words: pattern.to_owned(), pattern: true, ..Query::default() };
            let Longest::Any(cut) = query.compile().expect("the pattern is right").longest else {
                panic!("{pattern} has matches of any length")
            };
            let all: Vec<_> = cut.find_iter(text).map(|found| found.range()).take(2).collect();
            assert_eq!(all, found, "{pattern} in {text:?}");
        }
    }

    #[test]
    fn a_pattern_knows_how_long_a_match_can_be() {
        let query = Query { words: "a{3}|bcdé".to_owned(), pattern: true, ..Query::default() };
        let longest = query.compile().expect("the pattern is right").longest;
        assert!(matches!(longest, Longest::Bytes(5)), "{longest:?}");
    }
}
