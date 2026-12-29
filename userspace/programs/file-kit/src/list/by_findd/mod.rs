// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The files that a search found, which findd(8) says (ADR 1230).
//!
//! The person types, and each letter is another question. The rows of the
//! last one stay until those of the next are there, which takes the index a
//! few milliseconds, so nothing flickers. A folder that is in no index is
//! looked through by findd, and its files come as they are met. Where no
//! findd answers, the thread looks through the folders itself.
//!
//! findd says which files fit. What else a row shows of a file is asked
//! from the disk in [`rows`].

mod first;
mod rows;
#[cfg(test)]
mod tests;

use std::convert::Infallible;
use std::ops::ControlFlow;
use std::os::fd::AsFd;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use file_work::is_in;
use finding::ask::{Answer, Ask, Done, Find, MOST, Row};
use finding::client::{Answers, Asks, connect};
use finding::text::PlainText;
use finding::walk::{self, Look};
use sysapi::poll::{PollFd, poll_until};

pub use self::first::Firsts;
use self::rows::Rows;
use super::Phase;
use super::line::{Errand, Line, Over};
use super::news::Told;
use crate::names::Name;
use crate::search::{Finder, Progress, Search};

/// How many files are asked for at each letter. Once the person rests and
/// there are more, all are.
const AT_FIRST: u32 = 500;
/// How long the files of a new question are gathered at the most before
/// they take the place of those of the last.
const GATHER: Duration = Duration::from_millis(50);
/// How long answers are taken in before the rows are seen to.
const PIECE: Duration = Duration::from_millis(50);
/// How long after something was done with a file the question is asked
/// again: the index hears of it by then.
const AGAIN: Duration = Duration::from_millis(500);

/// A question that is being answered.
struct Open {
    find: Find,
    /// The number findd knows it by; none where this thread looks itself.
    id: Option<u32>,
    since: Instant,
    /// The window's turn when it was asked.
    turn: u64,
    /// Whether it is the one that was asked last, so that the rows are right
    /// until all of the answer is there.
    again: bool,
    /// Whether some of its files are shown.
    shown: bool,
    /// Whether a findd ended while it was asked this.
    lost: bool,
    files: Vec<Row>,
    done: Option<Done>,
}

/// What the window wants that is not done yet.
#[derive(Default)]
struct Wants {
    search: Option<Arc<Search>>,
    /// Whether the question is to be asked again.
    again: bool,
    /// Whether the person ended the search.
    ended: bool,
}

struct Results<'a> {
    line: &'a Line,
    errand: &'a Arc<Errand>,
    finder: &'a Finder,
    findd: Option<(Asks, Answers)>,
    wants: Wants,
    /// What is looked for.
    search: Option<Arc<Search>>,
    open: Option<Open>,
    /// The question for the lines of these rows, at findd.
    lines: Option<(u32, Vec<Name>)>,
    rows: Rows<'a>,
    progress: Progress,
    /// What the window was told of that last.
    told: Progress,
    /// When the question is asked again, since something was done.
    again_at: Option<Instant>,
    /// Whether folders were looked through for the last question.
    walked: bool,
}

/// Lists what the window looks for until `errand` is over. `first` says
/// that the window has no rows yet.
pub(super) fn run(
    line: &Line,
    errand: &Arc<Errand>,
    finder: &Finder,
    first: bool,
) -> Result<Infallible, Over> {
    let mut results = Results {
        line,
        errand,
        finder,
        findd: None,
        wants: Wants::default(),
        search: None,
        open: None,
        lines: None,
        rows: Rows::new(line, errand, !first),
        progress: Progress::default(),
        told: Progress::default(),
        again_at: None,
        walked: false,
    };
    loop {
        results.follow()?;
        results.hear()?;
        results.show()?;
        let has_rows = results.rows.look()?;
        let has_lines = results.ask_lines()?;
        if !(has_rows || has_lines) {
            results.sleep()?;
        }
    }
}

/// The time now, in seconds from 1970.
fn now() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    i64::try_from(since.as_secs()).unwrap_or(i64::MAX)
}

impl Results<'_> {
    /// Notes what the window wants by now.
    fn take_wants(&mut self) {
        let wanted = self.line.wanted();
        self.rows.want(&wanted);
        if !wanted.look_at.is_empty() && wanted.looks && self.progress.walked.is_empty() {
            self.again_at = Some(Instant::now() + AGAIN);
        }
        self.wants.again |= wanted.again;
        self.wants.ended = !wanted.looks;
        self.wants.search = wanted.search;
    }

    /// Whether what is being answered is wanted no longer.
    fn is_past(&self) -> bool {
        self.wants.ended || self.wants.search != self.search
    }

    /// Does what the window wants.
    fn follow(&mut self) -> Result<(), Over> {
        self.take_wants();
        if self.wants.search != self.search {
            self.search.clone_from(&self.wants.search);
            self.wants.again = false;
            self.progress = Progress::default();
            return self.begin(self.at_first(), false, Instant::now());
        }
        if self.wants.ended && self.open.is_some() {
            return self.end();
        }
        let is_due = self.again_at.is_some_and(|at| at <= Instant::now());
        if self.open.is_none() && (is_due || self.wants.again) {
            // Only the person who asks for it is to see it at work.
            self.progress.is_done &= !std::mem::take(&mut self.wants.again);
            return self.begin(MOST, true, Instant::now());
        }
        Ok(())
    }

    /// How many files are asked for at first. All, where folders are looked
    /// through: that may take minutes, and is not to be done twice.
    fn at_first(&self) -> u32 {
        let home = &self.finder.home;
        let looks = self.search.as_ref().is_some_and(|search| {
            let folders = search.folders(home);
            search.reads || search.hidden || folders.iter().any(|folder| !is_in(folder, home))
        });
        if looks || self.walked { MOST } else { AT_FIRST }
    }

    /// Asks for the first `most` files, `again` where the same was asked
    /// before.
    fn begin(&mut self, most: u32, again: bool, since: Instant) -> Result<(), Over> {
        let Some(search) = self.search.clone() else { return Ok(()) };
        let find = search.find(&self.finder.home, most);
        self.rows.begin(&search, &find, again);
        self.again_at = None;
        self.progress.is_stopped = false;
        let (turn, files) = (self.line.turn(), Vec::new());
        let done = find.question.is_empty().then(Done::default);
        let is_done = done.is_some();
        let (id, shown, lost) = (None, false, false);
        self.open = Some(Open { find, id, since, turn, again, shown, lost, files, done });
        self.errand.busy()?;
        if is_done { Ok(()) } else { self.ask() }
    }

    /// Asks findd, or looks for the files itself.
    fn ask(&mut self) -> Result<(), Over> {
        // The findd of before may have ended.
        for _ in 0..2 {
            let Some(open) = &mut self.open else { return Ok(()) };
            if self.findd.is_none() {
                self.findd = connect(&self.finder.socket).ok();
            }
            let Some((asks, _)) = &mut self.findd else { break };
            if let Ok(id) = asks.ask(Ask::Find(open.find.clone())) {
                open.id = Some(id);
                // A question for files ends one for lines.
                self.lines = None;
                return Ok(());
            }
            self.leave_findd();
        }
        self.walk()
    }

    /// Leaves the connection, which ends what findd does for it.
    fn leave_findd(&mut self) {
        if let Some((asks, _)) = self.findd.take() {
            asks.close();
        }
        self.lines = None;
    }

    /// Looks through the folders without findd.
    fn walk(&mut self) -> Result<(), Over> {
        let Some(find) = self.open.as_ref().map(|open| open.find.clone()) else { return Ok(()) };
        let mut found = walk::Found::default();
        let mut over = Ok(());
        let mut say = |answer| {
            self.take(answer);
            over = self.go_on();
            if over.is_err() || self.is_past() {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        };
        let mut ends = ControlFlow::Continue(());
        for folder in &find.folders {
            let (question, hidden) = (&find.question, find.hidden);
            let look = Look { folder, without: &[], hidden, question, now: now() };
            ends = found.walk(&look, &find, &mut PlainText, &mut say);
            if ends.is_break() {
                break;
            }
        }
        if ends.is_continue() {
            ends = found.say_near(&mut say);
        }
        over?;
        if ends.is_continue() {
            self.take(Answer::Done(Done { walked: find.folders, ..found.done }));
        }
        Ok(())
    }

    /// Sees to the window while this thread itself looks for files.
    fn go_on(&mut self) -> Result<(), Over> {
        self.errand.check()?;
        self.take_wants();
        self.show()?;
        self.rows.look()?;
        self.ask_lines()?;
        Ok(())
    }

    /// Ends the question with what was found.
    fn end(&mut self) -> Result<(), Over> {
        self.leave_findd();
        self.progress.is_stopped = true;
        if let Some(open) = &mut self.open {
            open.done.get_or_insert_default();
        }
        self.show()
    }

    /// Takes in the answers of findd that are there.
    fn hear(&mut self) -> Result<(), Over> {
        let until = Instant::now() + PIECE;
        while Instant::now() < until {
            let Some((_, answers)) = &mut self.findd else { return Ok(()) };
            if !answers.has_more() {
                let mut fds = [PollFd::new(answers.as_fd(), libc::POLLIN)];
                // A poll that failed is one that found nothing.
                let _ = poll_until(&mut fds, Some(Instant::now()));
                if fds[0].revents() == 0 {
                    return Ok(());
                }
            }
            let Some(Ok(answered)) = answers.next() else { return self.lost() };
            if self.open.as_ref().is_some_and(|open| open.id == Some(answered.id)) {
                self.take(answered.answer);
            } else if let Answer::Lines(lines) = answered.answer
                && let Some((_, names)) = self.lines.take_if(|(id, _)| *id == answered.id)
            {
                self.rows.fill_in(names.into_iter().zip(lines))?;
            }
        }
        Ok(())
    }

    /// findd ended while it was asked something, or between two questions.
    fn lost(&mut self) -> Result<(), Over> {
        self.leave_findd();
        let Some(open) = self.open.as_mut().filter(|open| open.done.is_none()) else {
            return Ok(());
        };
        open.id = None;
        open.files.clear();
        // One that ends at each question would be asked forever.
        if std::mem::replace(&mut open.lost, true) { self.walk() } else { self.ask() }
    }

    fn take(&mut self, answer: Answer) {
        let Some(open) = &mut self.open else { return };
        match answer {
            Answer::Found(files) => open.files.extend(files),
            Answer::Looking { folder, seen } => self.progress.looking = Some((folder, seen)),
            Answer::Done(done) => open.done = Some(done),
            // It is asked nothing that it could not take.
            Answer::Refused => open.done = Some(Done::default()),
            Answer::Lines(_) | Answer::Status(_) => {}
        }
    }

    /// Shows the files that were found, once it is time for that.
    fn show(&mut self) -> Result<(), Over> {
        let Some(open) = &mut self.open else { return Ok(()) };
        let is_new = !open.shown;
        let waits = is_new && (open.again || open.since.elapsed() < GATHER);
        if waits && open.done.is_none() {
            let looks = open.again && self.progress.looking.is_some();
            return if looks { self.tell_progress() } else { Ok(()) };
        }
        open.shown = true;
        // What was there before leaves with the first that take its place,
        // or, where it is the answer to the same question, at its end.
        let is_stopped = self.progress.is_stopped;
        let leaves = if open.again { open.done.is_some() && !is_stopped } else { is_new };
        self.rows.show(open.turn, &std::mem::take(&mut open.files), is_new, leaves)?;
        let Some(done) = open.done.take() else { return self.tell_progress() };
        let Open { find, since, again, .. } = &*open;
        let (since, again, is_all) = (*since, *again, find.most >= MOST);
        let is_whole = is_all || done.found <= self.rows.len() as u64;
        self.open = None;
        if !(is_whole || is_stopped) {
            // The first are there, so now all may come.
            return self.begin(MOST, true, since);
        }
        // Asked again for what was done with a file, it takes as long as it
        // took before.
        if !(again && self.progress.is_done) {
            self.progress.took = since.elapsed();
        }
        let Done { found, walked, by_name, unread, half, unlisted, first_unlisted, unproved } =
            done;
        self.walked = !walked.is_empty();
        // It counts files that went since, and none where it was stopped.
        let is_more = found > u64::from(MOST) && !is_stopped;
        let found = if is_more { found } else { self.rows.len() as u64 };
        // A place without an index is not looked through once more for each
        // file that something is done with.
        self.again_at.take_if(|_| !walked.is_empty());
        let progress = std::mem::take(&mut self.progress);
        let looking = None;
        self.progress = Progress {
            is_done: true,
            looking,
            found,
            walked,
            by_name,
            unread,
            half,
            unlisted,
            first_unlisted,
            unproved,
            ..progress
        };
        self.tell_progress()?;
        self.errand.tell(Told::Phase(Phase::Ready))
    }

    /// Tells the window how far it is, if that is new.
    fn tell_progress(&mut self) -> Result<(), Over> {
        if self.told == self.progress {
            return Ok(());
        }
        self.told.clone_from(&self.progress);
        self.errand.tell(Told::Search(self.progress.clone()))
    }

    /// Asks for the lines of the rows on the screen that were found by what
    /// is inside them. Without findd it reads some itself, and says whether
    /// there are more.
    fn ask_lines(&mut self) -> Result<bool, Over> {
        if self.lines.is_some() || self.open.as_ref().is_some_and(|open| !open.shown) {
            return Ok(false);
        }
        let names = self.rows.without_lines();
        let Some(search) = self.search.as_ref().filter(|_| !names.is_empty()) else {
            return Ok(false);
        };
        let question = search.question();
        let Some((asks, _)) = &mut self.findd else {
            self.rows.read_lines(&question, names)?;
            return Ok(true);
        };
        let paths = names.iter().map(ToString::to_string).collect();
        // One that is gone is noticed where its answers are waited for.
        self.lines = asks.ask(Ask::Lines { question, paths }).ok().map(|id| (id, names));
        Ok(false)
    }

    /// Sleeps until there is something to do.
    fn sleep(&mut self) -> Result<(), Over> {
        let until = if let Some(open) = &self.open {
            (!open.shown && !open.again).then(|| open.since + GATHER)
        } else {
            self.errand.rest()?;
            self.again_at
        };
        self.errand.sleep(self.findd.as_ref().map(|(_, answers)| answers.as_fd()), until)
    }
}
