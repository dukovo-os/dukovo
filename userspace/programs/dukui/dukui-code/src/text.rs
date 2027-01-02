// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is known of one text: the states it went through that the parser has
//! not answered for, what the app looks at, and what the parser said, moved
//! to where it is in the text as it is. The app's thread and the one that
//! talks with the parser both hold it, each for as long as it takes to look.

use std::mem;
use std::ops::Range;
use std::sync::Arc;
use std::time::Instant;

use dukui::{Edit, TextDocument};
use dukui_code_protocol::{Answer, Around, Language, Question, SHOWN_MAX, Span, TEXT_MAX};

use crate::moves::Moves;
use crate::{LARGE, Plain, State};

/// How many edits wait for the parser at the most. Past that it is sent the
/// text again.
const STEPS_MAX: usize = 256;

/// How much more than what shows is asked for on either side, at least, so
/// that a line scrolled into view has its colors.
const MARGIN: usize = 4 << 10;

/// How many parsers may end over a text. One of them may have ended by itself
/// just before something was asked of it.
const ENDS_MAX: u32 = 3;

/// A state of the text.
pub(crate) struct Step {
    pub(crate) number: u64,
    /// What led to it from the one before; none for a text that is new to
    /// the parser.
    pub(crate) edit: Option<Edit>,
    /// The text in it, for one that the app showed. The last has it.
    pub(crate) document: Option<TextDocument>,
}

/// What the app asks for, with a count that says whether it asked again.
pub(crate) struct Asked<T> {
    pub(crate) what: Option<T>,
    pub(crate) count: u64,
}

impl<T> Asked<T> {
    const NOTHING: Asked<T> = Asked { what: None, count: 0 };

    fn ask(&mut self, what: T) {
        self.what = Some(what);
        self.count += 1;
    }
}

pub(crate) struct Text {
    pub(crate) language: Language,
    /// The states since the last answer, never empty.
    steps: Vec<Step>,
    /// When it changed last.
    pub(crate) changed: Instant,
    /// Whether it is sent although it is large.
    is_wanted_large: bool,
    /// Why it has no colors.
    plain: Option<Plain>,
    /// How many parsers ended over it.
    ends: u32,
    pub(crate) shows: Asked<Range<usize>>,
    pub(crate) wants_folds: bool,
    pub(crate) looks_around: Asked<Range<usize>>,
    /// What is asked of the whole text, and of it again after each change.
    pub(crate) question: Option<Question>,
    is_colored: bool,
    spans: Vec<Span>,
    folds: Vec<Range<usize>>,
    around: Option<Around>,
    /// The answer for the text as it is, until it is taken.
    answer: Option<Answer>,
    pub(crate) on_answer: Arc<dyn Fn() + Send + Sync>,
}

impl Text {
    pub(crate) fn new(language: Language, document: &TextDocument) -> Text {
        let mut text = Text {
            language,
            steps: Vec::new(),
            changed: Instant::now(),
            is_wanted_large: false,
            plain: None,
            ends: 0,
            shows: Asked::NOTHING,
            wants_folds: false,
            looks_around: Asked::NOTHING,
            question: None,
            is_colored: false,
            spans: Vec::new(),
            folds: Vec::new(),
            around: None,
            answer: None,
            on_answer: Arc::new(|| {}),
        };
        text.begin(1, document);
        text
    }

    /// Takes `document` as a text that nothing is known of.
    fn begin(&mut self, number: u64, document: &TextDocument) {
        self.steps = vec![Step { number, edit: None, document: Some(document.clone()) }];
        self.forget();
        self.shows.what = None;
        self.plain = None;
        self.look_at_length();
    }

    fn look_at_length(&mut self) {
        let length = self.last().1.len();
        if length > TEXT_MAX {
            self.plain = Some(Plain::TooLarge);
        } else if length > LARGE && !self.is_wanted_large {
            self.plain = Some(Plain::Large);
        } else if self.plain == Some(Plain::Large) {
            self.plain = None;
        }
    }

    pub(crate) fn want_large(&mut self) {
        self.is_wanted_large = true;
        self.look_at_length();
    }

    /// Forgets what the parser said.
    fn forget(&mut self) {
        self.is_colored = false;
        self.spans.clear();
        self.folds.clear();
        self.around = None;
        self.looks_around.what = None;
        self.answer = None;
    }

    /// The number of the state it is in, and the text.
    pub(crate) fn last(&self) -> (u64, &TextDocument) {
        let last = self.steps.last().expect("a text has a state");
        (last.number, last.document.as_ref().expect("the app showed the last state"))
    }

    /// Whether the app asked for anything that a parser can say.
    pub(crate) fn wants_parser(&self) -> bool {
        let is_asked = self.shows.what.is_some()
            || self.wants_folds
            || self.looks_around.what.is_some()
            || self.question.is_some();
        is_asked && matches!(self.plain, None | Some(Plain::NoService))
    }

    pub(crate) fn state(&self) -> State {
        match self.plain {
            Some(why) => State::Plain(why),
            None if self.is_colored => State::Colored,
            None => State::Waiting,
        }
    }

    /// The text is `document` now. False when it was before.
    pub(crate) fn change(&mut self, document: &TextDocument) -> bool {
        let (number, before) = self.last();
        if before.revision() == document.revision() {
            return false;
        }
        let edits = document.edits_since(before.revision());
        self.changed = Instant::now();
        let Some(edits) = edits else {
            // One more than the next, which no edit leads to.
            self.begin(number + 2, document);
            return true;
        };
        for (number, edit) in (number + 1..).zip(edits) {
            let moves = Moves::of(edit);
            moves.spans(&mut self.spans);
            moves.ranges(&mut self.folds);
            if let Some(shows) = &mut self.shows.what {
                *shows = moves.around(shows);
            }
            self.steps.push(Step { number, edit: Some(edit.clone()), document: None });
        }
        self.around = None;
        self.looks_around.what = None;
        self.answer = None;
        let last = self.steps.last_mut().expect("a text has a state");
        last.document = Some(document.clone());
        if self.steps.len() > STEPS_MAX {
            self.steps.drain(..self.steps.len() - 1);
        }
        true
    }

    /// The colors in `range`, and whether the parser is to be asked for
    /// them.
    pub(crate) fn spans(&mut self, range: &Range<usize>) -> (Vec<Span>, bool) {
        let length = self.last().1.len();
        let start = range.start.min(length);
        let end = range.end.clamp(start, length);
        let shown = start..end.min(start + SHOWN_MAX);
        let is_asked = self.shows.what.as_ref().is_some_and(|asked| {
            asked.start <= shown.start && shown.end <= asked.end && asked.len() <= SHOWN_MAX
        });
        if !is_asked {
            let margin = shown.len().max(MARGIN).min((SHOWN_MAX - shown.len()) / 2);
            self.shows.ask(
                shown.start.saturating_sub(margin)..shown.end.saturating_add(margin).min(length),
            );
        }
        let first = self.spans.partition_point(|span| span.range.end <= start);
        let last = self.spans.partition_point(|span| span.range.start < end);
        (self.spans.get(first..last).unwrap_or_default().to_vec(), !is_asked)
    }

    /// The colors in `part`, once they are the last ones, and whether the
    /// parser is to be asked. It is for a text that is not edited.
    pub(crate) fn part(&mut self, part: Range<usize>) -> (Option<Vec<Span>>, bool) {
        if self.shows.what.as_ref() != Some(&part) {
            self.around = None;
            // The parser may color a large text from what is around the part
            // before it has read all, and says nothing more when the colors
            // stay. What is around a place it says after the last ones.
            self.looks_around.ask(part.start..part.start);
            self.shows.ask(part);
            return (None, true);
        }
        (self.around.is_some().then(|| mem::take(&mut self.spans)), false)
    }

    /// What can be folded, and whether the parser is to be asked for it.
    pub(crate) fn folds(&mut self) -> (Vec<Range<usize>>, bool) {
        let is_asked = mem::replace(&mut self.wants_folds, true);
        (self.folds.clone(), !is_asked)
    }

    /// What is around `range`, and whether the parser is to be asked for it.
    pub(crate) fn around(&mut self, range: Range<usize>) -> (Option<Around>, bool) {
        if self.looks_around.what.as_ref() == Some(&range) {
            return (self.around.clone(), false);
        }
        self.around = None;
        self.looks_around.ask(range);
        (None, true)
    }

    /// The answer to `question` about the text as it is, once, and whether the
    /// parser is to be asked.
    pub(crate) fn ask(&mut self, question: Question) -> (Option<Answer>, bool) {
        if self.question != Some(question) {
            (self.question, self.answer) = (Some(question), None);
            return (None, true);
        }
        (self.answer.take(), false)
    }

    /// The states after `told`, each an edit away from the one before; none
    /// when no edits lead there from it.
    pub(crate) fn since(&self, told: u64) -> Option<&[Step]> {
        let rest = &self.steps[self.steps.partition_point(|step| step.number <= told)..];
        let leads_there = rest
            .first()
            .is_none_or(|next| next.number == told + 1 && rest.iter().all(|s| s.edit.is_some()));
        leads_there.then_some(rest)
    }

    /// The text in the state `number`, if an answer about it is of use.
    pub(crate) fn document_at(&self, number: u64) -> Option<TextDocument> {
        self.steps.iter().find(|step| step.number == number)?.document.clone()
    }

    /// Takes the states before `number` for answered, and gives the moves
    /// from there to the last; none for a state that is gone.
    fn answered(&mut self, number: u64) -> Option<Vec<Moves>> {
        let at = self.steps.iter().position(|step| step.number == number)?;
        self.steps.drain(..at);
        Some(self.steps[1..].iter().filter_map(|step| step.edit.as_ref()).map(Moves::of).collect())
    }

    /// The colors in the state `number`. They are held against the text.
    /// Says whether anything looks different.
    pub(crate) fn color(&mut self, number: u64, mut spans: Vec<Span>) -> bool {
        let Some(moves) = self.answered(number) else { return false };
        for moves in moves {
            moves.spans(&mut spans);
        }
        let is_first = !mem::replace(&mut self.is_colored, true);
        let is_other = self.spans != spans;
        self.spans = spans;
        is_first || is_other
    }

    /// As [`color`](Text::color), for what can be folded.
    pub(crate) fn fold(&mut self, number: u64, mut folds: Vec<Range<usize>>) -> bool {
        let Some(moves) = self.answered(number) else { return false };
        for moves in moves {
            moves.ranges(&mut folds);
        }
        let is_other = self.folds != folds;
        self.folds = folds;
        is_other
    }

    /// As [`color`](Text::color), for what is around `range`, if that is
    /// still what the app looks at.
    pub(crate) fn surround(&mut self, number: u64, range: &Range<usize>, around: Around) -> bool {
        if self.last().0 != number || self.looks_around.what.as_ref() != Some(range) {
            return false;
        }
        self.around = Some(around);
        true
    }

    /// As [`color`](Text::color), for the answer to what is asked of the whole
    /// text, if it is about the last state.
    pub(crate) fn tell_answer(&mut self, number: u64, answer: Answer) -> bool {
        if self.last().0 != number || self.question != Some(answer.question()) {
            return false;
        }
        self.answer = Some(answer);
        true
    }

    /// The text gets no colors. Says whether that is news.
    pub(crate) fn refuse(&mut self, why: Plain) -> bool {
        self.forget();
        self.plain.replace(why) != Some(why)
    }

    /// A parser ended over it. Says whether it is given up.
    pub(crate) fn ended(&mut self) -> bool {
        self.ends += 1;
        self.ends >= ENDS_MAX && self.refuse(Plain::Failing)
    }

    /// There is a parser again.
    pub(crate) fn wait(&mut self) {
        if self.plain == Some(Plain::NoService) {
            self.plain = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use dukui_code_protocol::Token;

    use super::*;

    /// Digits at these places.
    fn numbers(places: &[usize]) -> Vec<Span> {
        places.iter().map(|&at| Span { range: at..at + 1, token: Token::Number }).collect()
    }

    fn typed(document: &mut TextDocument, range: Range<usize>, text: &str) {
        document.apply(Edit::replace(range, text)).unwrap();
    }

    #[test]
    fn an_answer_about_an_older_state_is_moved_to_the_last() {
        let mut document = TextDocument::from("1 2");
        let mut text = Text::new(Language::Json, &document);
        assert_eq!(text.spans(&(0..3)), (vec![], true));
        typed(&mut document, 0..0, "[");
        assert!(text.change(&document) && !text.change(&document));
        typed(&mut document, 4..4, "]");
        text.change(&document);
        assert!(text.color(2, numbers(&[1, 3])));
        assert_eq!(text.state(), State::Colored);
        assert_eq!(text.spans(&(0..5)), (numbers(&[1, 3]), false));
        assert!(!text.color(3, numbers(&[1, 3])), "nothing looks different");
        assert!(!text.color(2, numbers(&[0])), "that state is long answered");
        typed(&mut document, 0..1, "");
        text.change(&document);
        assert_eq!(text.spans(&(2..3)), (numbers(&[2]), false));
    }

    #[test]
    fn the_colors_of_a_part_are_taken_once_the_last_ones_are_said() {
        let mut text = Text::new(Language::Json, &TextDocument::from("1 2 3"));
        assert_eq!(text.part(0..3), (None, true));
        text.color(1, numbers(&[0]));
        assert_eq!(text.part(0..3), (None, false), "another answer may follow");
        text.color(1, numbers(&[0, 2]));
        assert!(text.surround(1, &(0..0), Around::default()));
        assert_eq!(text.part(0..3), (Some(numbers(&[0, 2])), false));
        assert_eq!(text.part(3..5), (None, true), "what was said was of the part before");
        assert!(!text.surround(1, &(0..0), Around::default()));
        assert_eq!(text.part(3..5), (None, false));
    }

    #[test]
    fn a_state_is_reached_by_edits_or_not_at_all() {
        let mut document = TextDocument::from("");
        let mut text = Text::new(Language::Json, &document);
        assert_eq!(text.since(1).unwrap().len(), 0);
        typed(&mut document, 0..0, "a");
        typed(&mut document, 1..1, "b");
        text.change(&document);
        assert_eq!(text.since(1).unwrap().len(), 2);
        assert_eq!(text.since(2).unwrap().len(), 1);
        assert!(text.document_at(2).is_none() && text.document_at(3).is_some());
        let last = text.last().0;
        text.change(&TextDocument::from("another"));
        assert!(text.since(last).is_none());
        for _ in 0..STEPS_MAX {
            typed(&mut document, 0..0, "x");
        }
        let mut text = Text::new(Language::Json, &TextDocument::from(""));
        text.change(&document);
        let start = text.last().0;
        for _ in 0..STEPS_MAX {
            typed(&mut document, 0..0, "x");
            text.change(&document);
        }
        assert!(text.since(start).is_none(), "too many to wait");
        assert_eq!(text.steps.len(), 1);
    }

    #[test]
    fn what_shows_is_asked_for_once_with_what_is_around_it() {
        let document = TextDocument::from("x".repeat(4 * SHOWN_MAX).as_str());
        let mut text = Text::new(Language::Json, &document);
        let mut asks = |range| text.spans(&range).1;
        assert!(asks(10_000..12_000));
        assert!(!asks(8_000..11_000), "scrolled a little");
        assert!(asks(1000..3000));
        assert!(asks(0..usize::MAX) && !asks(0..usize::MAX), "more than is told at once");
        assert_eq!(text.shows.what, Some(0..SHOWN_MAX));
    }

    #[test]
    fn a_large_text_is_sent_when_it_is_asked_for() {
        let large = TextDocument::from("x".repeat(LARGE + 1).as_str());
        let mut text = Text::new(Language::Json, &large);
        text.spans(&(0..1));
        assert_eq!(text.state(), State::Plain(Plain::Large));
        assert!(!text.wants_parser());
        text.want_large();
        assert_eq!(text.state(), State::Waiting);
        assert!(text.wants_parser());
        text.change(&TextDocument::from("x".repeat(LARGE + 2).as_str()));
        assert_eq!(text.state(), State::Waiting, "it was said for this text once");
    }

    #[test]
    fn what_is_around_a_place_is_of_the_text_as_it_is() {
        let mut document = TextDocument::from("[]");
        let mut text = Text::new(Language::Json, &document);
        let around = Around { node: Some(0..2), brackets: None };
        assert_eq!(text.around(1..1), (None, true));
        assert_eq!(text.around(1..1), (None, false));
        assert!(!text.surround(1, &(0..0), around.clone()));
        assert!(text.surround(1, &(1..1), around.clone()));
        assert_eq!(text.around(1..1), (Some(around.clone()), false));
        typed(&mut document, 0..0, " ");
        text.change(&document);
        assert!(!text.surround(1, &(1..1), around));
        assert_eq!(text.around(1..1), (None, true));
    }

    #[test]
    fn a_text_that_ends_parsers_is_given_up() {
        let mut text = Text::new(Language::Json, &TextDocument::from("1"));
        text.spans(&(0..1));
        text.color(1, numbers(&[0]));
        assert!(!text.ended() && !text.ended() && text.wants_parser());
        assert_eq!(text.spans(&(0..1)).0.len(), 1, "it keeps its colors as it waits");
        assert!(text.ended() && !text.wants_parser());
        assert_eq!(text.state(), State::Plain(Plain::Failing));
        assert!(text.spans(&(0..1)).0.is_empty());
    }
}
