// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is asked of docd, and who is told the answer.
//!
//! A request goes into a queue that the thread of [`thread`](super::thread)
//! empties, and leaves a [`Sink`] there for the answers. No asker waits for
//! the thread, and the thread for no asker.

use std::collections::{HashMap, VecDeque};
use std::io;
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use file_work::apps::{self, Choosing, Manage};
use file_work::ask::{Answer, Ask, Back, Items, Row, Say, Trashed};
use file_work::inside::{self, Nothing};
use file_work::is_in;
use file_work::said::{Clash, Entry, Group, Left, Why};
use file_work::sign_in::Signing;
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use tokio::sync::oneshot;

use super::apps::{Parts, Starts};
use super::inside::Gathering;
use super::thread::Thread;
use super::{Failure, JobsNews, Step, Told};
use crate::bell::Bell;

/// What a job that is under way waits for from the person.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Awaits {
    /// Nothing.
    #[default]
    Nothing,
    /// An answer about so many names that are taken.
    Names(u64),
    /// The password of an archive.
    Password,
}

/// What is given to who asked.
pub(super) enum Sink {
    Steps(Steps),
    Said(oneshot::Sender<Result<(), Failure>>),
    Clashes(Gathered<Clash>),
    Left(Gathered<Left>),
    Trash(Gathered<Trashed>),
    Look(Vec<Entry>, oneshot::Sender<Result<Vec<Entry>, NoLook>>),
    Jobs(Vec<Row>, UnboundedSender<JobsNews>),
    Back(UnboundedSender<Back>),
    App(Parts, oneshot::Sender<Result<apps::Answer, Failure>>),
    Choosing(UnboundedSender<Choosing>),
    Signing(UnboundedSender<Signing>),
    Starts(UnboundedSender<Starts>),
    Recents(UnboundedSender<()>),
    Inside(Box<Gathering>),
    Kept(oneshot::Sender<Result<u64, Failure>>),
}

/// Who is told the steps of some work.
pub(super) struct Steps {
    to: UnboundedSender<Step>,
    /// The number of its job, once it has one.
    job: Option<u64>,
    /// What the job waited for when it was last told how it goes on, if it was
    /// told.
    awaited: Option<Awaits>,
}

/// Rows that come in groups, and where they go once all are there.
pub(super) type Gathered<T> = (Vec<T>, oneshot::Sender<Result<Vec<T>, Failure>>);

/// Why a folder was not looked into as an administrator.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum NoLook {
    Refused(Failure),
    Why(Why),
}

/// One request, from when it is made to its last answer.
pub(super) struct Request {
    /// What docd is still to be asked; for what is followed, also after
    /// it was, for the next connection.
    pub(super) ask: Option<Ask>,
    /// More of its items, for lines of their own.
    pub(super) items: VecDeque<Items>,
    pub(super) sink: Sink,
}

/// What the askers and the thread share.
#[derive(Default)]
pub(super) struct Queue {
    /// The number of the next request.
    next: u32,
    /// What was asked since the thread looked last.
    pub(super) new: Vec<(u32, Request)>,
    /// The requests whose askers went away.
    pub(super) dropped: Vec<u32>,
    /// Whether nobody can ask any more.
    pub(super) over: bool,
    /// The thread's bell, once it runs.
    bell: Option<Arc<Bell>>,
}

/// What the copies of a [`Docd`](super::Docd) share.
pub(super) struct Client {
    socket: PathBuf,
    queue: Arc<Mutex<Queue>>,
    /// The folders that are looked into as an administrator now, each as
    /// often as somebody does.
    looks: Mutex<Vec<String>>,
}

impl Client {
    pub(super) fn new(socket: PathBuf) -> Client {
        Client { socket, queue: Arc::default(), looks: Mutex::default() }
    }

    /// Asks `ask` for work, and gives its steps.
    pub(super) fn steps(&self, ask: Ask) -> Told<Step> {
        let (sender, answers) = unbounded_channel();
        self.request(ask, Sink::Steps(Steps { to: sender, job: None, awaited: None }));
        // Work goes on without who asked for it, so nothing is closed.
        Told { answers, dropped: None }
    }

    pub(super) async fn said(&self, say: Say) -> Result<(), Failure> {
        let (sender, answer) = oneshot::channel();
        self.request(Ask::Say(say), Sink::Said(sender));
        answer.await.unwrap_or(Err(Failure::NoService))
    }

    pub(super) fn tell(&self, say: Say) {
        let (sender, _) = oneshot::channel();
        self.request(Ask::Say(say), Sink::Said(sender));
    }

    pub(super) async fn clashes(&self, job: u64) -> Result<Vec<Clash>, Failure> {
        let (sender, answer) = oneshot::channel();
        self.request(Ask::Clashes { job }, Sink::Clashes((Vec::new(), sender)));
        answer.await.unwrap_or(Err(Failure::NoService))
    }

    pub(super) async fn left(&self, job: u64) -> Result<Vec<Left>, Failure> {
        let (sender, answer) = oneshot::channel();
        self.request(Ask::Left { job }, Sink::Left((Vec::new(), sender)));
        answer.await.unwrap_or(Err(Failure::NoService))
    }

    pub(super) async fn trash(&self) -> Result<Vec<Trashed>, Failure> {
        let (sender, answer) = oneshot::channel();
        self.request(Ask::Trash, Sink::Trash((Vec::new(), sender)));
        answer.await.unwrap_or(Err(Failure::NoService))
    }

    /// What is in `folder`, once an administrator agreed. Letting go of it
    /// closes the prompt.
    pub(super) async fn look(&self, folder: String) -> Result<Vec<Entry>, NoLook> {
        let (sender, answer) = oneshot::channel();
        let id = self.request(Ask::Look { folder }, Sink::Look(Vec::new(), sender));
        let _dropped = self.dropped(id);
        answer.await.unwrap_or(Err(NoLook::Refused(Failure::NoService)))
    }

    /// Takes that somebody looks into `folder` as an administrator.
    pub(super) fn looks(&self, folder: &str) {
        locked(&self.looks).push(folder.to_owned());
    }

    /// Takes that they do no longer. docd hears of it once nobody looks
    /// into the folders around and beneath either.
    pub(super) fn looks_no_longer(&self, folder: &str) {
        let mut looks = locked(&self.looks);
        if let Some(at) = looks.iter().position(|look| look == folder) {
            looks.swap_remove(at);
        }
        if !looks.iter().any(|look| is_in(look, folder) || is_in(folder, look)) {
            // Nobody waits for the answer.
            let (sender, _) = oneshot::channel();
            self.request(Ask::EndLook { folder: folder.to_owned() }, Sink::Said(sender));
        }
    }

    pub(super) fn jobs(&self) -> Told<JobsNews> {
        let (sender, answers) = unbounded_channel();
        let id = self.request(Ask::Jobs, Sink::Jobs(Vec::new(), sender));
        Told { answers, dropped: Some(self.dropped(id)) }
    }

    pub(super) fn back(&self) -> Told<Back> {
        let (sender, answers) = unbounded_channel();
        let id = self.request(Ask::Back, Sink::Back(sender));
        Told { answers, dropped: Some(self.dropped(id)) }
    }

    /// Asks something about apps and the files in their hands.
    pub(super) async fn manage(&self, manage: Manage) -> Result<apps::Answer, Failure> {
        let (sender, answer) = oneshot::channel();
        self.request(Ask::Manage(manage), Sink::App(Parts::default(), sender));
        answer.await.unwrap_or(Err(Failure::NoService))
    }

    pub(super) fn choosing(&self, chooser: u64) -> Told<Choosing> {
        let (sender, answers) = unbounded_channel();
        let id = self.request(Ask::Manage(Manage::Choosing { chooser }), Sink::Choosing(sender));
        Told { answers, dropped: Some(self.dropped(id)) }
    }

    pub(super) fn signing(&self, sign_in: u64) -> Told<Signing> {
        let (sender, answers) = unbounded_channel();
        let id = self.request(Ask::Manage(Manage::Signing { sign_in }), Sink::Signing(sender));
        Told { answers, dropped: Some(self.dropped(id)) }
    }

    pub(super) fn starts(&self) -> Told<Starts> {
        let (sender, answers) = unbounded_channel();
        let id = self.request(Ask::Manage(Manage::Desktop), Sink::Starts(sender));
        Told { answers, dropped: Some(self.dropped(id)) }
    }

    pub(super) fn recents(&self) -> Told<()> {
        let (sender, answers) = unbounded_channel();
        let id = self.request(Ask::Manage(Manage::Recents), Sink::Recents(sender));
        Told { answers, dropped: Some(self.dropped(id)) }
    }

    /// Hands a request to the thread, which begins with the first one, and
    /// gives its number.
    pub(super) fn request(&self, ask: Ask, sink: Sink) -> u32 {
        let (ask, items) = in_lines(ask);
        let mut queue = locked(&self.queue);
        let id = queue.next;
        queue.next = queue.next.wrapping_add(1);
        queue.new.push((id, Request { ask: Some(ask), items, sink }));
        if queue.bell.is_none() {
            match self.start() {
                Ok(bell) => queue.bell = Some(bell),
                // Out of threads or descriptors: the next request tries again.
                Err(_) => {
                    for (_, request) in queue.new.drain(..) {
                        request.sink.refuse(Failure::NoService);
                    }
                }
            }
        }
        ring(&queue);
        id
    }

    /// Where docd listens.
    pub(super) fn socket(&self) -> &Path {
        &self.socket
    }

    fn start(&self) -> io::Result<Arc<Bell>> {
        let bell = Arc::new(Bell::new()?);
        let thread = Thread::new(self.socket.clone(), Arc::clone(&self.queue), Arc::clone(&bell));
        std::thread::Builder::new().name("docd".into()).spawn(move || thread.run())?;
        Ok(bell)
    }

    /// Takes back the request `id` once it is let go of, if it is not over.
    pub(super) fn dropped(&self, id: u32) -> Dropped {
        Dropped { id, queue: Arc::clone(&self.queue) }
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let mut queue = locked(&self.queue);
        queue.over = true;
        ring(&queue);
    }
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client").field("socket", &self.socket).finish_non_exhaustive()
    }
}

/// Tells docd that nobody waits for a request any more, once it is let go
/// of.
pub(super) struct Dropped {
    id: u32,
    queue: Arc<Mutex<Queue>>,
}

impl Drop for Dropped {
    fn drop(&mut self) {
        let mut queue = locked(&self.queue);
        queue.dropped.push(self.id);
        ring(&queue);
    }
}

impl std::fmt::Debug for Dropped {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Dropped").field(&self.id).finish()
    }
}

pub(super) fn locked<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    // No code panics while it holds one, and what it holds is whole between
    // any two of its changes.
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

fn ring(queue: &Queue) {
    if let Some(bell) = &queue.bell {
        bell.ring();
    }
}

/// `ask` as a line holds it, and the rest of its items for lines of their
/// own.
fn in_lines(ask: Ask) -> (Ask, VecDeque<Items>) {
    match ask {
        Ask::Do(work) => {
            let (work, rest) = work.in_lines();
            (Ask::Do(work), rest)
        }
        ask => (ask, VecDeque::new()),
    }
}

impl Sink {
    /// Whether it is followed for as long as somebody listens, over the end
    /// of a connection.
    pub(super) fn is_followed(&self) -> bool {
        matches!(self, Sink::Jobs(..) | Sink::Back(_) | Sink::Starts(_) | Sink::Recents(_))
    }

    /// Tells who asked for work how its job goes on, if it is among those
    /// `under_way`, with what each waits for: that it does, once, and each
    /// time that it begins to wait.
    pub(super) fn tell_going(&mut self, under_way: &HashMap<u64, Awaits>) {
        let Sink::Steps(steps) = self else { return };
        let Some(job) = steps.job else { return };
        let Some(&awaits) = under_way.get(&job) else { return };
        let before = steps.awaited.replace(awaits);
        // One who no longer listens has nothing to be told.
        if before.is_none() {
            let _ = steps.to.send(Step::GoesOn);
        }
        match (awaits, before.unwrap_or_default()) {
            (Awaits::Nothing, _)
            | (Awaits::Names(_), Awaits::Names(_))
            | (Awaits::Password, Awaits::Password) => {}
            (Awaits::Names(count), _) => drop(steps.to.send(Step::Names { job, count })),
            (Awaits::Password, _) => drop(steps.to.send(Step::Locked { job })),
        }
    }

    /// Tells who asked that it is not done, and why.
    pub(super) fn refuse(self, failure: Failure) {
        // One who no longer listens has nothing to be told.
        match self {
            Sink::Steps(steps) => drop(steps.to.send(Step::Refused(failure))),
            Sink::Said(to) => drop(to.send(Err(failure))),
            Sink::Clashes((_, to)) => drop(to.send(Err(failure))),
            Sink::Left((_, to)) => drop(to.send(Err(failure))),
            Sink::Trash((_, to)) => drop(to.send(Err(failure))),
            Sink::Look(_, to) => drop(to.send(Err(NoLook::Refused(failure)))),
            Sink::App(_, to) => drop(to.send(Err(failure))),
            Sink::Inside(gathering) => gathering.end(Nothing::Busy),
            Sink::Kept(to) => drop(to.send(Err(failure))),
            // What is followed says nothing more.
            Sink::Jobs(..)
            | Sink::Back(_)
            | Sink::Choosing(_)
            | Sink::Signing(_)
            | Sink::Starts(_)
            | Sink::Recents(_) => {}
        }
    }

    /// Tells who asked that docd ended before it answered.
    pub(super) fn lose(self) {
        match self {
            Sink::Steps(steps) => drop(steps.to.send(Step::Lost)),
            sink => sink.refuse(Failure::NoService),
        }
    }

    /// Takes an answer and what came beside it. Gives itself back while more
    /// may come.
    pub(super) fn take(self, answer: Answer, beside: Vec<OwnedFd>) -> Option<Sink> {
        match (self, answer) {
            (sink, Answer::Refused(refusal)) => sink.refuse(Failure::Refused(refusal)),
            (Sink::Steps(steps), Answer::Job(job)) => {
                let _ = steps.to.send(Step::Job(job));
                return Some(Sink::Steps(Steps { job: Some(job), ..steps }));
            }
            (Sink::Steps(steps), Answer::Ended(end)) => {
                drop(steps.to.send(Step::Ended(end)));
            }
            (Sink::Said(to), Answer::Ok) => drop(to.send(Ok(()))),
            (Sink::Clashes(rows), Answer::Clashes(group)) => {
                return gather(rows, group).map(Sink::Clashes);
            }
            (Sink::Left(rows), Answer::Left(group)) => return gather(rows, group).map(Sink::Left),
            (Sink::Trash(rows), Answer::Trashed(group)) => {
                return gather(rows, group).map(Sink::Trash);
            }
            (Sink::Look(mut rows, to), Answer::Folder(group)) => {
                rows.extend(group.rows);
                if group.more {
                    return Some(Sink::Look(rows, to));
                }
                let _ = to.send(Ok(rows));
            }
            (Sink::Look(_, to), Answer::NoFolder(why)) => drop(to.send(Err(NoLook::Why(why)))),
            (Sink::Jobs(rows, to), answer) => return Some(follow(rows, to, answer)),
            (Sink::Back(to), Answer::Back(back)) => {
                let _ = to.send(*back);
                return Some(Sink::Back(to));
            }
            (Sink::App(mut parts, to), Answer::App(answer)) => match parts.add(answer) {
                None => return Some(Sink::App(parts, to)),
                Some(apps::Answer::Refused(why)) => drop(to.send(Err(Failure::App(why)))),
                Some(answer) => drop(to.send(Ok(answer))),
            },
            (Sink::Kept(to), Answer::Inside(inside::Answer::Kept(bytes))) => {
                let _ = to.send(Ok(bytes));
            }
            (Sink::Inside(gathering), Answer::Inside(answer)) => {
                return gathering.take(answer, beside).map(|more| Sink::Inside(Box::new(more)));
            }
            // Anything else than what to choose, or where to sign in, says that
            // nobody waits.
            (Sink::Choosing(to), Answer::App(apps::Answer::Choosing(choosing))) => {
                let _ = to.send(*choosing);
                return Some(Sink::Choosing(to));
            }
            (Sink::Signing(to), Answer::App(apps::Answer::Signing(signing))) => {
                let _ = to.send(*signing);
                return Some(Sink::Signing(to));
            }
            (Sink::Choosing(_) | Sink::Signing(_), Answer::App(_)) => {}
            (Sink::Starts(to), Answer::App(answer)) => {
                let starts = match answer {
                    apps::Answer::Start(start) => Starts::App(start),
                    apps::Answer::Which(which) => Starts::Which(which),
                    apps::Answer::Chooser(chooser) => Starts::Chooser(chooser),
                    apps::Answer::SignIn(sign_in) => Starts::SignIn(sign_in),
                    apps::Answer::Show { path, by } => Starts::Show { path, by },
                    apps::Answer::Recents => Starts::Recents,
                    // It is asked for again with the next docd.
                    _ => return Some(Sink::Starts(to)),
                };
                let _ = to.send(starts);
                return Some(Sink::Starts(to));
            }
            (Sink::Recents(to), Answer::App(apps::Answer::Recents)) => {
                let _ = to.send(());
                return Some(Sink::Recents(to));
            }
            // An answer to something else, which docd has no reason to give.
            (sink, _) => return Some(sink),
        }
        None
    }
}

/// Hands on what docd says of its jobs. `rows` are the first ones, which
/// come in groups.
fn follow(mut rows: Vec<Row>, to: UnboundedSender<JobsNews>, answer: Answer) -> Sink {
    let news = match answer {
        Answer::Jobs(group) => {
            rows.extend(group.rows);
            (!group.more).then(|| JobsNews::All(std::mem::take(&mut rows)))
        }
        Answer::Row(row) => Some(JobsNews::Row(row)),
        Answer::NoRow(job) => Some(JobsNews::Off(job)),
        _ => None,
    };
    if let Some(news) = news {
        let _ = to.send(news);
    }
    Sink::Jobs(rows, to)
}

/// Adds `group` to the rows so far, and gives them to who asked once all
/// are there.
fn gather<T>((mut rows, to): Gathered<T>, group: Group<T>) -> Option<Gathered<T>> {
    rows.extend(group.rows);
    if group.more {
        return Some((rows, to));
    }
    let _ = to.send(Ok(rows));
    None
}
