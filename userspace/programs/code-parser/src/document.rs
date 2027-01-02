// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A text with its tree, which is brought up to date in slices of time.
//!
//! A parse reads the text as it was when it began, and goes on where it
//! stopped. Edits that come while it is not done wait: the finished tree is
//! told of them, and the next parse reads only what they changed. So typing
//! in a large text whose first parse takes seconds does not start it over.
//!
//! tree-sitter looks at all the parts of the top of a tree again after each
//! edit, so in a large text even that takes longer than a key should. Until
//! it is done [`Document::early_colors`] tells what is nearly always right:
//! the tree as it was, moved, and the function or object that is edited
//! read for itself ([`crate::island`]).

use std::cmp::Reverse;
use std::ops::Range;
use std::time::{Duration, Instant};

use dukui_code_protocol::{Around, Language, Malformed, Names, Replace, Span, Structure};
use tree_sitter::{InputEdit, ParseOptions, Parser, Tree};

use crate::around::around;
use crate::colors::{By, colors, go_on};
use crate::folds::folds;
use crate::island::Island;
use crate::names::names;
use crate::structure::{errors, structure};
use crate::syntax::{Queries, Syntax};
use crate::text::Text;
use crate::walk::Untold;

/// How long one parse may work in all. The largest text that an honest app
/// sends takes a few seconds on a slow computer.
pub const PARSE_MAX: Duration = Duration::from_secs(30);

/// How many edits wait for a parse. With more the text is read from the
/// start, which costs less memory and not much more time.
const LATER_MAX: usize = 1 << 16;

/// How many places that were edited are told apart. With more there are no
/// early colors: that was no hand.
const TOUCHED_MAX: usize = 32;

/// How far the tree of a text is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Progress {
    /// It is up to date.
    Done,
    /// There is more to do.
    Unfinished,
    /// A parse took longer than [`PARSE_MAX`]. The text gets no tree.
    TooSlow,
}

/// A text, and the tree of it.
pub struct Document {
    /// None for a language without a grammar.
    syntax: Option<Syntax>,
    revision: u64,
    text: Text,
    /// None for a text that is not read as a whole: a log, one with more
    /// lines than the grammar can count, or one too large.
    parser: Option<Parser>,
    /// The last tree that was finished, told of every edit since.
    tree: Option<Tree>,
    /// Whether that is the tree of the text.
    is_read: bool,
    /// The parse that has begun.
    reading: Option<Reading>,
    /// Where the text was edited since the tree was read.
    touched: Touched,
}

/// A parse that has begun and is not done.
struct Reading {
    text: Text,
    /// The tree that it began with.
    before: Option<Tree>,
    /// What changed since.
    later: Vec<InputEdit>,
    spent: Duration,
}

impl Document {
    /// A text that was not read yet.
    #[must_use]
    pub fn new(text: Text, revision: u64, language: Language) -> Document {
        let syntax = Syntax::of(language);
        let counts = |syntax: &Syntax| text.lines() <= syntax.lines_max();
        let parser = syntax.filter(counts).and_then(|syntax| {
            let mut parser = Parser::new();
            parser.set_language(&syntax.grammar()).ok()?;
            Some(parser)
        });
        Document {
            syntax,
            revision,
            text,
            is_read: parser.is_none(),
            parser,
            tree: None,
            reading: None,
            touched: Touched::default(),
        }
    }

    /// The text as it is.
    #[must_use]
    pub fn text(&self) -> &Text {
        &self.text
    }

    /// The number that the app gave the state it is in.
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Whether its tree is up to date.
    #[must_use]
    pub fn is_read(&self) -> bool {
        self.is_read
    }

    /// Its tree as text, if it is up to date: for tests.
    #[must_use]
    pub fn tree_text(&self) -> Option<String> {
        self.tree.as_ref().filter(|_| self.is_read).map(|tree| tree.root_node().to_sexp())
    }

    /// About how much memory its tree takes.
    #[must_use]
    pub fn weight(&self) -> usize {
        let syntax = self.syntax.filter(|_| self.parser.is_some());
        syntax.map_or(0, |syntax| self.text.len().saturating_mul(syntax.weight()))
    }

    /// Lets go of the tree. From here on the part that shows is read alone,
    /// each time, and nothing can be folded.
    pub fn read_by_parts(&mut self) {
        (self.parser, self.tree, self.reading) = (None, None, None);
        self.is_read = true;
    }

    /// Changes the text, which is in the state `revision` then.
    ///
    /// # Errors
    ///
    /// [`Malformed`], and nothing changes, for an edit of another text.
    pub fn edit(&mut self, parts: &[Replace<'_>], revision: u64) -> Result<(), Malformed> {
        let edits = self.text.replace(parts)?;
        self.revision = revision;
        if self.syntax.is_some_and(|syntax| self.text.lines() > syntax.lines_max()) {
            self.read_by_parts();
        }
        if self.parser.is_none() {
            return Ok(());
        }
        self.is_read = false;
        for edit in &edits {
            self.touched.tell(edit);
            if let Some(tree) = &mut self.tree {
                tree.edit(edit);
            }
        }
        if let Some(reading) = &mut self.reading {
            reading.later.extend(edits);
            if reading.later.len() > LATER_MAX {
                let spent = reading.spent;
                self.tree = None;
                self.begin(spent);
            }
        }
        Ok(())
    }

    /// Begins to read the text as it is.
    fn begin(&mut self, spent: Duration) {
        if let Some(parser) = &mut self.parser {
            parser.reset();
        }
        self.touched.known = self.touched.ranges.len();
        let (text, before) = (self.text.clone(), self.tree.clone());
        self.reading = Some(Reading { text, before, later: Vec::new(), spent });
    }

    /// Reads on until the tree is up to date, but not after `until`.
    pub fn read_on(&mut self, until: Instant) -> Progress {
        while !self.is_read {
            if self.reading.is_none() {
                self.begin(Duration::ZERO);
            }
            let (Some(parser), Some(reading)) = (&mut self.parser, &mut self.reading) else {
                break;
            };
            let began = Instant::now();
            let text = &reading.text;
            let mut from = |at: usize, _| text.rest(at);
            let mut in_time = |_: &_| go_on(until);
            let options = ParseOptions::new().progress_callback(&mut in_time);
            let tree = parser.parse_with_options(&mut from, reading.before.as_ref(), Some(options));
            reading.spent += began.elapsed();
            if reading.spent > PARSE_MAX {
                return Progress::TooSlow;
            }
            let Some(mut tree) = tree else { return Progress::Unfinished };
            reading.later.iter().for_each(|edit| tree.edit(edit));
            self.is_read = reading.later.is_empty();
            self.tree = Some(tree);
            self.reading = None;
            if self.is_read {
                self.touched = Touched::default();
            } else {
                self.touched.forget_known();
            }
        }
        Progress::Done
    }

    /// Reads to the end, as long as that takes: for tests and measurements.
    pub fn finish(&mut self) {
        while self.read_on(Instant::now() + PARSE_MAX) == Progress::Unfinished {}
    }

    /// What the words in `range` are, and how much of it was looked at by
    /// `until`; see [`crate::colors`]. The text is read.
    #[must_use]
    pub fn colors(
        &self,
        range: Range<usize>,
        queries: &Queries,
        until: Instant,
    ) -> (Range<usize>, Vec<Span>) {
        let by = match (self.syntax, &self.tree) {
            (None, _) => By::Log,
            (Some(syntax), Some(tree)) => By::Tree(syntax, tree, &[]),
            (Some(syntax), None) => By::Parts(syntax),
        };
        colors(&self.text, &by, range, queries, until)
    }

    /// The same while the text is still read, by what is near at hand; none
    /// when that would be a guess, as after a quote that nothing closes.
    #[must_use]
    pub fn early_colors(
        &self,
        range: Range<usize>,
        queries: &Queries,
        until: Instant,
    ) -> Option<(Range<usize>, Vec<Span>)> {
        let (syntax, tree) = (self.syntax?, self.tree.as_ref()?);
        let mut islands: Vec<Island> = Vec::new();
        for touched in self.touched.within(&range)? {
            if !islands.iter().any(|island| holds(&island.range, touched)) {
                islands.push(Island::around(touched, &self.text, tree, syntax, until)?);
            }
        }
        // One may lie in another that was found later.
        islands.sort_by_key(|island| (island.range.start, Reverse(island.range.end)));
        islands.dedup_by(|inner, outer| holds(&outer.range, &inner.range));
        Some(colors(&self.text, &By::Tree(syntax, tree, &islands), range, queries, until))
    }

    /// What can be folded; none when `stops` said to stop.
    #[must_use]
    pub fn folds(&self, stops: &mut dyn FnMut() -> bool) -> Option<Vec<Range<usize>>> {
        match (self.syntax, &self.tree) {
            (Some(syntax), Some(tree)) => folds(&self.text, tree, syntax, stops),
            _ => Some(Vec::new()),
        }
    }

    /// The lists of the text, and how many errors it has. The text is read.
    ///
    /// # Errors
    ///
    /// [`Untold`], when `stops` says to stop or there is no answer.
    pub fn structure(&self, stops: &mut dyn FnMut() -> bool) -> Result<Structure, Untold> {
        let (syntax, tree) = self.whole()?;
        structure(&self.text, tree, syntax, stops)
    }

    /// The names of the text, which is read.
    ///
    /// # Errors
    ///
    /// As [`Document::structure`].
    pub fn names(&self, stops: &mut dyn FnMut() -> bool) -> Result<Names, Untold> {
        let (syntax, tree) = self.whole()?;
        names(&self.text, tree, syntax, stops)
    }

    /// How many errors the text has, which is read.
    ///
    /// # Errors
    ///
    /// As [`Document::structure`].
    pub fn errors(&self, stops: &mut dyn FnMut() -> bool) -> Result<usize, Untold> {
        errors(self.whole()?.1, stops)
    }

    fn whole(&self) -> Result<(Syntax, &Tree), Untold> {
        self.syntax.zip(self.tree.as_ref()).ok_or(Untold::TooMuch)
    }

    /// What is around `range`.
    #[must_use]
    pub fn around(&self, range: &Range<usize>) -> Around {
        self.tree.as_ref().map_or_else(Around::default, |tree| around(tree, range))
    }
}

/// Whether `inner` is in `outer`.
fn holds(outer: &Range<usize>, inner: &Range<usize>) -> bool {
    outer.start <= inner.start && inner.end <= outer.end
}

/// The places of a text that were edited.
#[derive(Default)]
struct Touched {
    /// Where they are in the text as it is.
    ranges: Vec<Range<usize>>,
    /// How many of them the parse knows that has begun.
    known: usize,
    has_more: bool,
}

impl Touched {
    fn tell(&mut self, edit: &InputEdit) {
        let mut is_in_one = false;
        for (number, range) in self.ranges.iter_mut().enumerate() {
            if range.start > edit.old_end_byte {
                range.start = range.start - edit.old_end_byte + edit.new_end_byte;
                range.end = range.end - edit.old_end_byte + edit.new_end_byte;
            } else if range.end >= edit.start_byte {
                range.start = range.start.min(edit.start_byte);
                range.end =
                    range.end.max(edit.old_end_byte) - edit.old_end_byte + edit.new_end_byte;
                is_in_one |= number >= self.known;
            }
        }
        if is_in_one {
            return;
        }
        if self.ranges.len() < TOUCHED_MAX {
            self.ranges.push(edit.start_byte..edit.new_end_byte);
        } else {
            self.has_more = true;
        }
    }

    /// The tree is that of the text when the parse began.
    fn forget_known(&mut self) {
        self.ranges.drain(..self.known);
        self.known = 0;
    }

    /// Those that `shown` has something of; none when there are too many.
    fn within(&self, shown: &Range<usize>) -> Option<impl Iterator<Item = &Range<usize>>> {
        let shows = |range: &&Range<usize>| range.start <= shown.end && range.end >= shown.start;
        (!self.has_more).then(|| self.ranges.iter().filter(shows))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const IN_TIME: Duration = Duration::from_secs(60);

    fn part(range: Range<usize>, text: &str) -> Replace<'_> {
        Replace { range, text }
    }

    /// A text that was read, and then edited.
    fn edited(language: Language, text: &str, range: Range<usize>, new: &str) -> Document {
        let mut document = Document::new(text.into(), 1, language);
        document.finish();
        document.edit(&[part(range, new)], 2).unwrap();
        document
    }

    #[test]
    fn early_colors_are_those_that_come_later() {
        let queries = Queries::default();
        let until = Instant::now() + IN_TIME;
        let json = r#"[{"a": 1}, {"b": [2, "c"]}, {"d": true}]"#;
        let rust = "struct A;\n\nimpl A {\n    fn a() -> u8 {\n        1\n    }\n}\n";
        for (language, text, range, new) in [
            (Language::Json, json, 18..18, "7, "),
            (Language::Json, json, 13..13, "long "),
            (Language::Json, json, 17..25, "null"),
            (Language::Rust, rust, 47..48, "a(\"b\", 'c')"),
            (Language::Rust, rust, 27..28, "name"),
        ] {
            let mut document = edited(language, text, range, new);
            let all = 0..document.text().len();
            let early = document.early_colors(all.clone(), &queries, until).expect(new);
            document.finish();
            assert_eq!(early, document.colors(all, &queries, until), "{new}");
        }
    }

    #[test]
    fn what_changes_all_that_follows_has_no_early_colors() {
        let queries = Queries::default();
        let until = Instant::now() + IN_TIME;
        let json = r#"[{"a": 1}, {"b": "c"}]"#;
        // A quote, a bracket, and a place beside everything.
        for (range, new) in [(13..13, "\""), (7..8, "["), (0..0, " ")] {
            let document = edited(Language::Json, json, range, new);
            assert_eq!(document.early_colors(0..json.len(), &queries, until), None, "{new}");
        }
        // What is edited elsewhere does not matter.
        let document = edited(Language::Json, json, 13..13, "\"");
        assert!(document.early_colors(0..8, &queries, until).is_some());
    }

    #[test]
    fn a_text_with_more_lines_than_the_grammar_counts_is_read_where_it_shows() {
        let (queries, until) = (Queries::default(), Instant::now() + IN_TIME);
        let text = "a:\n  b: 1\n".repeat(15_999);
        let line = "c: 2\n";
        let mut document = edited(Language::Yaml, &text, 0..0, line);
        document.finish();
        assert!(document.tree_text().is_some());
        for revision in 0..3 {
            document.edit(&[part(0..0, line)], revision).unwrap();
        }
        assert_eq!((document.is_read(), document.tree_text()), (true, None));
        let shown = 115..121;
        let (_, spans) = document.colors(shown, &queries, until);
        let tokens: Vec<_> = spans.iter().map(|span| span.token.name()).collect();
        assert_eq!(tokens, ["key", "punctuation", "number", "key"]);
    }

    #[test]
    fn places_that_were_touched_move_and_are_forgotten_once_read() {
        let mut touched = Touched::default();
        let tell = |touched: &mut Touched, start_byte, old_end_byte, new_end_byte| {
            touched.tell(&InputEdit {
                start_byte,
                old_end_byte,
                new_end_byte,
                ..Text::default().edit(&part(0..0, ""))
            });
        };
        tell(&mut touched, 10, 10, 11);
        tell(&mut touched, 11, 11, 12);
        assert_eq!(touched.ranges, [Range { start: 10, end: 12 }]);
        touched.known = 1;
        tell(&mut touched, 2, 5, 3);
        tell(&mut touched, 10, 10, 11);
        assert_eq!(touched.ranges, [8..11, 2..3, 10..11]);
        touched.forget_known();
        assert_eq!(touched.ranges, [2..3, 10..11]);
        assert_eq!(touched.within(&(5..9)).unwrap().count(), 0);
        for at in 1..=TOUCHED_MAX {
            tell(&mut touched, 100 * at, 100 * at, 100 * at + 1);
        }
        assert!(touched.within(&(5..9)).is_none());
    }

    #[test]
    fn a_text_with_more_edits_than_wait_is_read_from_the_start() {
        let text = "[1, 2, 3]\n".repeat(2000);
        let mut document = Document::new(text.as_str().into(), 0, Language::Json);
        document.read_on(Instant::now());
        let parts: Vec<Replace<'_>> =
            (0..2000).map(|line| part(10 * line..10 * line, " ")).collect();
        for revision in 0..40 {
            document.edit(&parts, revision).unwrap();
        }
        assert!(document.reading.as_ref().unwrap().later.len() <= LATER_MAX);
        document.finish();
        let mut fresh = Document::new(document.text().clone(), 0, Language::Json);
        fresh.finish();
        assert_eq!(document.tree_text(), fresh.tree_text());
    }
}
