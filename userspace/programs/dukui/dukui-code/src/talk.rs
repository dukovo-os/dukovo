// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What one parser was told, and what it says.
//!
//! The parser reads what anybody may have written, with a library in C, so
//! nothing it says is believed: each place is held against the text it is
//! said of, before the app sees it. One that does not keep to the protocol,
//! or says nothing for long when it was asked something, is ended, and the
//! text it was at has one parser less to try.

use std::collections::{BTreeMap, VecDeque};
use std::fs::File;
use std::io::{self, ErrorKind, Write};
use std::ops::Range;
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use dukui::TextDocument;
use dukui_code_protocol::frame::{FRAME_MAX, Reader, put};
use dukui_code_protocol::{FromParser, Malformed, NoColors, Question, Replace, ToParser};
use sysapi::memory::MemoryFile;
use sysapi::net::{receive_with_fds, send_once_with_fds};

use crate::link::Texts;
use crate::text::{Step, Text};
use crate::{Plain, locked};

/// How long a parser may say nothing when something was asked. It says each
/// second that it works.
const SILENCE: Duration = Duration::from_secs(15);

/// How long nobody types before the folds are asked for again.
const REST: Duration = Duration::from_millis(300);

/// How many parts of what the parser says are heard before the texts are
/// looked at again.
const AT_ONCE: usize = 64;

/// A message on its way, with the file beside it.
struct Message {
    bytes: Vec<u8>,
    sent: usize,
    file: Option<File>,
}

/// What the parser was told of one text.
struct Told {
    /// The state it knows.
    step: u64,
    /// The count of what was asked last.
    shown: u64,
    around: u64,
    /// The state whose folds were asked for.
    folds: Option<u64>,
    /// What was asked of the whole text last, and in which state.
    question: Option<(u64, Question)>,
    /// What it has not answered yet: the colors, the folds, what is around,
    /// what was asked of the whole.
    awaited: [bool; 4],
    /// Since when it has something to answer.
    asked: Instant,
}

const COLORS: usize = 0;
const FOLDS: usize = 1;
const AROUND: usize = 2;
const WHOLE: usize = 3;

impl Told {
    fn asks(&mut self, what: usize) {
        if !self.is_awaited() {
            self.asked = Instant::now();
        }
        self.awaited[what] = true;
    }

    fn is_awaited(&self) -> bool {
        self.awaited.contains(&true)
    }
}

/// How much the parser may still say. Each answer is read and held against
/// the text, on a thread of the app, so one that answers what nobody asked
/// would keep that thread at work for as long as it likes.
struct Owed {
    colors: u64,
    folds: u64,
    around: u64,
    answers: u64,
    refusals: u64,
    /// How often it said that it works, and since when it runs.
    worked: u64,
    since: Instant,
}

/// How often what shows is answered for each time it changes: once from the
/// part around it, while a large text is read, and once from all of it.
const ANSWERS: u64 = 2;

/// How often it may say that it works besides once a second.
const WORKS_MORE: u64 = 2;

impl Owed {
    fn new() -> Owed {
        Owed {
            colors: 0,
            folds: 0,
            around: 0,
            answers: 0,
            refusals: 0,
            worked: 0,
            since: Instant::now(),
        }
    }

    /// Takes off what `said` is.
    fn take(&mut self, said: &FromParser) -> Result<(), Malformed> {
        let owed = match said {
            FromParser::Colored { .. } => &mut self.colors,
            FromParser::Folds { .. } => &mut self.folds,
            FromParser::Around { .. } => &mut self.around,
            FromParser::Answered { .. } => &mut self.answers,
            FromParser::Refused { .. } => &mut self.refusals,
            FromParser::Working => {
                self.worked += 1;
                let most = self.since.elapsed().as_secs() + WORKS_MORE;
                return if self.worked <= most { Ok(()) } else { Err(Malformed) };
            }
        };
        *owed = owed.checked_sub(1).ok_or(Malformed)?;
        Ok(())
    }
}

/// A talk with one parser.
pub(crate) struct Talk {
    /// The parser lives as long as this is open.
    _coded: UnixStream,
    pub(crate) parser: UnixStream,
    reader: Reader,
    out: VecDeque<Message>,
    told: BTreeMap<u32, Told>,
    owed: Owed,
    /// When it said something last.
    heard: Instant,
}

impl Talk {
    pub(crate) fn new(coded: UnixStream, parser: UnixStream) -> Talk {
        Talk {
            _coded: coded,
            parser,
            reader: Reader::default(),
            out: VecDeque::new(),
            told: BTreeMap::new(),
            owed: Owed::new(),
            heard: Instant::now(),
        }
    }

    /// What poll(2) is to look for at the parser's socket.
    pub(crate) fn events(&self) -> i16 {
        libc::POLLIN | if self.out.is_empty() { 0 } else { libc::POLLOUT }
    }

    /// Tells the parser what it does not know yet of `texts`, as far as it
    /// takes it, and says when to look again if nothing happens.
    ///
    /// # Errors
    ///
    /// What the socket fails with; `ErrorKind::TimedOut` for a parser that
    /// says nothing.
    pub(crate) fn tell(&mut self, texts: &Texts) -> io::Result<Option<Instant>> {
        self.send()?;
        let mut next = None;
        // What did not go yet waits here, and more waits in the texts, where
        // edits that belong together come together.
        if self.out.is_empty() {
            let gone: Vec<_> =
                self.told.keys().filter(|number| !texts.contains_key(number)).copied().collect();
            for document in gone {
                self.close(document);
            }
            for (&number, text) in texts {
                next = earlier(next, self.tell_of(number, text));
            }
            self.send()?;
        }
        let asked = self.told.values().filter(|told| told.is_awaited()).map(|told| told.asked);
        let Some(asked) = asked.min() else { return Ok(next) };
        let ends = asked.max(self.heard) + SILENCE;
        if ends <= Instant::now() {
            return Err(ErrorKind::TimedOut.into());
        }
        Ok(earlier(next, Some(ends)))
    }

    fn close(&mut self, document: u32) {
        if self.told.remove(&document).is_some() {
            self.put(&ToParser::Close { document });
        }
    }

    /// Tells what is to be told of one text.
    fn tell_of(&mut self, document: u32, text: &Mutex<Text>) -> Option<Instant> {
        if !locked(text).wants_parser() {
            self.close(document);
            return None;
        }
        let is_known = match self.told.get(&document) {
            Some(told) => {
                let text = locked(text);
                let edits = text.since(told.step).and_then(|steps| framed(document, steps));
                edits.map(|edits| self.edit(document, text.last().0, edits)).is_some()
            }
            None => false,
        };
        if !is_known {
            self.open(document, text);
        }
        let text = locked(text);
        let told = self.told.get_mut(&document)?;
        let mut asks = Vec::new();
        if let Some(range) = text.shows.what.clone().filter(|_| told.shown != text.shows.count) {
            told.shown = text.shows.count;
            told.asks(COLORS);
            self.owed.colors += ANSWERS;
            asks.push(ToParser::Show { document, range });
        }
        let around = &text.looks_around;
        if let Some(range) = around.what.clone().filter(|_| told.around != around.count) {
            told.around = around.count;
            told.asks(AROUND);
            self.owed.around += 1;
            asks.push(ToParser::Around { document, range });
        }
        let question = text.question.map(|question| (told.step, question));
        if let Some((_, asked)) = question.filter(|_| told.question != question) {
            told.question = question;
            told.asks(WHOLE);
            self.owed.answers += 1;
            asks.push(ToParser::Ask { document, question: asked });
        }
        let mut next = None;
        if text.wants_folds && told.folds != Some(told.step) {
            let rests = text.changed + REST;
            if told.folds.is_none() || rests <= Instant::now() {
                told.folds = Some(told.step);
                told.asks(FOLDS);
                self.owed.folds += 1;
                asks.push(ToParser::Folds { document });
            } else {
                next = Some(rests);
            }
        }
        for ask in asks {
            self.put(&ask);
        }
        next
    }

    /// Sends edits, which take the text to the state `step`.
    fn edit(&mut self, document: u32, step: u64, edits: Vec<Vec<u8>>) {
        let Some(told) = self.told.get_mut(&document).filter(|_| !edits.is_empty()) else { return };
        told.step = step;
        let count = edits.len() as u64;
        self.owed.refusals += count;
        // What shows is colored again after an edit.
        if told.shown != 0 {
            told.asks(COLORS);
            self.owed.colors += ANSWERS * count;
        }
        self.out.extend(edits.into_iter().map(|bytes| Message { bytes, sent: 0, file: None }));
    }

    /// Sends the whole text. The copy is made while the app goes on.
    fn open(&mut self, document: u32, text: &Mutex<Text>) {
        self.told.remove(&document);
        let (language, revision, whole) = {
            let text = locked(text);
            let (step, whole) = text.last();
            (text.language, step, whole.clone())
        };
        let Ok(file) = file_of(&whole) else {
            // There is no memory for it now, as there would be none for its
            // tree.
            tell(text, |text| text.refuse(Plain::TooLarge));
            return;
        };
        let length = whole.len();
        self.owed.refusals += 1;
        self.put(&ToParser::Open { document, revision, language, length });
        self.out.back_mut().expect("it was put there").file = Some(file);
        let told = Told {
            step: revision,
            shown: 0,
            around: 0,
            folds: None,
            question: None,
            awaited: [false; 4],
            asked: Instant::now(),
        };
        self.told.insert(document, told);
    }

    fn put(&mut self, message: &ToParser<'_>) {
        let mut bytes = Vec::new();
        put(&mut bytes, |out| message.write(out));
        self.out.push_back(Message { bytes, sent: 0, file: None });
    }

    /// Sends as much as the socket takes.
    fn send(&mut self) -> io::Result<()> {
        while let Some(message) = self.out.front_mut() {
            let left = &message.bytes[message.sent..];
            let sent = match &message.file {
                Some(file) => send_once_with_fds(&self.parser, left, &[file.as_fd()]),
                None => (&self.parser).write(left),
            };
            match sent {
                Ok(sent) => {
                    message.sent += sent;
                    message.file = None;
                }
                Err(why) if why.kind() == ErrorKind::WouldBlock => return Ok(()),
                Err(why) if why.kind() == ErrorKind::Interrupted => {}
                Err(why) => return Err(why),
            }
            if message.sent == message.bytes.len() {
                self.out.pop_front();
            }
        }
        Ok(())
    }

    /// Hears what the parser said.
    ///
    /// # Errors
    ///
    /// What the socket fails with, `ErrorKind::UnexpectedEof` for a parser
    /// that is gone, and `ErrorKind::InvalidData` for one that says what
    /// cannot be.
    pub(crate) fn hear(&mut self, texts: &Texts) -> io::Result<()> {
        for _ in 0..AT_ONCE {
            // No descriptor belongs to anything it says.
            match self.reader.receive(|to, files| receive_with_fds(&self.parser, to, files, 0)) {
                Ok(true) => {}
                Ok(false) => return Err(ErrorKind::UnexpectedEof.into()),
                Err(why) if why.kind() == ErrorKind::WouldBlock => return Ok(()),
                Err(why) => return Err(why),
            }
            self.heard = Instant::now();
            while let Some(message) = self.reader.message()? {
                let said = FromParser::read(message)?;
                self.owed.take(&said)?;
                take(&mut self.told, texts, said)?;
            }
        }
        Ok(())
    }

    /// The parser is gone, or will be: the text it was at last may have been
    /// too much for it.
    pub(crate) fn end(&mut self, texts: &Texts) {
        let awaited = self.told.iter().filter(|(_, told)| told.is_awaited());
        let last = awaited.max_by_key(|(_, told)| told.asked).map(|(number, _)| number);
        if let Some(text) = last.and_then(|number| texts.get(number)) {
            tell(text, Text::ended);
        }
    }
}

/// Takes one thing that the parser said.
fn take(told: &mut BTreeMap<u32, Told>, texts: &Texts, said: FromParser) -> Result<(), Malformed> {
    let (FromParser::Colored { document, .. }
    | FromParser::Folds { document, .. }
    | FromParser::Around { document, .. }
    | FromParser::Answered { document, .. }
    | FromParser::Refused { document, .. }) = said
    else {
        return Ok(());
    };
    // One that was closed in the meantime.
    let (Some(its), Some(text)) = (told.get_mut(&document), texts.get(&document)) else {
        return Ok(());
    };
    match said {
        FromParser::Colored { revision, spans, .. } => {
            its.awaited[COLORS] &= revision != its.step;
            // One that is no state the app showed is followed by another.
            let Some(whole) = known(text, its, revision) else { return Ok(()) };
            hold(&whole, spans.iter().map(|span| &span.range))?;
            tell(text, |text| text.color(revision, spans));
        }
        FromParser::Folds { revision, folds, .. } => {
            its.awaited[FOLDS] = false;
            let Some(whole) = known(text, its, revision) else { return Ok(()) };
            hold(&whole, folds.iter())?;
            tell(text, |text| text.fold(revision, folds));
        }
        FromParser::Around { revision, range, around, .. } => {
            its.awaited[AROUND] = false;
            let Some(whole) = known(text, its, revision) else { return Ok(()) };
            let brackets = around.brackets.iter().flat_map(|(open, close)| [open, close]);
            hold(&whole, around.node.iter().chain(brackets))?;
            tell(text, |text| text.surround(revision, &range, around));
        }
        FromParser::Answered { revision, answer, .. } => {
            its.awaited[WHOLE] &= revision != its.step;
            let Some(whole) = known(text, its, revision) else { return Ok(()) };
            hold(&whole, answer.places())?;
            tell(text, |text| text.tell_answer(revision, answer));
        }
        FromParser::Refused { why, .. } => {
            told.remove(&document);
            tell(text, |text| match why {
                NoColors::TooLarge => text.refuse(Plain::TooLarge),
                NoColors::TooSlow => text.refuse(Plain::TooSlow),
                // It is sent again, but not without end.
                _ => text.ended(),
            });
        }
        FromParser::Working => {}
    }
    Ok(())
}

/// The text in the state `revision`, if the parser was told of it and it is
/// of use.
fn known(text: &Mutex<Text>, told: &Told, revision: u64) -> Option<TextDocument> {
    locked(text).document_at(revision).filter(|_| revision <= told.step)
}

/// Holds places against the text: each starts and ends at a character's
/// bound of it.
fn hold<'a>(
    text: &TextDocument,
    mut places: impl Iterator<Item = &'a Range<usize>>,
) -> Result<(), Malformed> {
    let is_there =
        places.all(|place| text.is_char_boundary(place.start) && text.is_char_boundary(place.end));
    if is_there { Ok(()) } else { Err(Malformed) }
}

/// Tells a text something, and the app if it looks different then.
fn tell(text: &Mutex<Text>, tell: impl FnOnce(&mut Text) -> bool) {
    let mut text = locked(text);
    if tell(&mut text) {
        let draw = Arc::clone(&text.on_answer);
        // It may ask the text for its colors.
        drop(text);
        draw();
    }
}

/// The messages of some edits; none when one is longer than may be.
fn framed(document: u32, steps: &[Step]) -> Option<Vec<Vec<u8>>> {
    let framed = |step: &Step| {
        let parts = step.edit.as_ref()?.ranges().iter();
        let parts = parts.map(|(range, text)| Replace { range: range.clone(), text }).collect();
        let mut bytes = Vec::new();
        let edit = ToParser::Edit { document, revision: step.number, parts };
        put(&mut bytes, |out| edit.write(out));
        (bytes.len() <= FRAME_MAX).then_some(bytes)
    };
    steps.iter().map(framed).collect()
}

/// The text in a file of memory, which is read from its start. The parser
/// can neither change it nor have it grow, which the app would pay for.
fn file_of(text: &TextDocument) -> io::Result<File> {
    Ok(File::from(MemoryFile::sealed_with(text.chunks().map(str::as_bytes))?))
}

/// The one of two times that comes first.
pub(crate) fn earlier(one: Option<Instant>, other: Option<Instant>) -> Option<Instant> {
    one.into_iter().chain(other).min()
}

#[cfg(test)]
mod tests {
    use dukui::Edit;
    use dukui_code_protocol::{Answer, Language, Names, Span, Token};

    use super::*;
    use crate::State;

    /// A text that shows, and the test in the place of its parser.
    struct Shown {
        document: TextDocument,
        texts: Texts,
        talk: Talk,
        parser: UnixStream,
        reader: Reader,
    }

    impl Shown {
        fn new(text: &str) -> Shown {
            let (parser, its) = UnixStream::pair().unwrap();
            for end in [&parser, &its] {
                end.set_nonblocking(true).unwrap();
            }
            let document = TextDocument::from(text);
            let mut shown = Text::new(Language::Json, &document);
            shown.spans(&(0..text.len()));
            let talk = Talk::new(UnixStream::pair().unwrap().0, its);
            let texts = Texts::from([(1, Arc::new(Mutex::new(shown)))]);
            Shown { document, texts, talk, parser, reader: Reader::default() }
        }

        fn edit(&mut self, range: Range<usize>, text: &str) {
            self.document.apply(Edit::replace(range, text)).unwrap();
            locked(&self.texts[&1]).change(&self.document);
        }

        /// What the parser was told, by name.
        fn told(&mut self) -> Vec<String> {
            self.talk.tell(&self.texts).unwrap();
            let mut told = Vec::new();
            loop {
                let parser = &self.parser;
                let more = self.reader.receive(|to, files| receive_with_fds(parser, to, files, 1));
                while let Some(message) = self.reader.message().unwrap() {
                    told.push(match ToParser::read(message).unwrap() {
                        ToParser::Open { revision, .. } => format!("open {revision}"),
                        ToParser::Edit { revision, .. } => format!("edit {revision}"),
                        ToParser::Show { range, .. } => format!("show {range:?}"),
                        ToParser::Folds { .. } => "folds".to_owned(),
                        ToParser::Around { range, .. } => format!("around {range:?}"),
                        ToParser::Ask { question, .. } => format!("ask {question:?}"),
                        ToParser::Close { .. } => "close".to_owned(),
                    });
                }
                if more.is_err() {
                    return told;
                }
            }
        }

        fn say(&mut self, said: &FromParser) -> io::Result<()> {
            let mut bytes = Vec::new();
            put(&mut bytes, |out| said.write(out));
            self.parser.write_all(&bytes).unwrap();
            self.talk.hear(&self.texts)
        }

        fn colored(&mut self, revision: u64, range: Range<usize>) -> io::Result<()> {
            let spans = vec![Span { range: range.clone(), token: Token::String }];
            self.say(&FromParser::Colored { document: 1, revision, range, spans })
        }

        fn state(&self) -> State {
            locked(&self.texts[&1]).state()
        }
    }

    #[test]
    fn a_text_is_sent_once_and_then_what_is_typed() {
        let mut shown = Shown::new("[1]");
        assert_eq!(shown.told(), ["open 1", "show 0..3"]);
        assert_eq!(shown.told(), [""; 0]);
        shown.edit(1..2, "23");
        shown.edit(0..0, " ");
        assert_eq!(shown.told(), ["edit 2", "edit 3"]);
        let _ = locked(&shown.texts[&1]).folds();
        locked(&shown.texts[&1]).around(1..1);
        assert_eq!(shown.told(), ["around 1..1", "folds"]);
        shown.edit(0..1, "");
        assert_eq!(shown.told(), ["edit 4"], "somebody types");
        locked(&shown.texts[&1]).change(&TextDocument::from("another"));
        assert_eq!(shown.told(), ["open 6", "folds"], "nobody has looked at it yet");
        shown.texts.clear();
        assert_eq!(shown.told(), ["close"]);
    }

    #[test]
    fn a_question_is_asked_once_of_each_state_and_its_answer_is_of_that_text() {
        let mut shown = Shown::new("[1]");
        shown.told();
        let ask = |shown: &Shown| locked(&shown.texts[&1]).ask(Question::Errors).0;
        assert_eq!(ask(&shown), None);
        assert_eq!(shown.told(), ["ask Errors"]);
        assert_eq!(shown.told(), [""; 0]);
        let answered = |revision, answer| FromParser::Answered { document: 1, revision, answer };
        shown.edit(0..1, "");
        assert_eq!(shown.told(), ["edit 2", "ask Errors"]);
        shown.say(&answered(1, Answer::Errors(Some(0)))).unwrap();
        assert_eq!(ask(&shown), None, "it was of the text before");
        shown.say(&answered(2, Answer::Errors(Some(1)))).unwrap();
        assert_eq!(ask(&shown), Some(Answer::Errors(Some(1))));
        assert!(shown.say(&answered(2, Answer::Errors(None))).is_err(), "nobody asked");

        let mut shown = Shown::new("é1");
        locked(&shown.texts[&1]).ask(Question::Names);
        shown.told();
        let names = Names { defined: Vec::new(), used: vec![0..1, 1..2] };
        let why = shown.say(&answered(1, Answer::Names(Some(names)))).unwrap_err();
        assert_eq!(why.kind(), ErrorKind::InvalidData, "a name begins within a letter");
    }

    #[test]
    fn an_edit_that_is_too_long_for_a_message_is_the_text_again() {
        let mut shown = Shown::new("[]");
        shown.told();
        let many = (0..).map(|_| (1..1, "1".to_owned())).take(FRAME_MAX / 12);
        let edit = Edit::new(many.collect(), dukui::EditKind::Replace, true);
        shown.document.apply(edit).unwrap();
        locked(&shown.texts[&1]).change(&shown.document);
        let told = shown.told();
        assert_eq!(told.len(), 2, "{told:?}");
        assert_eq!(told[0], "open 2");
    }

    #[test]
    fn a_parser_that_says_more_than_it_was_asked_is_ended() {
        let mut shown = Shown::new("1");
        shown.told();
        shown.edit(0..0, "2");
        shown.edit(0..0, "3");
        shown.told();
        // Two for what shows, and two for each edit.
        for _ in 0..6 {
            shown.colored(1, 0..1).unwrap();
        }
        assert!(shown.colored(1, 0..1).is_err());
        let folds = FromParser::Folds { document: 1, revision: 1, folds: Vec::new() };
        assert!(shown.say(&folds).is_err(), "nobody asked for them");
        let mut shown = Shown::new("1");
        shown.told();
        let refused = FromParser::Refused { document: 9, why: NoColors::TooLarge };
        assert!(shown.say(&refused).is_ok(), "one text was sent");
        assert!(shown.say(&refused).is_err());
        let works = (0..9).take_while(|_| shown.say(&FromParser::Working).is_ok()).count();
        assert_eq!(works, 2, "it says so once a second");
    }

    #[test]
    fn the_file_of_a_text_takes_no_more_than_the_text() {
        let file = file_of(&TextDocument::from("text")).unwrap();
        assert!(file.set_len(1 << 40).is_err());
        assert!((&file).write_all(b"other").is_err());
    }

    #[test]
    fn what_is_not_of_the_text_ends_the_talk() {
        for range in [0..9, 1..2] {
            let mut shown = Shown::new("é1");
            shown.told();
            assert!(shown.colored(1, 2..3).is_ok());
            assert_eq!(shown.state(), State::Colored);
            let why = shown.colored(1, range.clone()).unwrap_err();
            assert_eq!(why.kind(), ErrorKind::InvalidData, "{range:?}");
            assert_eq!(locked(&shown.texts[&1]).spans(&(0..3)).0.len(), 1);
        }
        // Of a state or a text that it was not told of, it is not heard.
        let mut shown = Shown::new("1");
        shown.told();
        shown.edit(0..0, "2");
        assert!(shown.colored(2, 0..2).is_ok() && shown.colored(7, 0..9).is_ok());
        let refused = FromParser::Refused { document: 3, why: NoColors::TooSlow };
        assert!(shown.say(&refused).is_ok());
        assert_eq!(shown.state(), State::Waiting);
    }

    #[test]
    fn a_parser_that_loses_the_text_gets_it_again_but_not_without_end() {
        let mut shown = Shown::new("1");
        let lost = FromParser::Refused { document: 1, why: NoColors::OutOfStep };
        for state in [State::Waiting, State::Waiting, State::Plain(Plain::Failing)] {
            assert_eq!(shown.told(), ["open 1", "show 0..1"]);
            shown.say(&lost).unwrap();
            assert_eq!(shown.state(), state);
        }
        assert_eq!(shown.told(), [""; 0]);
    }

    #[test]
    fn a_parser_that_says_nothing_is_not_waited_for() {
        let mut shown = Shown::new("1");
        shown.told();
        assert!(shown.talk.tell(&shown.texts).unwrap().is_some());
        let long_ago = Instant::now() - SILENCE;
        shown.talk.heard = long_ago;
        assert!(shown.talk.tell(&shown.texts).is_ok(), "it was asked just now");
        shown.talk.told.get_mut(&1).unwrap().asked = long_ago;
        assert!(shown.talk.tell(&shown.texts).is_err());
        shown.say(&FromParser::Working).unwrap();
        assert!(shown.talk.tell(&shown.texts).is_ok());
        shown.colored(1, 0..1).unwrap();
        assert_eq!(shown.talk.tell(&shown.texts).unwrap(), None, "nothing is awaited");
    }

    #[test]
    fn the_text_that_a_parser_ended_over_is_the_one_it_was_asked_about() {
        let mut shown = Shown::new("1");
        shown.told();
        shown.colored(1, 0..1).unwrap();
        let end = |shown: &mut Shown| (0..3).for_each(|_| shown.talk.end(&shown.texts));
        end(&mut shown);
        assert_eq!(shown.state(), State::Colored, "it was at rest");
        shown.edit(0..0, "2");
        shown.told();
        end(&mut shown);
        assert_eq!(shown.state(), State::Plain(Plain::Failing));
    }
}
