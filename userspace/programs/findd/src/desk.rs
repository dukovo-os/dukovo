// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! One program that asks, on two threads: one hears what it asks, and one
//! looks for the answer and writes it.
//!
//! Between them is a desk with room for one question for files and one for
//! lines. A newer one takes the place of the last, and the thread that
//! still looks for that one's answer leaves it.

use std::collections::VecDeque;
use std::io::{self, BufReader};
use std::net::Shutdown;
use std::ops::ControlFlow;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use file_work::{is_plain, lines};
use finding::ask::{Answer, Answered, Ask, Asked, Done, Find, Hello, LINES_MOST, VERSION};
use finding::question::Question;

use crate::bell::Tells;
use crate::keeper::Word;
use crate::questions::{Asker, Index, Known};
use crate::report::report;
use crate::service::Counted;
use crate::shared::{Hears, Shared};
use crate::store::{Result, Store, is_damage};

/// How often a program is told how the index is, at the most.
const STATUS_EVERY: Duration = Duration::from_secs(1);

/// How long the first questions wait for the index to be open.
const OPENS_WITHIN: Duration = Duration::from_secs(2);

/// How many orders to look again wait at the most.
const AGAIN_MOST: usize = 16;

/// What one program asked, and was not answered yet.
#[derive(Default)]
struct Desk {
    waiting: Mutex<Waiting>,
    changed: Condvar,
}

#[derive(Default)]
struct Waiting {
    find: Option<(u32, Find)>,
    lines: Option<AskedLines>,
    /// Answers that are ready.
    ready: VecDeque<Answered>,
    /// The question for the state of the index, and whether that is another
    /// than was last told.
    status: Option<u32>,
    status_is_new: bool,
    /// How many orders to look again are not carried out yet.
    orders: usize,
    is_over: bool,
}

/// A question for lines.
struct AskedLines {
    id: u32,
    question: Question,
    paths: Vec<String>,
}

/// What there is to do next for a program.
enum Next {
    Find(u32, Find),
    Lines(AskedLines),
    Say(Answered),
    Status(u32),
}

impl Desk {
    fn waiting(&self) -> MutexGuard<'_, Waiting> {
        // Nothing that holds the lock can fail half way.
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether a question for files is to be left unanswered.
    fn is_past_find(&self) -> bool {
        let waiting = self.waiting();
        waiting.find.is_some() || waiting.is_over
    }

    /// Whether one for lines is.
    fn is_past_lines(&self) -> bool {
        let waiting = self.waiting();
        waiting.find.is_some() || waiting.lines.is_some() || waiting.is_over
    }

    fn put(&self, change: impl FnOnce(&mut Waiting)) {
        change(&mut self.waiting());
        self.changed.notify_one();
    }

    /// Waits for what is next; none once the program is gone. The state of
    /// the index, which was told `said` last, is told again only a while
    /// after that.
    fn next(&self, said: Option<Instant>) -> Option<Next> {
        let mut waiting = self.waiting();
        loop {
            if waiting.is_over {
                return None;
            }
            if let Some(ready) = waiting.ready.pop_front() {
                return Some(Next::Say(ready));
            }
            if let Some((id, find)) = waiting.find.take() {
                return Some(Next::Find(id, find));
            }
            if let Some(asked) = waiting.lines.take() {
                return Some(Next::Lines(asked));
            }
            let due =
                said.map_or(Duration::ZERO, |said| STATUS_EVERY.saturating_sub(said.elapsed()));
            waiting = match waiting.status.filter(|_| waiting.status_is_new) {
                Some(id) if due.is_zero() => {
                    waiting.status_is_new = false;
                    return Some(Next::Status(id));
                }
                Some(_) => {
                    let waited = self.changed.wait_timeout(waiting, due);
                    waited.map_or_else(|broken| broken.into_inner().0, |(waiting, _)| waiting)
                }
                None => self.changed.wait(waiting).unwrap_or_else(PoisonError::into_inner),
            };
        }
    }
}

impl Hears for Desk {
    fn status_changed(&self) {
        self.put(|waiting| waiting.status_is_new = true);
    }
}

/// Serves the program at the other end of `stream`, until it is gone or
/// says something that makes no sense. `counted` is dropped then.
///
/// # Errors
///
/// When it cannot be begun.
pub fn serve(
    stream: UnixStream,
    shared: Arc<Shared>,
    tells: Tells<Word>,
    counted: Counted,
) -> io::Result<()> {
    let desk = Arc::new(Desk::default());
    let (reads, desk_of_reader) = (stream.try_clone()?, desk.clone());
    let told = tells.another()?;
    thread("asks", move || {
        // A line that is none ends the connection as its end does.
        let _ = hear(reads, &desk_of_reader, &told);
        desk_of_reader.put(|waiting| waiting.is_over = true);
    })?;
    thread("answers", move || {
        let mut answers =
            Answers { stream, desk, shared, tells, reader: None, known: Known::default() };
        // What cannot be written has nobody left to read it.
        let _ = answers.give();
        let _ = answers.stream.shutdown(Shutdown::Both);
        drop(counted);
    })
}

/// Runs `work` on a thread of its own.
///
/// # Errors
///
/// When there can be no more of them.
pub fn thread(name: &str, work: impl FnOnce() + Send + 'static) -> io::Result<()> {
    std::thread::Builder::new().name(name.into()).spawn(work).map(|_| ())
}

/// Puts what the program asks on its desk, until it asks no more.
fn hear(stream: UnixStream, desk: &Arc<Desk>, tells: &Tells<Word>) -> io::Result<()> {
    let mut stream = BufReader::new(stream);
    if lines::read(&mut stream)? != Some(Hello { version: VERSION }) {
        return Ok(());
    }
    while let Some(Asked { id, ask }) = lines::read(&mut stream)? {
        match ask {
            Ask::Find(find) => desk.put(|waiting| waiting.find = Some((id, find))),
            Ask::Lines { question, paths } if paths.len() <= LINES_MOST => {
                let asked = AskedLines { id, question, paths };
                desk.put(|waiting| waiting.lines = Some(asked));
            }
            Ask::Status => desk.put(|waiting| {
                (waiting.status, waiting.status_is_new) = (Some(id), true);
            }),
            Ask::Again { folder } if folder.as_deref().is_none_or(is_plain) => {
                desk.put(Waiting::order);
                let its = desk.clone();
                let done = Box::new(move |is_done| its.put(|waiting| waiting.did(id, is_done)));
                tells.tell(Word::Again(folder, done));
            }
            Ask::Lines { .. } | Ask::Again { .. } => {
                desk.put(|waiting| waiting.say(id, Answer::Refused));
            }
        }
    }
    Ok(())
}

impl Waiting {
    /// Has this be answered. One that asks more than it reads is let go.
    fn say(&mut self, id: u32, answer: Answer) {
        self.ready.push_back(Answered { id, answer });
        self.is_over |= self.ready.len() > AGAIN_MOST;
    }

    /// Notes one more order. One that gives them faster than they are carried
    /// out is let go.
    fn order(&mut self) {
        self.orders += 1;
        self.is_over |= self.orders > AGAIN_MOST;
    }

    /// Answers the order `id`, which was carried out or cannot be.
    fn did(&mut self, id: u32, is_done: bool) {
        self.orders -= 1;
        self.say(id, if is_done { Answer::Done(Done::default()) } else { Answer::Refused });
    }
}

/// The end that answers.
struct Answers {
    stream: UnixStream,
    desk: Arc<Desk>,
    shared: Arc<Shared>,
    tells: Tells<Word>,
    /// The index, opened to read it, with the number of the database.
    reader: Option<(u64, Store)>,
    known: Known,
}

impl Answers {
    /// Answers all there is to answer.
    fn give(&mut self) -> io::Result<()> {
        lines::write(&mut self.stream, &Hello { version: VERSION })?;
        self.shared.wait_for_index(OPENS_WITHIN);
        // Whoever connects is about to ask.
        self.make_ready();
        let hears: Arc<dyn Hears> = self.desk.clone();
        self.shared.tell(Arc::downgrade(&hears));
        let mut said_status = None;
        while let Some(next) = self.desk.next(said_status) {
            match next {
                Next::Say(answered) => lines::write(&mut self.stream, &answered)?,
                Next::Status(id) => {
                    said_status = Some(Instant::now());
                    let status = Box::new(self.shared.status());
                    self.say(id, Answer::Status(status))?;
                }
                Next::Find(id, find) => self.find(id, &find)?,
                Next::Lines(asked) => {
                    say_lines(&mut self.stream, &self.desk, &self.shared, &asked)?;
                }
            }
        }
        Ok(())
    }

    fn say(&mut self, id: u32, answer: Answer) -> io::Result<()> {
        lines::write(&mut self.stream, &Answered { id, answer })
    }

    /// Opens the index, unless it is open.
    fn open(&mut self) -> Result<()> {
        let database = self.shared.database();
        if self.reader.as_ref().map(|(number, _)| *number) != database {
            self.reader = None;
            if let Some(number) = database {
                self.reader = Some((number, Store::open_to_read(&self.shared.file)?));
            }
        }
        self.known.follow(self.shared.words());
        Ok(())
    }

    fn make_ready(&mut self) {
        self.shared.note_asked();
        let ready = self.open().and_then(|()| match &self.reader {
            Some((number, store)) => self.shared.with_shelf((*number, store), |_| ()),
            None => Ok(()),
        });
        if let Err(why) = ready {
            self.failed(&why);
        }
    }

    /// Notes that reading the index failed.
    fn failed(&mut self, why: &crate::store::Error) {
        let read = self.reader.take().map(|(number, _)| number);
        match read.or_else(|| self.shared.database()) {
            Some(number) if is_damage(why) => self.tells.tell(Word::Damaged(number)),
            _ => report(&format!("a question to the index: {why}")),
        }
    }

    fn find(&mut self, id: u32, find: &Find) -> io::Result<()> {
        self.shared.note_asked();
        if let Err(why) = self.open() {
            self.failed(&why);
        }
        let rules = self.shared.rules();
        let status = self.shared.status();
        let shared = self.shared.clone();
        let mut lost = None;
        let mut last = Ok(());
        let answer = {
            let reader = self.reader.as_ref();
            let shelf = |asks: &mut dyn FnMut(&crate::shelf::Shelf)| {
                reader.map_or(Ok(()), |(number, store)| shared.with_shelf((*number, store), asks))
            };
            let index = reader.map(|(_, store)| Index {
                store,
                shelf: &shelf,
                known: &mut self.known,
                unread: status.unread,
                half: status.does == finding::ask::Does::Names,
            });
            let mut asker = Asker { rules: &rules, reads: &*self.shared.reads, index };
            let (stream, desk) = (&mut self.stream, &self.desk);
            let found = asker.find(find, now(), &mut |answer| {
                if desk.is_past_find() {
                    return ControlFlow::Break(());
                }
                // Folders may be looked through for minutes, while what was
                // found in them is on the screen.
                let asked = desk.waiting().lines.take();
                last = lines::write(stream, &Answered { id, answer }).and_then(|()| {
                    asked.map_or(Ok(()), |asked| say_lines(stream, desk, &shared, &asked))
                });
                if last.is_ok() { ControlFlow::Continue(()) } else { ControlFlow::Break(()) }
            });
            found.unwrap_or_else(|why| {
                lost = Some(why);
                // What there is to say of an index that fails is that it is
                // not whole.
                Answer::Done(Done { half: true, ..Done::default() })
            })
        };
        if let Some(why) = lost {
            self.failed(&why);
        }
        last?;
        self.shared.note_asked();
        if self.desk.is_past_find() { Ok(()) } else { self.say(id, answer) }
    }
}

/// Reads the files that `asked` names for their lines and says those,
/// unless a newer question comes meanwhile.
fn say_lines(
    stream: &mut UnixStream,
    desk: &Desk,
    shared: &Shared,
    asked: &AskedLines,
) -> io::Result<()> {
    let rules = shared.rules();
    let asker = Asker { rules: &rules, reads: &*shared.reads, index: None };
    let AskedLines { id, question, paths } = asked;
    let wanted = finding::lines::Wanted::new(question);
    let mut found = Vec::new();
    for path in paths {
        if desk.is_past_lines() {
            return Ok(());
        }
        found.push(asker.line(&wanted, Path::new(path)));
    }
    lines::write(stream, &Answered { id: *id, answer: Answer::Lines(found) })
}

/// The time now, in seconds from 1970.
fn now() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    i64::try_from(since.as_secs()).unwrap_or(i64::MAX)
}
