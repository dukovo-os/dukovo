// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is wrong with the text: the findings of `text-checks`, in words,
//! and where they stand while the person goes on writing (design section 7).
//!
//! The window has [`run`] look at a copy of the text on another thread and
//! gives what it finds to [`Checks::came`]. A finding belongs to the text it
//! was made of: [`Checks::place`] says where that is now. A mistake that
//! appears in the line the person is typing in waits in [`Checks::is_held`]
//! until they leave the line or rest.
//!
//! The words are `text-checks.ftl`'s. A finding that shows as its ID has no
//! message there.

use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use dukui::prelude::*;
use dukui::{Edit, EditKind, TextDocument};
use text_checks::{Fact, Finding, Findings, Schema};

use crate::kinds::Kind;
use crate::window::EditorCommand;

/// What a check answered, and the revision of the text it looked at.
#[derive(Debug)]
pub struct Checked {
    /// The text's revision.
    pub revision: u64,
    /// What was found.
    pub findings: Findings,
}

/// Whether the text was looked at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
    /// Not since the file was opened.
    #[default]
    Never,
    /// It was, and what shows is what was found.
    Done,
}

/// The findings of one window's text.
#[derive(Default)]
pub struct Checks {
    found: Vec<Finding>,
    /// How many more there are than are listed.
    more: usize,
    /// The text they were found in.
    revision: u64,
    state: State,
    /// The findings that wait, by their places in `found`.
    held: Vec<usize>,
    /// Stops the check that runs.
    stop: Option<Arc<AtomicBool>>,
    marks: Option<Diagnostics<EditorCommand>>,
    /// What the program that reads the file said of it, and where in the
    /// text of `said_of`.
    said: Vec<(Range<usize>, Text)>,
    said_of: u64,
}

impl Drop for Checks {
    fn drop(&mut self) {
        self.end();
    }
}

impl Checks {
    /// What is found, in the text's order, without what waits.
    pub fn listed(&self) -> impl Iterator<Item = (usize, &Finding)> {
        self.found.iter().enumerate().filter(|(at, _)| !self.held.contains(at))
    }

    /// The finding with the number `at`.
    #[must_use]
    pub fn finding(&self, at: usize) -> Option<&Finding> {
        self.found.get(at)
    }

    /// How many findings there are beside those listed.
    #[must_use]
    pub fn more(&self) -> usize {
        self.more
    }

    /// How many of those listed are mistakes, and how many are not.
    #[must_use]
    pub fn counts(&self) -> (usize, usize) {
        let is_mistake = |finding: &Finding| finding.severity == text_checks::Severity::Mistake;
        let mistakes = self.listed().filter(|(_, finding)| is_mistake(finding)).count();
        (mistakes + self.said.len(), self.listed().count() - mistakes)
    }

    /// How many characters that do not show were found.
    #[must_use]
    pub fn hidden(&self) -> usize {
        self.found.iter().filter(|finding| is_hidden(finding)).count()
    }

    /// Where the first character that does not show is.
    #[must_use]
    pub fn first_hidden(&self, text: &TextDocument) -> Option<Range<usize>> {
        self.found
            .iter()
            .find(|finding| is_hidden(finding))
            .and_then(|finding| self.place(&finding.range, text))
    }

    /// The edit that takes out every character that does not show.
    #[must_use]
    pub fn without_hidden(&self, text: &TextDocument) -> Option<Edit> {
        let hidden = self.found.iter().filter(|finding| is_hidden(finding));
        let edits = hidden.filter_map(|finding| finding.fix.as_ref()).flat_map(|fix| &fix.edits);
        self.moved_edits(edits, text)
    }

    /// What the program that reads the file said of the text, and where that
    /// is by now.
    pub fn said_by_program(
        &self,
        text: &TextDocument,
    ) -> impl Iterator<Item = (Range<usize>, &Text)> {
        let since = text.edits_since(self.said_of);
        self.said
            .iter()
            .filter_map(move |(range, words)| Some((moved(range, since.as_ref()?)?, words)))
    }

    /// Takes in what the program that reads the file said of `text`, until
    /// that is another one.
    pub fn program_says(&mut self, mistakes: &[FileMistake], text: &TextDocument) {
        let place = |line: Option<u32>| {
            let line = line.map_or(0, |line| line.saturating_sub(1) as usize);
            let start = text.line_start(line);
            let line = text.line(text.line_of(start)).unwrap_or_default();
            start..start + line.trim_end_matches(['\n', '\r']).len()
        };
        let said = |mistake: &FileMistake| {
            (place(mistake.line), t!("text-program-says", words = mistake.words.clone()))
        };
        self.said = mistakes.iter().map(said).collect();
        self.said_of = text.revision();
        self.mark(text);
    }

    /// Whether the text was looked at.
    #[must_use]
    pub fn state(&self) -> State {
        self.state
    }

    /// Has the text looked at again, for one that is held to something else.
    pub fn look_again(&mut self) {
        self.end();
        self.state = State::Never;
    }

    /// The revision of the text that was looked at last.
    #[must_use]
    pub fn revision(&self) -> Option<u64> {
        (self.state == State::Done).then_some(self.revision)
    }

    /// Whether `revision` was looked at.
    #[must_use]
    pub fn is_of(&self, revision: u64) -> bool {
        self.state == State::Done && self.revision == revision
    }

    /// Whether something waits for the person to leave the line.
    #[must_use]
    pub fn is_held(&self) -> bool {
        !self.held.is_empty()
    }

    /// What the editor draws under the text.
    #[must_use]
    pub fn marks(&self) -> Option<&Diagnostics<EditorCommand>> {
        self.marks.as_ref()
    }

    /// A check is about to begin: ends the one before it. The answer says
    /// when the new one is to end.
    pub fn begin(&mut self) -> Arc<AtomicBool> {
        self.end();
        let stop = Arc::new(AtomicBool::new(false));
        self.stop = Some(Arc::clone(&stop));
        stop
    }

    /// Ends the check that runs, whose text is no longer the text.
    pub fn end(&mut self) {
        if let Some(stop) = self.stop.take() {
            stop.store(true, Ordering::Relaxed);
        }
    }

    /// Forgets everything, for a file that is not checked.
    pub fn clear(&mut self) {
        self.end();
        *self = Checks::default();
    }

    /// Takes in what was found in `text`. What is new in `typed_in`, a line
    /// counted from 0, waits.
    pub fn came(&mut self, checked: Checked, text: &TextDocument, typed_in: Option<usize>) {
        let known: Vec<_> = self.listed().map(|(_, finding)| finding.what.clone()).collect();
        self.stop = None;
        if checked.revision != self.said_of {
            self.said.clear();
        }
        self.revision = checked.revision;
        self.state = State::Done;
        self.more = checked.findings.more;
        self.found = checked.findings.listed;
        let on_line = |finding: &Finding| Some(text.line_of(finding.range.start)) == typed_in;
        let waits = |finding: &Finding| on_line(finding) && !known.contains(&finding.what);
        let numbered = self.found.iter().enumerate();
        self.held = numbered.filter(|(_, finding)| waits(finding)).map(|(at, _)| at).collect();
        self.mark(text);
    }

    /// Shows what waited.
    pub fn show_held(&mut self, text: &TextDocument) {
        self.held.clear();
        self.mark(text);
    }

    fn mark(&mut self, text: &TextDocument) {
        let marks = self.listed().filter_map(|(at, finding)| {
            let severity = match finding.severity {
                text_checks::Severity::Mistake => Severity::Mistake,
                text_checks::Severity::Advice => Severity::Warning,
                text_checks::Severity::Note => Severity::Note,
            };
            let place = self.place(&finding.range, text)?;
            let mark = Diagnostic::new(place, severity, words(finding));
            Some(if finding.fix.is_some() { mark.fix(EditorCommand::Mend(at)) } else { mark })
        });
        let said = self.said_by_program(text);
        let said = said.map(|(at, words)| Diagnostic::new(at, Severity::Mistake, words.clone()));
        let marks: Vec<_> = marks.chain(said).collect();
        self.marks = Some(Diagnostics::new(text, marks));
    }

    /// Where `range` of the text that was looked at is in `text`, unless it
    /// was changed itself.
    #[must_use]
    pub fn place(&self, range: &Range<usize>, text: &TextDocument) -> Option<Range<usize>> {
        moved(range, &text.edits_since(self.revision)?)
    }

    /// The edit that mends the finding with the number `at`, if its place
    /// is as it was.
    #[must_use]
    pub fn mending(&self, at: usize, text: &TextDocument) -> Option<Edit> {
        self.moved_edits(&self.finding(at)?.fix.as_ref()?.edits, text)
    }

    fn moved_edits<'a>(
        &self,
        edits: impl IntoIterator<Item = &'a (Range<usize>, String)>,
        text: &TextDocument,
    ) -> Option<Edit> {
        let since = text.edits_since(self.revision)?;
        let place =
            |(range, new): &(Range<usize>, String)| Some((moved(range, &since)?, new.clone()));
        let ranges: Option<Vec<_>> = edits.into_iter().map(place).collect();
        Some(Edit::new(ranges?, EditKind::Replace, true))
    }
}

fn is_hidden(finding: &Finding) -> bool {
    finding.what.id() == "hidden-character"
}

/// Where `range` is after `edits`, unless one of them changed it.
pub fn moved(range: &Range<usize>, edits: &[&Edit]) -> Option<Range<usize>> {
    let mut range = range.clone();
    for edit in edits {
        let (mut start, mut end) = (range.start, range.end);
        for (changed, new) in edit.ranges() {
            if changed.end <= range.start && *changed != range {
                start = start + new.len() - changed.len();
                end = end + new.len() - changed.len();
            } else if changed.start < range.end || *changed == range {
                return None;
            }
        }
        range = start..end;
    }
    Some(range)
}

/// Looks at `text` until `stop` is set.
#[must_use]
pub fn run(text: &TextDocument, kind: Kind, schema: Option<&Schema>, stop: &AtomicBool) -> Checked {
    let whole: String = text.chunks().collect();
    let findings =
        text_checks::check(&whole, kind.checked(), schema, &|| stop.load(Ordering::Relaxed));
    Checked { revision: text.revision(), findings }
}

/// What a finding is, in a sentence.
#[must_use]
pub fn words(finding: &Finding) -> Text {
    said(finding.what.id(), finding.what.facts())
}

/// What the button of a finding's fix says.
#[must_use]
pub fn fix_words(fix: &text_checks::Fix) -> Text {
    said(fix.what.id(), fix.what.facts())
}

/// The message `id` of the checks, with `facts` filled in.
#[must_use]
pub fn said(id: &'static str, facts: Vec<(&'static str, Fact<'_>)>) -> Text {
    let message = Text::message_in(id, entry(id));
    facts.into_iter().fold(message, |message, (name, fact)| match fact {
        Fact::Words(words) => message.arg(name, words),
        Fact::Number(number) => message.arg(name, i64::try_from(number).unwrap_or(i64::MAX)),
    })
}

/// The English entry of the message `id`: from its name to the next entry.
fn entry(id: &str) -> &'static str {
    let all = text_checks::MESSAGES;
    let named =
        |at: &usize| all[*at + 1..].strip_prefix(id).is_some_and(|rest| rest.starts_with(" ="));
    let Some(start) = all.match_indices('\n').map(|(at, _)| at).find(named) else { return "" };
    let entry = &all[start + 1..];
    let goes_on = |line: &str| line.starts_with([' ', '}']) || line.is_empty();
    let mut end = 0;
    for (at, line) in entry.split_inclusive('\n').enumerate() {
        if at > 0 && !goes_on(line.trim_end_matches('\n')) {
            break;
        }
        end += line.len();
    }
    entry[..end].trim_end()
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicBool;

    use dukui::{Edit, Text, TextDocument};

    use super::{Checked, Checks, fix_words, run, words};
    use crate::kinds::Kind;

    fn checked(text: &TextDocument, kind: Kind) -> Checked {
        run(text, kind, None, &AtomicBool::new(false))
    }

    /// The words without the marks that keep a value's direction apart.
    fn plain(words: &Text) -> String {
        words.in_english().replace(['\u{2068}', '\u{2069}'], "")
    }

    #[test]
    fn a_finding_and_its_fix_are_said_in_words() {
        let text = TextDocument::from("{\n  \"port\": 8080\n  \"name\": \"web\"\n}\n");
        let checked = checked(&text, Kind::Json);
        let finding = &checked.findings.listed[0];
        assert_eq!(plain(&words(finding)), "A comma is missing after “\"port\": 8080”.");
        assert_eq!(fix_words(finding.fix.as_ref().unwrap()).in_english(), "Add the comma");
        let mixed = TextDocument::from("a\r\nb\nc\n");
        let of_endings = self::checked(&mixed, Kind::Text);
        assert_eq!(
            plain(&words(&of_endings.findings.listed[0])),
            "Line endings differ: 1 line ends in another way than the rest."
        );
    }

    #[test]
    fn a_mistake_is_mended_where_it_is_after_text_before_it_changed() {
        let mut text = TextDocument::from("[1, 2,]\n");
        let mut checks = Checks::default();
        checks.came(checked(&text, Kind::Json), &text, None);
        text.apply(Edit::replace(0..0, "\n\n")).unwrap();
        let mending = checks.mending(0, &text).unwrap();
        text.apply(mending).unwrap();
        assert_eq!(text.to_string(), "\n\n[1, 2]\n");
        assert!(checks.mending(0, &text).is_none(), "it is mended");
    }

    #[test]
    fn a_new_mistake_in_the_line_typed_in_waits_and_one_that_was_there_does_not() {
        let text = TextDocument::from("a = 1\nb = \n");
        let mut checks = Checks::default();
        checks.came(checked(&text, Kind::Toml), &text, Some(1));
        assert_eq!((checks.counts(), checks.is_held()), ((0, 0), true));
        checks.show_held(&text);
        assert_eq!(checks.counts(), (1, 0));
        checks.came(checked(&text, Kind::Toml), &text, Some(1));
        assert_eq!(checks.counts(), (1, 0));
    }
}
