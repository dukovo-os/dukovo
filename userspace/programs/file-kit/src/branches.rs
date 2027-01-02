// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The branches that the views of a program show beside the names of folders
//! ([`branch`]). A thread reads them, each once as its folder comes on the
//! screen, and none while the person still scrolls; [`Branches`] keeps what it
//! read, and says which files to watch for another branch.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::Hash;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use dukui::FileRef;
use dukui::subscription::{self, Subscription};
use futures_core::Stream;
use settings_file::files::When;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use crate::branch::{self, Branch, Found};

/// How long the folders on the screen stay the same before one is read.
const REST: Duration = Duration::from_millis(100);

/// How long what was read waits for more, so that a screen full of folders is
/// drawn again once or twice.
const TOGETHER: Duration = Duration::from_millis(50);

/// The most folders that are remembered once no view shows them.
const KEPT_MAX: usize = 1000;

/// What was read of some folders.
#[derive(Clone, Debug)]
pub struct News {
    round: u64,
    read: Vec<(String, Option<Found>)>,
}

/// What the thread is to read.
#[derive(Debug, Default)]
struct Queue {
    folders: Vec<String>,
    /// When it was given other ones last.
    changed: Option<Instant>,
    /// Whether folders on other computers are read.
    away: bool,
    /// Counts up as the setting changes: what was read before is not meant.
    round: u64,
    runs: bool,
}

/// The branches that the views of a program show. Each view is told apart by
/// a `V`.
#[derive(Debug)]
pub struct Branches<V> {
    home: String,
    when: When,
    known: HashMap<String, Option<Found>>,
    /// The folders that each view shows.
    views: HashMap<V, Vec<String>>,
    queue: Arc<Mutex<Queue>>,
    to: UnboundedSender<News>,
    answers: Arc<Mutex<UnboundedReceiver<News>>>,
}

/// What was read, for the subscription that brings it.
struct Answers(Arc<Mutex<UnboundedReceiver<News>>>);

impl Stream for Answers {
    type Item = News;

    fn poll_next(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<News>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).poll_recv(context)
    }
}

fn locked(queue: &Mutex<Queue>) -> MutexGuard<'_, Queue> {
    queue.lock().unwrap_or_else(PoisonError::into_inner)
}

impl<V: Hash + Eq> Branches<V> {
    /// Those that show `when`, for the person whose home is at `home`.
    #[must_use]
    pub fn new(home: &str, when: When) -> Branches<V> {
        let (to, answers) = unbounded_channel();
        let queue = Queue { away: when == When::Always, ..Queue::default() };
        Branches {
            home: home.to_owned(),
            when,
            known: HashMap::new(),
            views: HashMap::new(),
            queue: Arc::new(Mutex::new(queue)),
            to,
            answers: Arc::new(Mutex::new(answers)),
        }
    }

    /// Brings what was read as commands, for [`Branches::hear`]. A program
    /// subscribes to it once.
    pub fn news<C: dukui::Commands>(&self, make: impl Fn(News) -> C + 'static) -> Subscription<C> {
        let answers = Arc::clone(&self.answers);
        subscription::stream("file-kit.branches", move || Answers(Arc::clone(&answers))).map(make)
    }

    /// Takes that `view` shows the folders `folders` now, and no others any
    /// more. Those that no view showed before are read, also when they are
    /// known from an earlier time.
    pub fn want(&mut self, view: V, folders: Vec<String>) {
        let before: HashSet<String> = self.views.values().flatten().cloned().collect();
        if folders.is_empty() {
            self.views.remove(&view);
        } else {
            self.views.insert(view, folders);
        }
        let mut seen = before;
        let new = self.views.values().flatten().filter(|folder| seen.insert((*folder).clone()));
        let new = new.cloned().collect();
        self.ask(new);
    }

    /// Takes that the views are gone that `is_there` does not say of.
    pub fn keep(&mut self, is_there: impl Fn(&V) -> bool) {
        self.views.retain(|view, _| is_there(view));
    }

    /// Takes that branches show `when`. Returns whether that is another time
    /// than before.
    pub fn set(&mut self, when: When) -> bool {
        if when == self.when {
            return false;
        }
        self.when = when;
        self.known.clear();
        {
            let mut queue = locked(&self.queue);
            queue.folders.clear();
            queue.away = when == When::Always;
            queue.round += 1;
        }
        let folders: HashSet<String> = self.views.values().flatten().cloned().collect();
        self.ask(folders.into_iter().collect());
        true
    }

    /// Takes that the file `head`, one of [`Branches::watched`], changed.
    pub fn changed(&mut self, head: &Path) {
        let shown: HashSet<&String> = self.views.values().flatten().collect();
        let its = |folder: &&String| {
            let found = self.known.get(*folder).and_then(Option::as_ref);
            found.is_some_and(|found| found.head.path() == head)
        };
        let folders = shown.into_iter().filter(its).cloned().collect();
        self.ask(folders);
    }

    /// Takes in what was read. Returns whether a view has something else to
    /// show.
    pub fn hear(&mut self, News { round, read }: News) -> bool {
        if round != locked(&self.queue).round {
            return false;
        }
        let mut is_other = false;
        for (folder, found) in read {
            let before = self.known.insert(folder, found.clone());
            let before = before.flatten().map(|found| found.branch);
            is_other |= before != found.map(|found| found.branch);
        }
        if self.known.len() > KEPT_MAX {
            let shown: HashSet<&String> = self.views.values().flatten().collect();
            self.known.retain(|folder, _| shown.contains(folder));
        }
        is_other
    }

    /// The branch of the folder at `path`, if it has one that was read.
    #[must_use]
    pub fn of(&self, path: &str) -> Option<&Branch> {
        self.known.get(path)?.as_ref().map(|found| &found.branch)
    }

    /// The files to watch for other branches of the folders that a view
    /// shows, each once.
    #[must_use]
    pub fn watched(&self) -> Vec<(PathBuf, FileRef)> {
        let shown = self.views.values().flatten();
        let found = shown.filter_map(|folder| self.known.get(folder)?.as_ref());
        let heads: BTreeMap<_, _> =
            found.map(|found| (found.head.path(), found.head.clone())).collect();
        heads.into_iter().collect()
    }

    /// Has the folders `new` read, once the screen rests, and no longer those
    /// that went from it before their turn came.
    fn ask(&self, new: Vec<String>) {
        if self.when == When::Never {
            return;
        }
        let mut queue = locked(&self.queue);
        let before = queue.folders.len();
        if before > 0 {
            let shown: HashSet<&String> = self.views.values().flatten().collect();
            queue.folders.retain(|folder| shown.contains(folder));
        }
        if new.is_empty() && queue.folders.len() == before {
            return;
        }
        for folder in new {
            if !queue.folders.contains(&folder) {
                queue.folders.push(folder);
            }
        }
        queue.changed = Some(Instant::now());
        if queue.runs || queue.folders.is_empty() {
            return;
        }
        let work =
            Work { home: self.home.clone(), queue: Arc::clone(&self.queue), to: self.to.clone() };
        let thread = std::thread::Builder::new().name("branches".to_owned());
        // Without a thread the folders show no branch.
        queue.runs = thread.spawn(move || work.run()).is_ok();
    }
}

/// What the thread works with.
struct Work {
    home: String,
    queue: Arc<Mutex<Queue>>,
    to: UnboundedSender<News>,
}

/// What the thread does next.
enum Next {
    Wait(Duration),
    Read { folder: String, away: bool, round: u64 },
    End,
}

impl Work {
    fn next(&self) -> Next {
        let mut queue = locked(&self.queue);
        let rested = queue.changed.map_or(REST, |changed| changed.elapsed());
        if queue.folders.is_empty() {
            queue.runs = false;
            return Next::End;
        }
        if rested < REST {
            return Next::Wait(REST - rested);
        }
        let folder = queue.folders.remove(0);
        Next::Read { folder, away: queue.away, round: queue.round }
    }

    fn run(&self) {
        let mut news = News { round: 0, read: Vec::new() };
        let mut told = Instant::now();
        let tell = |news: &mut News| {
            let read = std::mem::take(&mut news.read);
            if !read.is_empty() {
                // Nobody hears it once the program ends.
                let _ = self.to.send(News { round: news.round, read });
            }
        };
        loop {
            match self.next() {
                Next::Wait(rest) => {
                    tell(&mut news);
                    std::thread::sleep(rest);
                }
                Next::Read { folder, away, round } => {
                    // One on another computer may keep it waiting for long.
                    if away || round != news.round || told.elapsed() > TOGETHER {
                        tell(&mut news);
                        told = Instant::now();
                    }
                    news.round = round;
                    let found = branch::read(&folder, &self.home, away);
                    news.read.push((folder, found));
                }
                Next::End => return tell(&mut news),
            }
        }
    }
}

#[cfg(test)]
mod tests;
