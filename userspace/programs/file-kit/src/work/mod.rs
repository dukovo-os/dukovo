// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The client of docd(8), the service that does a person's work on files,
//! and the words for that work.
//!
//! A program has one [`Docd`], and hands copies of it to whoever needs one:
//! they share a connection, which is made when something is first asked and
//! again when docd ended. A request gives a [`Told`], a stream of what docd
//! answers:
//!
//! ```ignore
//! let copies = chosen.map(|item| item.planned(folder, Some(join(to, &item.name))));
//! cx.stream(self.docd.act(Act::Copy, copies.collect()), Command::Copied);
//! ```
//!
//! What is done within half a second gives one [`Step::Ended`]; what takes
//! longer gives its job's number first, and [`Step::GoesOn`] once a window may
//! show it. A window that goes away in between stops nothing. The list of all
//! jobs ([`Docd::jobs`], [`Jobs`]) and what can be undone ([`Docd::back`]) are
//! followed the same way, once for a program. What docd knows of apps and the
//! files in their hands ([`Docd::open`]) is asked for one at a time, and so is
//! what is inside a file ([`Docd::preview`]).
//!
//! When nothing that is asked is done, `log docd` says what docd made of it.

mod apps;
mod asked;
mod client;
mod inside;
pub mod jobs;
#[cfg(test)]
pub(crate) mod played;
#[cfg(test)]
mod tests;
mod thread;
mod thrown;
pub mod words;

use std::future::poll_fn;
use std::path::PathBuf;
use std::pin::{Pin, pin};
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker, ready};
use std::thread::{Thread, current, park_timeout};
use std::time::{Duration, Instant};

use file_work::allow::Refused;
use file_work::apps as hands;
use file_work::ask::{Ask, Back, End, Items, Refusal, Say, Saying, Trashed, Work};
use file_work::plan::{Act, Item};
use file_work::said::{Clash, Entry, Left};
use futures_core::Stream;
use tokio::sync::mpsc::UnboundedReceiver;

pub use apps::Starts;
pub use asked::{Asked, Then, Working};
pub(crate) use client::NoLook;
use client::{Client, Dropped};
pub(crate) use inside::Asking;
pub use inside::{Inside, Shown};
pub use jobs::{Jobs, JobsNews};
pub use thrown::Thrown;

/// Why docd did not do or say what it was asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// It is not there.
    NoService,
    /// It says why.
    Refused(Refusal),
    /// It says why of files and apps.
    App(hands::Refused),
}

impl Failure {
    /// Whether the person closed the prompt themselves, and needs no notice
    /// of it.
    #[must_use]
    pub fn is_canceled(&self) -> bool {
        *self == Failure::Refused(Refusal::NotAllowed(Refused::Canceled))
    }
}

/// One answer to work that was asked for.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// It is in the list of jobs under this number: it was not done within
    /// half a second, it waits for an answer, or it left something out.
    Job(u64),
    /// The job is under way and asks no administrator, or was allowed: a
    /// window can show it now. Comes at most once, after its number, and
    /// only in a program that follows the jobs ([`Docd::jobs`]). It is told
    /// here as well as in the list so that what opens for it opens for the
    /// person who asked, in front of what they see.
    GoesOn,
    /// The job waits for an answer about names that are taken where they go.
    /// Comes after [`Step::GoesOn`] and for the same reason, each time that
    /// the job begins to wait: the question opens in front of the window
    /// with the work.
    Names {
        /// The job's number.
        job: u64,
        /// How many names it is about.
        count: u64,
    },
    /// The job waits for the password of an archive, and there is a window to
    /// ask for it. Comes as [`Step::Names`] does, each time that the job
    /// begins to wait. A password that is wrong leaves it waiting, which its
    /// row in the list says.
    Locked {
        /// The job's number.
        job: u64,
    },
    /// It ended, and this is how. Nothing follows.
    Ended(Box<End>),
    /// It was not done. Nothing follows.
    Refused(Failure),
    /// docd ended before the work did. Nothing follows: the next docd lists
    /// a job that was cut off.
    Lost,
}

/// How long what was done is offered to be undone, which Ctrl+Z does for
/// longer.
pub const UNDO_FOR: Duration = Duration::from_secs(8);

/// What docd answers to one request, as it comes: a stream for
/// [`Cx::stream`](dukui::Cx::stream) or a subscription. Letting go of it
/// stops no work.
#[derive(Debug)]
#[must_use = "what docd answers is lost with it"]
pub struct Told<T> {
    answers: UnboundedReceiver<T>,
    /// For what is followed: docd need not go on telling.
    #[expect(dead_code, reason = "it does its work when it is dropped")]
    dropped: Option<Dropped>,
}

impl<T> Stream for Told<T> {
    type Item = T;

    fn poll_next(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<T>> {
        self.answers.poll_recv(context)
    }
}

impl<T> Told<T> {
    /// Waits `at_most` this long for the next answer, for what a window
    /// cannot be made without.
    pub fn wait(&mut self, at_most: Duration) -> Option<T> {
        wait_for(poll_fn(|context| self.answers.poll_recv(context)), at_most).flatten()
    }

    /// The same, with None at the end, once docd says no more.
    pub fn with_end(self) -> WithEnd<T> {
        WithEnd(Some(self))
    }
}

/// Waits `at_most` this long for the answer to what docd is `asked`, on a
/// thread that may.
pub fn wait_for<T>(asked: impl Future<Output = T>, at_most: Duration) -> Option<T> {
    let until = Instant::now() + at_most;
    let waker = Waker::from(Arc::new(Waits(current())));
    let mut context = Context::from_waker(&waker);
    let mut asked = pin!(asked);
    loop {
        if let Poll::Ready(answer) = asked.as_mut().poll(&mut context) {
            return Some(answer);
        }
        let left = until.checked_duration_since(Instant::now())?;
        park_timeout(left);
    }
}

/// A thread that waits for an answer.
struct Waits(Thread);

impl Wake for Waits {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

/// What docd says, and then that this was all ([`Told::with_end`]).
#[derive(Debug)]
pub struct WithEnd<T>(Option<Told<T>>);

impl<T> Stream for WithEnd<T> {
    type Item = Option<T>;

    fn poll_next(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<Option<T>>> {
        let Some(told) = &mut self.0 else { return Poll::Ready(None) };
        let answer = ready!(told.answers.poll_recv(context));
        if answer.is_none() {
            self.0 = None;
        }
        Poll::Ready(Some(answer))
    }
}

/// The connection to a person's docd. A copy is the same connection, and
/// answers come for as long as somebody keeps one: work that was asked for
/// goes on without.
#[derive(Clone, Debug)]
pub struct Docd(Arc<Client>);

impl Docd {
    /// The docd that listens at `socket`. Nothing is connected before
    /// something is asked.
    #[must_use]
    pub fn new(socket: impl Into<PathBuf>) -> Docd {
        Docd(Arc::new(Client::new(socket.into())))
    }

    /// The docd of the person with the number `uid`, which authd starts when
    /// somebody connects.
    #[must_use]
    pub fn of(uid: u32) -> Docd {
        Docd::new(file_work::allow::socket(uid))
    }

    /// Does `act` with `items`.
    pub fn act(&self, act: Act, items: Vec<Item>) -> Told<Step> {
        self.act_checked(act, items, false)
    }

    /// The same, with each copy read back from the drive and compared if
    /// `check` says so.
    pub fn act_checked(&self, act: Act, items: Vec<Item>, check: bool) -> Told<Step> {
        self.work(Work {
            act,
            items: Items { items, more: false },
            check,
            ledger: None,
            client: None,
        })
    }

    /// Does `work`, with all there is to say of it.
    pub fn work(&self, work: Work) -> Told<Step> {
        self.0.steps(Ask::Do(work))
    }

    /// Takes back what was done last: the act with the number `act`, as
    /// [`Docd::back`] gave it.
    pub fn undo(&self, act: u64) -> Told<Step> {
        self.0.steps(Ask::Undo { act })
    }

    /// Does again what was taken back last, likewise.
    pub fn redo(&self, act: u64) -> Told<Step> {
        self.0.steps(Ask::Redo { act })
    }

    /// Deletes what is in the Trash for good: of the drive attached at
    /// `drive`, or of each.
    pub fn empty_trash(&self, drive: Option<String>) -> Told<Step> {
        self.0.steps(Ask::Empty { drive })
    }

    /// Does what the job with the number `job` left out once more, as an
    /// administrator if `administrator` says so.
    pub fn again(&self, job: u64, administrator: bool) -> Told<Step> {
        self.0.steps(Ask::Say(Say { job, say: Saying::Again { administrator } }))
    }

    /// Says something to the job with the number `job`: pause, go on, stop,
    /// the answer to names that were taken.
    ///
    /// # Errors
    ///
    /// Why docd did not take it.
    pub async fn say(&self, job: u64, say: Saying) -> Result<(), Failure> {
        self.0.said(Say { job, say }).await
    }

    /// The same for who does not wait to hear whether docd took it, as the
    /// job may be over by then.
    pub fn tell(&self, job: u64, say: Saying) {
        self.0.tell(Say { job, say });
    }

    /// The names that were taken in the job with the number `job`.
    ///
    /// # Errors
    ///
    /// Why docd did not say.
    pub async fn clashes(&self, job: u64) -> Result<Vec<Clash>, Failure> {
        self.0.clashes(job).await
    }

    /// What the job with the number `job` left out.
    ///
    /// # Errors
    ///
    /// Why docd did not say.
    pub async fn left(&self, job: u64) -> Result<Vec<Left>, Failure> {
        self.0.left(job).await
    }

    /// The list of all jobs and each change to it, for [`Jobs::hear`]. It
    /// goes on when docd ended and is there again.
    pub fn jobs(&self) -> Told<JobsNews> {
        self.0.jobs()
    }

    /// What undo and redo would do now, and each change to that. It goes on
    /// when docd ended and is there again.
    pub fn back(&self) -> Told<Back> {
        self.0.back()
    }

    /// What is in the Trash of each drive.
    ///
    /// # Errors
    ///
    /// Why docd did not say.
    pub async fn trashed(&self) -> Result<Vec<Trashed>, Failure> {
        self.0.trash().await
    }

    /// What is in the folder `path`, once an administrator agreed that the
    /// person may look.
    pub(crate) async fn look(&self, path: String) -> Result<Vec<Entry>, NoLook> {
        self.0.look(path).await
    }

    /// Takes that a view shows what is in the folder `path` and beneath it
    /// as an administrator let the person see it. docd ends the look when
    /// the last view that shares it lets go of what this returns, and in
    /// any case when its time is over.
    #[must_use = "the look ends with it"]
    pub fn keep_look(&self, path: &str) -> KeptLook {
        self.0.looks(path);
        KeptLook { docd: self.clone(), path: path.to_owned() }
    }
}

/// A look into a folder as an administrator that a view goes on with.
#[derive(Debug)]
pub struct KeptLook {
    docd: Docd,
    path: String,
}

impl Drop for KeptLook {
    fn drop(&mut self) {
        self.docd.0.looks_no_longer(&self.path);
    }
}
