// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What one app and its parser are at: its texts, and what it waits for.
//!
//! The process hears every message that came before it works
//! ([`Session::hear`]), and works in slices ([`Session::work`]), so that a
//! long parse of one text does not hold up what is typed in another, and
//! five keys that were typed at once are one parse.

use std::collections::BTreeMap;
use std::fs::File;
use std::io;
use std::ops::Range;
use std::os::fd::OwnedFd;
use std::time::{Duration, Instant};

use dukui_code_protocol::{
    Answer, DOCUMENTS_MAX, FromParser, Malformed, NoColors, Question, Replace, SHOWN_MAX, Span,
    TEXTS_MAX, ToParser, frame,
};

use crate::document::{Document, Progress};
use crate::syntax::Queries;
use crate::text::Text;
use crate::walk::Untold;

/// How long the look for colors may take: many times what the part takes
/// that a screen shows.
const COLORS_MAX: Duration = Duration::from_millis(200);

/// How long the look through all of a text may take for a [`Question`]. One of
/// the size that people write takes some hundredths of a second.
const LOOK_MAX: Duration = Duration::from_secs(2);

/// From which size on the colors do not wait for the parse. A smaller text is
/// read again in less than a millisecond.
const EARLY_FROM: usize = 64 << 10;

/// How much memory the trees may take, by what texts of their kind weigh. A
/// text that has no room is read where it shows. The domain that coded(8)
/// starts this process in has half as much again.
pub const TREES_MAX: usize = 1 << 30;

/// The texts of an app.
#[derive(Default)]
pub struct Session {
    texts: BTreeMap<u32, Open>,
    /// The one that was shown last. Its colors come first.
    shown: u32,
    queries: Queries,
}

/// The part that was looked at, and what it is made of.
type Colored = (Range<usize>, Vec<Span>);

/// A text, and what is still to be answered.
struct Open {
    document: Document,
    shows: Option<Range<usize>>,
    is_due: bool,
    /// What was told of it before it was read, if that was looked for.
    early: Option<Option<Colored>>,
    wants_folds: bool,
    around: Option<Range<usize>>,
    question: Option<Question>,
}

impl Open {
    fn has_work(&self) -> bool {
        let is_asked =
            self.is_due || self.wants_folds || self.around.is_some() || self.question.is_some();
        is_asked || !self.document.is_read()
    }

    /// The text changed: what shows is where it went, and has new colors.
    fn moved(&mut self, parts: &[Replace<'_>]) {
        for range in self.shows.iter_mut().chain(&mut self.around) {
            *range = moved(range.start, parts, false)..moved(range.end, parts, true);
        }
        self.is_due = self.shows.is_some();
        self.early = None;
    }

    /// The part of the text that is in `range`, on characters' bounds.
    fn within(&self, range: &Range<usize>) -> Range<usize> {
        let text = self.document.text();
        let start = text.floor(range.start.min(text.len()));
        start..text.floor(range.end.clamp(start, text.len()))
    }

    /// What shows, if it is to be colored.
    fn due(&self) -> Option<Range<usize>> {
        let range = self.within(self.shows.as_ref().filter(|_| self.is_due)?);
        Some(range.start..self.document.text().floor(range.end.min(range.start + SHOWN_MAX)))
    }

    /// The colors of what shows while the text is read, once.
    fn answer_early(&mut self, document: u32, queries: &Queries) -> Option<FromParser> {
        let is_large = self.document.text().len() > EARLY_FROM;
        if !is_large || self.document.is_read() || self.early.is_some() {
            return None;
        }
        let until = Instant::now() + COLORS_MAX;
        let early = self.document.early_colors(self.due()?, queries, until);
        self.early = Some(early.clone());
        let ((range, spans), revision) = (early?, self.document.revision());
        Some(FromParser::Colored { document, revision, range, spans })
    }

    /// Answers one thing that was asked, if there is something new to say.
    /// The text is read.
    fn answer(
        &mut self,
        document: u32,
        queries: &Queries,
        stops: &mut dyn FnMut() -> bool,
    ) -> Option<FromParser> {
        let revision = self.document.revision();
        if let Some(range) = self.due() {
            let colored = self.document.colors(range, queries, Instant::now() + COLORS_MAX);
            self.is_due = false;
            let is_told = self.early.take().flatten().as_ref() == Some(&colored);
            let (range, spans) = colored;
            (!is_told).then_some(FromParser::Colored { document, revision, range, spans })
        } else if let Some(range) = self.around.take() {
            let around = self.document.around(&self.within(&range));
            Some(FromParser::Around { document, revision, range, around })
        } else if let Some(question) = self.question {
            let answer = self.answer_whole(question, stops)?;
            self.question = None;
            Some(FromParser::Answered { document, revision, answer })
        } else {
            let folds = self.document.folds(stops)?;
            self.wants_folds = false;
            Some(FromParser::Folds { document, revision, folds })
        }
    }
}

impl Open {
    /// Answers what is asked of the whole text; none when `stops` said to go
    /// on later.
    fn answer_whole(&self, question: Question, stops: &mut dyn FnMut() -> bool) -> Option<Answer> {
        let (until, mut is_late) = (Instant::now() + LOOK_MAX, false);
        let mut stops = || {
            is_late = Instant::now() >= until;
            is_late || stops()
        };
        let document = &self.document;
        let answer = match question {
            Question::Structure => {
                document.structure(&mut stops).map(|told| Answer::Structure(Some(told)))
            }
            Question::Names => document.names(&mut stops).map(|told| Answer::Names(Some(told))),
            Question::Errors => document.errors(&mut stops).map(|told| Answer::Errors(Some(told))),
        };
        match answer {
            Err(Untold::Stopped) if !is_late => None,
            answer => Some(answer.unwrap_or(Answer::none(question))),
        }
    }
}

/// Where the place `at` is after an edit. One within what was replaced goes
/// to the start of what came, or to its end.
fn moved(at: usize, parts: &[Replace<'_>], to_end: bool) -> usize {
    let (mut added, mut taken) = (0, 0);
    for Replace { range, text } in parts {
        if range.start > at || (range.start == at && !to_end) {
            break;
        }
        if range.end > at {
            return range.start + added - taken + if to_end { text.len() } else { 0 };
        }
        added += text.len();
        taken += range.len();
    }
    at + added - taken
}

fn refuse(out: &mut Vec<u8>, document: u32, why: NoColors) {
    frame::put(out, |out| FromParser::Refused { document, why }.write(out));
}

impl Session {
    /// Takes in what the app says, with the file that is beside it. What is
    /// to be answered at once goes to the end of `out`.
    ///
    /// # Errors
    ///
    /// What reading the file fails with, and [`Malformed`] for one that is
    /// not as it was said to be. The app does not keep to the protocol then.
    pub fn hear(
        &mut self,
        message: ToParser<'_>,
        beside: Option<OwnedFd>,
        out: &mut Vec<u8>,
    ) -> io::Result<()> {
        match message {
            ToParser::Open { document, revision, language, length } => {
                self.texts.remove(&document);
                let file = File::from(beside.ok_or(Malformed)?);
                if self.texts.len() >= DOCUMENTS_MAX || self.length() + length > TEXTS_MAX {
                    refuse(out, document, NoColors::TooLarge);
                    return Ok(());
                }
                let mut text = Document::new(Text::read(file, length)?, revision, language);
                if self.weight() + text.weight() > TREES_MAX {
                    text.read_by_parts();
                }
                self.texts.insert(
                    document,
                    Open {
                        document: text,
                        shows: None,
                        is_due: false,
                        early: None,
                        wants_folds: false,
                        around: None,
                        question: None,
                    },
                );
            }
            ToParser::Edit { document, revision, parts } => {
                let added: usize = parts.iter().map(|part| part.text.len()).sum();
                let is_too_large = self.length() + added > TEXTS_MAX;
                let is_too_heavy = self.weight() > TREES_MAX;
                let Some(open) = self.texts.get_mut(&document) else { return Ok(()) };
                let why = if is_too_large {
                    NoColors::TooLarge
                } else {
                    match open.document.edit(&parts, revision) {
                        Ok(()) => {
                            open.moved(&parts);
                            if is_too_heavy {
                                open.document.read_by_parts();
                            }
                            return Ok(());
                        }
                        Err(Malformed) => NoColors::OutOfStep,
                    }
                };
                self.texts.remove(&document);
                refuse(out, document, why);
            }
            ToParser::Show { document, range } => {
                if let Some(open) = self.texts.get_mut(&document) {
                    open.shows = Some(range);
                    open.is_due = true;
                    open.early = None;
                    self.shown = document;
                }
            }
            ToParser::Folds { document } => {
                if let Some(open) = self.texts.get_mut(&document) {
                    open.wants_folds = true;
                }
            }
            ToParser::Around { document, range } => {
                if let Some(open) = self.texts.get_mut(&document) {
                    open.around = Some(range);
                }
            }
            ToParser::Ask { document, question } => {
                if let Some(open) = self.texts.get_mut(&document) {
                    open.question = Some(question);
                }
            }
            ToParser::Close { document } => {
                self.texts.remove(&document);
            }
        }
        Ok(())
    }
    /// How many bytes all the texts have.
    fn length(&self) -> usize {
        self.texts.values().map(|open| open.document.text().len()).sum()
    }

    /// About how much memory all the trees take.
    fn weight(&self) -> usize {
        self.texts.values().map(|open| open.document.weight()).sum()
    }

    /// Whether there is something to work at.
    #[must_use]
    pub fn has_work(&self) -> bool {
        self.texts.values().any(Open::has_work)
    }

    /// Works until something can be answered, which goes to the end of
    /// `out`, but not after `until`. What takes longer and cannot be gone on
    /// with is left when `is_called` says then that the app says something.
    pub fn work(&mut self, until: Instant, is_called: &mut dyn FnMut() -> bool, out: &mut Vec<u8>) {
        let shown = self.texts.get(&self.shown).filter(|open| open.has_work());
        let next = match shown {
            Some(_) => Some(self.shown),
            None => self.texts.iter().find(|(_, open)| open.has_work()).map(|(number, _)| *number),
        };
        let Some(number) = next else { return };
        let Some(open) = self.texts.get_mut(&number) else { return };
        if let Some(answer) = open.answer_early(number, &self.queries) {
            frame::put(out, |out| answer.write(out));
            return;
        }
        match open.document.read_on(until) {
            Progress::Unfinished => {}
            Progress::TooSlow => {
                self.texts.remove(&number);
                refuse(out, number, NoColors::TooSlow);
            }
            Progress::Done if open.has_work() => {
                let mut stops = || Instant::now() >= until && is_called();
                if let Some(answer) = open.answer(number, &self.queries, &mut stops) {
                    frame::put(out, |out| answer.write(out));
                }
            }
            Progress::Done => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use dukui_code_protocol::{Item, Language, List, Span, Structure, Token};

    use super::*;

    fn file(text: &str) -> OwnedFd {
        let (from, mut to) = io::pipe().unwrap();
        to.write_all(text.as_bytes()).unwrap();
        from.into()
    }

    fn open(session: &mut Session, document: u32, text: &str) -> Vec<FromParser> {
        let (language, length) = (Language::Json, text.len());
        let message = ToParser::Open { document, revision: 1, language, length };
        let mut out = Vec::new();
        session.hear(message, Some(file(text)), &mut out).unwrap();
        answers(session, out)
    }

    fn hear(session: &mut Session, messages: Vec<ToParser<'_>>) -> Vec<FromParser> {
        let mut out = Vec::new();
        for message in messages {
            session.hear(message, None, &mut out).unwrap();
        }
        answers(session, out)
    }

    fn answers(session: &mut Session, mut out: Vec<u8>) -> Vec<FromParser> {
        while session.has_work() {
            session.work(Instant::now() + COLORS_MAX, &mut || false, &mut out);
        }
        let mut reader = frame::Reader::default();
        let mut answers = Vec::new();
        for part in out.chunks(1000) {
            let read = reader.receive(|buffer, _| {
                buffer[..part.len()].copy_from_slice(part);
                Ok(part.len())
            });
            assert!(read.unwrap());
            while let Some(message) = reader.message().unwrap() {
                answers.push(FromParser::read(message).unwrap());
            }
        }
        answers
    }

    fn number(start: usize) -> Span {
        Span { range: start..start + 1, token: Token::Number }
    }

    #[test]
    fn what_shows_is_colored_again_after_each_edit_where_it_went() {
        let mut session = Session::default();
        assert_eq!(open(&mut session, 7, "1 2 3"), []);
        let shown = hear(&mut session, vec![ToParser::Show { document: 7, range: 2..90 }]);
        let colored =
            |revision, range, spans| FromParser::Colored { document: 7, revision, range, spans };
        assert_eq!(shown, [colored(1, 2..5, vec![number(2), number(4)])]);
        let edit = |revision, range, text| ToParser::Edit {
            document: 7,
            revision,
            parts: vec![Replace { range, text }],
        };
        // Two edits that came at once are one answer.
        let edited = hear(&mut session, vec![edit(2, 0..0, "  "), edit(3, 6..7, "")]);
        assert_eq!(edited, [colored(3, 4..6, vec![number(4)])]);
    }

    #[test]
    fn what_was_asked_once_is_answered_once() {
        let mut session = Session::default();
        open(
            &mut session,
            1,
            "[
1]",
        );
        let asked = vec![
            ToParser::Folds { document: 1 },
            ToParser::Around { document: 1, range: 0..0 },
            ToParser::Folds { document: 9 },
        ];
        let answers = hear(&mut session, asked);
        let [FromParser::Around { around, .. }, FromParser::Folds { folds, .. }] = &answers[..]
        else {
            panic!("{answers:?}")
        };
        assert_eq!(around.brackets, Some((0..1, 3..4)));
        assert_eq!(folds, &[Range { start: 0, end: 4 }]);
        assert_eq!(hear(&mut session, vec![]), []);
    }

    #[test]
    fn a_question_about_a_whole_text_is_answered_once_of_the_state_after_all_edits() {
        let mut session = Session::default();
        open(&mut session, 1, "[1, 2");
        let ask = |question| ToParser::Ask { document: 1, question };
        let told = |revision, answer| FromParser::Answered { document: 1, revision, answer };
        let errors = hear(&mut session, vec![ask(Question::Errors)]);
        assert_eq!(errors, [told(1, Answer::Errors(Some(1)))]);
        let parts = vec![Replace { range: 5..5, text: "]" }];
        let edit = ToParser::Edit { document: 1, revision: 2, parts };
        let item = |at: usize| Item { range: at..at + 1, key: at..at + 1 };
        let list = List { items: vec![item(1), item(4)], ordered: true, separator: Some(',') };
        let structure = Structure { lists: vec![list], errors: 0 };
        let lists = hear(&mut session, vec![ask(Question::Structure), edit]);
        assert_eq!(lists, [told(2, Answer::Structure(Some(structure)))]);
        assert_eq!(hear(&mut session, vec![]), []);
    }

    #[test]
    fn a_text_without_a_grammar_has_no_answer() {
        let mut session = Session::default();
        let (language, length) = (Language::Log, 1);
        let open = ToParser::Open { document: 1, revision: 1, language, length };
        session.hear(open, Some(file("a")), &mut Vec::new()).unwrap();
        for question in [Question::Structure, Question::Names, Question::Errors] {
            let answers = hear(&mut session, vec![ToParser::Ask { document: 1, question }]);
            let none = Answer::none(question);
            assert_eq!(answers, [FromParser::Answered { document: 1, revision: 1, answer: none }]);
        }
    }

    #[test]
    fn an_edit_of_another_text_ends_that_text_alone() {
        let mut session = Session::default();
        open(&mut session, 1, "[1]");
        open(&mut session, 2, "[1]");
        let edit = |document| ToParser::Edit {
            document,
            revision: 2,
            parts: vec![Replace { range: 9..9, text: "x" }],
        };
        let refused = FromParser::Refused { document: 1, why: NoColors::OutOfStep };
        assert_eq!(hear(&mut session, vec![edit(1), edit(1)]), [refused]);
        let shown = hear(&mut session, vec![ToParser::Show { document: 2, range: 0..3 }]);
        assert_eq!(shown.len(), 1);
    }

    #[test]
    fn a_file_that_is_shorter_than_it_was_said_to_be_is_an_error() {
        let message =
            |length| ToParser::Open { document: 1, revision: 1, language: Language::Json, length };
        let mut session = Session::default();
        let mut out = Vec::new();
        assert!(session.hear(message(3), Some(file("ab")), &mut out).is_err());
        assert!(session.hear(message(3), None, &mut out).is_err());
        assert!(out.is_empty());
    }

    #[test]
    fn a_text_whose_tree_has_no_room_is_read_where_it_shows() {
        let mut session = Session::default();
        let text = "a: 1\n".repeat(TREES_MAX / 256 / 5 + 1);
        let language = Language::Yaml;
        let message = ToParser::Open { document: 1, revision: 1, language, length: text.len() };
        let path = std::env::temp_dir().join(format!("code-parser-{}", std::process::id()));
        std::fs::write(&path, &text).unwrap();
        let file = File::open(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        session.hear(message, Some(file.into()), &mut Vec::new()).unwrap();
        assert!(session.weight() == 0 && !session.has_work());
        let shown = hear(&mut session, vec![ToParser::Show { document: 1, range: 0..4 }]);
        let [FromParser::Colored { spans, .. }] = &shown[..] else { panic!("{shown:?}") };
        assert_eq!(spans.len(), 3);
    }

    #[test]
    fn there_are_not_more_texts_than_may_be() {
        let mut session = Session::default();
        for document in 0..DOCUMENTS_MAX as u32 {
            assert_eq!(open(&mut session, document, ""), []);
        }
        let refused = FromParser::Refused { document: 1000, why: NoColors::TooLarge };
        assert_eq!(open(&mut session, 1000, ""), [refused]);
        // One in the place of another is not more.
        assert_eq!(open(&mut session, 3, ""), []);
        hear(&mut session, vec![ToParser::Close { document: 5 }]);
        assert_eq!(open(&mut session, 1000, ""), []);
    }

    #[test]
    fn a_place_goes_with_the_text_around_it() {
        let part = |range, text| Replace { range, text };
        let parts = [part(2..4, "xyz"), part(6..6, "a")];
        let both = |at| (moved(at, &parts, false), moved(at, &parts, true));
        assert_eq!(both(1), (1, 1));
        assert_eq!(both(2), (2, 5));
        assert_eq!(both(3), (2, 5));
        assert_eq!(both(4), (5, 5));
        assert_eq!(both(6), (7, 8));
        assert_eq!(both(9), (11, 11));
    }
}
