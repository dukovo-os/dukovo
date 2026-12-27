// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is between a window and the thread that reads its folder: what the
//! window asks for, and what the thread tells.
//!
//! A call to a drive or to another computer may take a second or never
//! return, and nothing can end it. So nobody waits for the thread: it says
//! when it goes to work, and a clock beside what it tells says
//! [`Phase::Waiting`] when it was silent for [`PATIENCE`]. A thread that is
//! given up on is left where it is, to end when its call does, and
//! [`Errand::may_ask`] keeps a place that holds [`LEFT_MOST`] such threads
//! from getting more of them.

use std::os::fd::BorrowedFd;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::task::{Context, Poll, Wake, ready};
use std::time::{Duration, Instant};

use file_work::said::Why;
use futures_core::Stream;
use sysapi::poll::{PollFd, poll_until};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::time::Sleep;

use super::news::{News, Told};
use super::{Phase, Source, reader};
use crate::bell::Bell;
use crate::language::Language;
use crate::names::Name;
use crate::order::{Order, Ranking};
use crate::search::Search;

/// How long a thread may be silent at work before the window says that it
/// waits.
const PATIENCE: Duration = Duration::from_secs(1);
/// The most threads that are left behind in calls to one place.
const LEFT_MOST: usize = 8;

/// The threads that were given up on while they were in a call, each with
/// the place it asked. One that ended is gone from memory, which its entry
/// tells.
static LEFT: Mutex<Vec<(String, Weak<Errand>)>> = Mutex::new(Vec::new());

/// Nobody wants what the thread does any more: it ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Over;

/// What the window asks of the thread that reads its folder.
#[derive(Debug)]
pub(super) struct Line {
    pub(super) language: Language,
    /// How the window sorts the rows, as of the day it opened the folder.
    ranking: Mutex<Ranking>,
    wanted: Mutex<Wanted>,
    /// Counts what the window took out by itself. Whoever looks at the disk
    /// notes it first, and the window takes no notice of a file that was
    /// seen before it was taken out.
    turn: AtomicU64,
    /// The number of the thread that is heard; 0 while none is. What one
    /// that was given up on still tells is dropped.
    heard: AtomicU64,
    post: Mutex<Post>,
}

/// What is asked for.
#[derive(Clone, Debug, Default)]
pub(super) struct Wanted {
    /// The rows on the screen, whose facts come first.
    pub(super) seen: Arc<[Name]>,
    /// Whether the facts of every row are needed.
    pub(super) all: bool,
    /// Whether the time when each was made is one of them.
    pub(super) made: bool,
    /// Whether what folders hold is counted.
    pub(super) sizes: bool,
    /// Whether the folder is to be read once more.
    pub(super) again: bool,
    /// Rows to look at once more: the window knows that something was done
    /// with them.
    pub(super) look_at: Vec<Name>,
    /// What is looked for, in a search.
    pub(super) search: Option<Arc<Search>>,
    /// Whether the search is to go on. What it found stays when it is not.
    pub(super) looks: bool,
}

/// Where the thread is reached, and where it tells.
#[derive(Debug, Default)]
struct Post {
    /// How many threads there were.
    started: u64,
    /// The one that works now.
    errand: Option<Arc<Errand>>,
    /// For a thread that is to go on for one that was given up on.
    listener: Option<Listener>,
}

/// Whoever hears the news of a [`Line`].
#[derive(Clone, Debug)]
struct Listener {
    /// The number of the first thread that told it, by which it is known.
    first: u64,
    source: Source,
    sender: UnboundedSender<(u64, Mark)>,
}

/// What a thread says.
#[derive(Debug)]
enum Mark {
    /// It found something.
    News(News),
    /// A helper of it did, which says nothing about the thread itself.
    Aside(News),
    /// It goes to work: from now on it may be in a call that does not
    /// return.
    Busy,
    /// It has done what there is to do.
    Rest,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // What a thread that panicked left is whole: no change is in two steps.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Line {
    pub(super) fn new(ranking: Ranking, sizes: bool) -> Line {
        let (all, made) = (ranking.order.needs_facts(), ranking.order.needs_made());
        Line {
            language: ranking.language.clone(),
            ranking: Mutex::new(ranking),
            wanted: Mutex::new(Wanted { all, made, sizes, ..Wanted::default() }),
            turn: AtomicU64::new(0),
            heard: AtomicU64::new(0),
            post: Mutex::default(),
        }
    }

    /// The line of a folder in English that is sorted by `order`, for a test.
    #[cfg(test)]
    pub(super) fn for_test(order: Order, sizes: bool) -> Line {
        let now = "2026-12-24T12:00:00Z".parse().expect("a time");
        Line::new(Ranking::new(order, Language::new("en-US"), now), sizes)
    }

    /// Asks for the facts of the rows `names` before those of others.
    pub(super) fn want(&self, names: Vec<Name>) {
        self.ask(|wanted| wanted.seen = names.into());
    }

    /// The rows are sorted by `order` from now on: asks for the facts it
    /// needs of every row, or no longer.
    pub(super) fn want_for(&self, order: Order) {
        locked(&self.ranking).order = order;
        self.ask(|wanted| {
            (wanted.all, wanted.made) = (order.needs_facts(), order.needs_made());
        });
    }

    /// How the window sorts the rows.
    pub(super) fn ranking(&self) -> Ranking {
        locked(&self.ranking).clone()
    }

    /// Asks for what folders hold, or no longer.
    pub(super) fn want_sizes(&self, sizes: bool) {
        self.ask(|wanted| wanted.sizes = sizes);
    }

    /// Asks for another look at the rows `names`.
    pub(super) fn look_at(&self, names: impl IntoIterator<Item = Name>) {
        self.ask(|wanted| wanted.look_at.extend(names));
    }

    /// Asks for what fits `search`.
    pub(super) fn look_for(&self, search: Arc<Search>) {
        self.ask(|wanted| (wanted.search, wanted.looks) = (Some(search), true));
    }

    /// Asks for no more than was found.
    pub(super) fn end_search(&self) {
        self.ask(|wanted| wanted.looks = false);
    }

    /// The window took rows out by itself: what was seen before this moment
    /// says nothing about them. Gives the moment.
    pub(super) fn next_turn(&self) -> u64 {
        self.turn.fetch_add(1, Ordering::AcqRel) + 1
    }

    /// The moment a look at the disk begins at.
    pub(super) fn turn(&self) -> u64 {
        self.turn.load(Ordering::Acquire)
    }

    fn ask(&self, change: impl FnOnce(&mut Wanted)) {
        change(&mut locked(&self.wanted));
        if let Some(errand) = &locked(&self.post).errand {
            errand.bell.ring();
        }
    }

    /// What is asked for; what is to be done once is taken.
    pub(super) fn wanted(&self) -> Wanted {
        let mut wanted = locked(&self.wanted);
        let taken = wanted.clone();
        (wanted.again, wanted.look_at) = (false, Vec::new());
        taken
    }

    /// Has the folder read again, by a new thread if the last was given up
    /// on.
    pub(super) fn read_again(self: &Arc<Line>) {
        self.ask(|wanted| (wanted.again, wanted.looks) = (true, true));
        let mut post = locked(&self.post);
        if post.errand.is_none()
            && let Some(listener) = post.listener.clone()
        {
            self.begin(&mut post, listener);
        }
    }

    /// Gives up on the thread, whatever it does.
    pub(super) fn stop(&self) {
        self.end(&mut locked(&self.post));
    }

    fn end(&self, post: &mut Post) {
        self.heard.store(0, Ordering::Release);
        if let Some(errand) = post.errand.take() {
            errand.give_up();
        }
    }

    /// Starts a thread that tells `listener`.
    fn begin(self: &Arc<Line>, post: &mut Post, listener: Listener) {
        post.started += 1;
        let number = post.started;
        self.heard.store(number, Ordering::Release);
        let Listener { source, sender, .. } = listener;
        let started = Bell::new().and_then(|bell| {
            let errand = Arc::new(Errand::new(number, bell, sender.clone()));
            let (line, own) = (Arc::clone(self), Arc::clone(&errand));
            let work = move || reader::run(&line, &own, source, number == 1);
            std::thread::Builder::new().name("folder".to_owned()).spawn(work)?;
            Ok(errand)
        });
        match started {
            Ok(errand) => post.errand = Some(errand),
            // Out of threads or descriptors: "Try again" may find some.
            Err(error) => {
                let told = Told::Phase(Phase::Trouble(Why::Other(error.to_string())));
                let _ = sender.send((number, Mark::News(told.into())));
            }
        }
    }
}

/// The work of one thread, from its start until nobody wants it any more.
#[derive(Debug)]
pub(super) struct Errand {
    number: u64,
    bell: Bell,
    over: AtomicBool,
    /// Whether it is at work, and so may be in a call.
    busy: AtomicBool,
    /// Where the drive or the computer is attached that it asks.
    place: Mutex<String>,
    sender: UnboundedSender<(u64, Mark)>,
}

impl Errand {
    fn new(number: u64, bell: Bell, sender: UnboundedSender<(u64, Mark)>) -> Errand {
        let (over, busy) = (AtomicBool::new(false), AtomicBool::new(false));
        Errand { number, bell, over, busy, place: Mutex::default(), sender }
    }

    /// Lets the thread end, and notes it if it may not for a while.
    fn give_up(self: &Arc<Errand>) {
        // Either this sees that the thread is at work, or the thread sees
        // that it is over before it is: both write first and read then.
        self.over.store(true, Ordering::SeqCst);
        self.bell.ring();
        if self.busy.load(Ordering::SeqCst) {
            let place = locked(&self.place).clone();
            locked(&LEFT).push((place, Arc::downgrade(self)));
        }
    }

    /// Whether another thread may wait for what is attached at `place`,
    /// which this one is about to ask.
    pub(super) fn may_ask(&self, place: &str) -> bool {
        place.clone_into(&mut locked(&self.place));
        let mut left = locked(&LEFT);
        left.retain(|(_, errand)| errand.strong_count() > 0);
        left.iter().filter(|(there, _)| there == place).count() < LEFT_MOST
    }

    /// Whether the thread is to go on. It asks between any two calls that
    /// may take long.
    pub(super) fn check(&self) -> Result<(), Over> {
        if self.over.load(Ordering::SeqCst) { Err(Over) } else { Ok(()) }
    }

    /// Tells the window something.
    pub(super) fn tell(&self, told: Told) -> Result<(), Over> {
        self.check()?;
        self.say(Mark::News(told.into()))
    }

    /// Tells the window something that a helper of the thread found.
    pub(super) fn tell_aside(&self, told: Told) -> Result<(), Over> {
        self.check()?;
        self.say(Mark::Aside(told.into()))
    }

    /// The thread goes to work.
    pub(super) fn busy(&self) -> Result<(), Over> {
        let was = self.busy.swap(true, Ordering::SeqCst);
        self.check()?;
        if was { Ok(()) } else { self.say(Mark::Busy) }
    }

    /// The thread has done what there is to do.
    pub(super) fn rest(&self) -> Result<(), Over> {
        if self.busy.swap(false, Ordering::SeqCst) { self.say(Mark::Rest) } else { Ok(()) }
    }

    fn say(&self, mark: Mark) -> Result<(), Over> {
        self.sender.send((self.number, mark)).map_err(|_| Over)
    }

    /// Has the thread sleep until the window wants something else or nothing
    /// more, `watched` has something to read, or it is `until`.
    pub(super) fn sleep(
        &self,
        watched: Option<BorrowedFd<'_>>,
        until: Option<Instant>,
    ) -> Result<(), Over> {
        let mut fds =
            [PollFd::new(self.bell.fd(), libc::POLLIN), PollFd::optional(watched, libc::POLLIN)];
        // A poll that failed is one that woke for nothing.
        let _ = poll_until(&mut fds, until);
        if fds[0].revents() != 0 {
            self.bell.heard();
        }
        self.check()
    }

    /// Has the thread sleep for `time`, whatever the window wants.
    pub(super) fn pause(&self, time: Duration) -> Result<(), Over> {
        let until = Instant::now() + time;
        while Instant::now() < until {
            self.sleep(None, Some(until))?;
        }
        Ok(())
    }
}

/// What the thread waits for beside the disk, such as docd, rings its bell.
impl Wake for Errand {
    fn wake(self: Arc<Errand>) {
        self.bell.ring();
    }
}

/// Starts the thread that reads `source`, and gives what it tells for as
/// long as somebody listens.
pub(super) fn start(line: &Arc<Line>, source: Source) -> impl Stream<Item = News> + Send + use<> {
    let (sender, marks) = unbounded_channel();
    let mut post = locked(&line.post);
    line.end(&mut post);
    let first = post.started + 1;
    let listener = Listener { first, source, sender };
    post.listener = Some(listener.clone());
    line.begin(&mut post, listener);
    drop(post);
    let line = Arc::clone(line);
    Heard { line, first, marks, alarm: None, phase: Phase::Reading, waiting: false, next: None }
}

/// What the thread tells, with [`Phase::Waiting`] put in where it is silent.
struct Heard {
    line: Arc<Line>,
    /// Which of the line's listeners it is.
    first: u64,
    marks: UnboundedReceiver<(u64, Mark)>,
    /// Rings when the thread with this number is at work and was silent for
    /// too long.
    alarm: Option<(u64, Pin<Box<Sleep>>)>,
    /// How the folder was before the window began to wait.
    phase: Phase,
    waiting: bool,
    /// What comes after that phase was told again.
    next: Option<News>,
}

impl Heard {
    /// Whether the thread with the number `number` is the one to hear.
    fn hears(&self, number: u64) -> bool {
        self.line.heard.load(Ordering::Acquire) == number
    }

    /// Takes in what the thread with the number `number` says, and gives
    /// what the window hears of it.
    fn take(&mut self, number: u64, mark: Mark) -> Option<News> {
        let (news, rests) = match mark {
            Mark::Aside(news) => return Some(news),
            Mark::News(news) => (Some(news), false),
            Mark::Busy => (None, false),
            Mark::Rest => (None, true),
        };
        self.alarm = (!rests).then(|| (number, Box::pin(tokio::time::sleep(PATIENCE))));
        let waited = std::mem::take(&mut self.waiting);
        if let Some(Told::Phase(phase)) = news.as_ref().map(|news| &*news.0) {
            self.phase = phase.clone();
            return news;
        }
        if waited {
            self.next = news;
            return Some(Told::Phase(self.phase.clone()).into());
        }
        news
    }
}

impl Stream for Heard {
    type Item = News;

    fn poll_next(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<News>> {
        if let Some(news) = self.next.take() {
            return Poll::Ready(Some(news));
        }
        while let Poll::Ready(said) = self.marks.poll_recv(context) {
            // The line has a sender for as long as this listens.
            let Some((number, mark)) = said else { return Poll::Ready(None) };
            if self.hears(number)
                && let Some(news) = self.take(number, mark)
            {
                return Poll::Ready(Some(news));
            }
        }
        let Some((number, alarm)) = &mut self.alarm else { return Poll::Pending };
        ready!(alarm.as_mut().poll(context));
        let number = *number;
        self.alarm = None;
        if !self.hears(number) {
            return Poll::Pending;
        }
        self.waiting = true;
        Poll::Ready(Some(Told::Phase(Phase::Waiting).into()))
    }
}

impl Drop for Heard {
    fn drop(&mut self) {
        let mut post = locked(&self.line.post);
        if post.listener.as_ref().is_some_and(|listener| listener.first == self.first) {
            post.listener = None;
            self.line.end(&mut post);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::order::Order;
    use std::sync::Arc;
    use std::sync::atomic::Ordering;

    use futures_core::Stream;
    use tokio::runtime::Runtime;
    use tokio::sync::mpsc::unbounded_channel;

    use super::{Errand, Heard, LEFT_MOST, Line, Mark, Over, Phase, Told};
    use crate::bell::Bell;

    fn heard(line: &Arc<Line>) -> (Heard, Errand) {
        let (sender, marks) = unbounded_channel();
        let (line, phase) = (Arc::clone(line), Phase::Reading);
        let heard = Heard { line, first: 1, marks, alarm: None, phase, waiting: false, next: None };
        (heard, Errand::new(1, Bell::new().unwrap(), sender))
    }

    fn runtime() -> Runtime {
        tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap()
    }

    /// The phase the window hears of next, or what else it hears.
    fn next(runtime: &Runtime, heard: &mut Heard) -> Option<Phase> {
        let news = runtime.block_on(std::future::poll_fn(|context| {
            std::pin::Pin::new(&mut *heard).poll_next(context)
        }));
        match &*news.expect("the thread is there").0 {
            Told::Phase(phase) => Some(phase.clone()),
            _ => None,
        }
    }

    #[test]
    fn a_thread_that_is_silent_at_work_shows_as_waiting_until_it_speaks() {
        let line = Arc::new(Line::for_test(Order::default(), false));
        line.heard.store(1, Ordering::Release);
        let ((mut heard, errand), runtime) = (heard(&line), runtime());
        errand.busy().unwrap();
        errand.tell(Told::Phase(Phase::Ready)).unwrap();
        assert_eq!(next(&runtime, &mut heard), Some(Phase::Ready));
        assert_eq!(next(&runtime, &mut heard), Some(Phase::Waiting));
        // What a helper found says nothing about the thread.
        errand.tell_aside(Told::Inside(Vec::new())).unwrap();
        assert_eq!(next(&runtime, &mut heard), None);
        assert!(heard.waiting);
        errand.tell(Told::Facts(1, 2)).unwrap();
        assert_eq!(next(&runtime, &mut heard), Some(Phase::Ready));
        assert_eq!(next(&runtime, &mut heard), None);
    }

    #[test]
    fn a_thread_that_rests_or_was_given_up_on_is_not_waited_for() {
        let line = Arc::new(Line::for_test(Order::default(), false));
        line.heard.store(1, Ordering::Release);
        let ((mut heard, errand), runtime) = (heard(&line), runtime());
        let mut hear = || {
            let mut context = std::task::Context::from_waker(std::task::Waker::noop());
            let _entered = runtime.enter();
            std::pin::Pin::new(&mut heard).poll_next(&mut context).is_ready()
        };
        errand.busy().unwrap();
        errand.rest().unwrap();
        assert!(!hear());
        errand.sender.send((1, Mark::Busy)).unwrap();
        line.stop();
        errand.sender.send((1, Mark::News(Told::Phase(Phase::Ready).into()))).unwrap();
        assert!(!hear(), "news of a thread that was stopped");
        assert!(heard.alarm.is_none());
    }

    #[test]
    fn a_place_that_keeps_threads_gets_no_more_of_them() {
        let errand = || {
            let (sender, marks) = unbounded_channel();
            // The window listens as long as the test runs.
            std::mem::forget(marks);
            Arc::new(Errand::new(1, Bell::new().unwrap(), sender))
        };
        let (place, other) = ("/network/a-place-of-this-test", "/network/another");
        let stuck: Vec<_> = (0..LEFT_MOST).map(|_| errand()).collect();
        for errand in &stuck {
            assert!(errand.may_ask(place));
            errand.busy().unwrap();
            errand.give_up();
            assert_eq!(errand.check(), Err(Over));
        }
        assert!(!errand().may_ask(place));
        assert!(errand().may_ask(other));
        // One that rests is not stuck when it is given up on.
        let resting = errand();
        assert!(resting.may_ask(other));
        resting.give_up();
        // The place answered at last.
        drop(stuck);
        assert!(errand().may_ask(place));
    }
}
