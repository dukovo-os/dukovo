// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a check finds: where, how grave, what, and how to mend it; and the
//! list that keeps [`LISTED_MAX`] of them in the text's order, the gravest
//! before the rest, and counts the others.

use std::ops::Range;

use crate::what::{FixKind, What};

/// The most findings a check lists. A file with more is wrong in a way that
/// the first hundred show.
pub const LISTED_MAX: usize = 100;

/// The most changes one fix makes. A fix of the whole file, such as the one
/// that makes all line endings the same, is left out where it would take
/// more: each change takes memory, and a file of a hundred megabytes can want
/// fifty million.
pub(crate) const EDITS_MAX: usize = 100_000;

/// How grave a finding is, the gravest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    /// The program that reads the file refuses it.
    Mistake,
    /// The file is read, but likely not as it was meant.
    Advice,
    /// Worth knowing and nothing to mend for its own sake.
    Note,
}

/// One thing a check found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    /// The bytes it is about, on character boundaries. Empty only for an
    /// empty text.
    pub range: Range<usize>,
    /// How grave it is.
    pub severity: Severity,
    /// What it is, with the facts that its sentence names.
    pub what: What,
    /// A second place that belongs to it, such as the bracket that was never
    /// closed.
    pub also: Option<Range<usize>>,
    /// How to mend it, where that is sure.
    pub fix: Option<Fix>,
}

/// A way to mend a finding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fix {
    /// What it does, for the button's words.
    pub what: FixKind,
    /// The changes, in the text's order and apart from each other: each
    /// range's bytes are replaced by the string.
    pub edits: Vec<(Range<usize>, String)>,
}

impl Fix {
    pub(crate) fn one(what: FixKind, range: Range<usize>, with: impl Into<String>) -> Fix {
        Fix { what, edits: vec![(range, with.into())] }
    }
}

/// What a check of a whole text found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Findings {
    /// The findings in the text's order, at most [`LISTED_MAX`]. Where there
    /// are more, mistakes are kept before advice and advice before notes, so
    /// a file with a mistake always lists one.
    pub listed: Vec<Finding>,
    /// How many more there are.
    pub more: usize,
    /// The check was told to stop before it had read the whole text, so the
    /// list is not the whole answer.
    pub stopped: bool,
}

impl Finding {
    /// A finding with no second place and no fix.
    pub(crate) fn new(range: Range<usize>, severity: Severity, what: What) -> Finding {
        Finding { range, severity, what, also: None, fix: None }
    }

    pub(crate) fn mistake(range: Range<usize>, what: What) -> Finding {
        Finding::new(range, Severity::Mistake, what)
    }

    pub(crate) fn advice(range: Range<usize>, what: What) -> Finding {
        Finding::new(range, Severity::Advice, what)
    }

    pub(crate) fn also(mut self, range: Range<usize>) -> Finding {
        self.also = Some(range);
        self
    }

    pub(crate) fn fixed_by(mut self, fix: Fix) -> Finding {
        self.fix = Some(fix);
        self
    }
}

/// The findings while a check gathers them. The readers add in any order.
#[derive(Debug, Default)]
pub(crate) struct Report {
    found: Vec<Finding>,
    dropped: usize,
}

impl Report {
    pub(crate) fn add(&mut self, finding: Finding) {
        self.found.push(finding);
        // A text can be wrong at every byte: what cannot be among those that
        // are listed is counted and let go of.
        if self.found.len() >= 4 * LISTED_MAX {
            self.shorten();
        }
    }

    fn shorten(&mut self) {
        self.found.sort_by_key(|f| (f.severity, f.range.start, f.range.end));
        if self.found.len() > LISTED_MAX {
            self.dropped += self.found.len() - LISTED_MAX;
            self.found.truncate(LISTED_MAX);
        }
    }

    /// Takes back the findings that `keep` refuses.
    pub(crate) fn retain(&mut self, keep: impl FnMut(&Finding) -> bool) {
        self.found.retain(keep);
    }

    pub(crate) fn found(&self) -> &[Finding] {
        &self.found
    }

    pub(crate) fn finish(mut self, text: &str, stopped: bool) -> Findings {
        self.shorten();
        self.found.sort_by_key(|finding| (finding.range.start, finding.range.end));
        for finding in &mut self.found {
            finding.range = marked(text, finding.range.clone());
            finding.also = finding.also.take().map(|also| marked(text, also));
        }
        Findings { listed: self.found, more: self.dropped, stopped }
    }
}

/// `range` as it can be shown: within the text, on character boundaries, and
/// never empty. An empty one takes the character after it, or at the end of
/// the text the one before it.
pub(crate) fn marked(text: &str, range: Range<usize>) -> Range<usize> {
    let mut start = text.floor_char_boundary(range.start);
    let mut end = text.ceil_char_boundary(range.end.max(start));
    if start == end {
        if let Some(next) = text[end..].chars().next() {
            end += next.len_utf8();
        } else if let Some(last) = text[..start].chars().next_back() {
            start -= last.len_utf8();
        }
    }
    start..end
}
