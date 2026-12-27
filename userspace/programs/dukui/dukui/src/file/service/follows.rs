// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! docd(8) telling an app when to look at its files again: the system gives
//! no notice of what other programs do to a file that docd serves.
//!
//! All the files that an app follows are asked for on one connection, since
//! an app has only so many. A thread hears what comes on it, and ends with
//! the last of the files.
//!
//! A file that no news come of: docd is not there, or it refused. Then
//! [`Followed::is_over`] says so, and whoever follows it looks now and then,
//! and asks again.

use std::collections::HashMap;
use std::io;
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::thread;

use file_work::apps::{self, Closes, Line, Refused, Yes};
use file_work::ask::{Asked, OPEN_MAX};
use file_work::wire::send;
use tokio::sync::Notify;

use super::link::{Asking, line};
use super::{NotDone, Service, text};
use crate::log;

/// The connection on which an app hears of its files, while it follows any.
#[derive(Debug, Default)]
pub(super) struct Follows(Mutex<Weak<Link>>);

#[derive(Debug)]
struct Link {
    /// Where files are asked for, a whole line at a time.
    asks: Mutex<UnixStream>,
    files: Mutex<Files>,
}

#[derive(Debug, Default)]
struct Files {
    /// The number of the request that was made last.
    last: u32,
    /// What came for each.
    news: HashMap<u32, Arc<News>>,
    /// Whether docd ended the connection.
    ended: bool,
}

/// What came for one file.
#[derive(Debug, Default)]
struct News {
    came: Notify,
    over: AtomicBool,
}

impl News {
    fn end(&self) {
        self.over.store(true, Ordering::Relaxed);
        self.came.notify_one();
    }
}

/// A file that docd tells the app of, for as long as this is there.
#[derive(Debug)]
pub(crate) struct Followed {
    link: Arc<Link>,
    id: u32,
    news: Arc<News>,
}

fn locked<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    // Each change under a lock here leaves what it holds whole.
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Service {
    /// Follows the file at `path`, which docd serves. News come once docd
    /// follows it, too: what was done to it before that nobody else tells.
    pub(crate) fn follow(&self, path: &Path) -> Result<Followed, NotDone> {
        let ask = apps::Ask::Watch { file: text(path)? };
        let mut open = locked(&self.follows.0);
        if let Some(link) = open.upgrade() {
            match link.follow(&ask) {
                Err(NotDone::Gone(_)) => {}
                done => return done,
            }
        }
        // The first file has the number that every question has that is
        // alone on its connection.
        let asking = self.begin(ask, &[])?;
        let news = Arc::new(News::default());
        let files = Files { news: HashMap::from([(0, Arc::clone(&news))]), ..Files::default() };
        let link = Link { asks: Mutex::new(asking.link()?), files: Mutex::new(files) };
        let link = Arc::new(link);
        let hears = Arc::downgrade(&link);
        thread::Builder::new().name("followed files".into()).spawn(move || hear(asking, &hears))?;
        *open = Arc::downgrade(&link);
        Ok(Followed { link, id: 0, news })
    }
}

impl Link {
    fn follow(self: Arc<Link>, ask: &apps::Ask) -> Result<Followed, NotDone> {
        let news = Arc::new(News::default());
        let id = {
            let mut files = locked(&self.files);
            if files.ended {
                return Err(io::Error::from(io::ErrorKind::BrokenPipe).into());
            }
            if files.news.len() >= OPEN_MAX {
                return Err(NotDone::Refused(Refused::TooMany));
            }
            files.last += 1;
            let id = files.last;
            files.news.insert(id, Arc::clone(&news));
            id
        };
        // From here on it is closed if it does not come to be asked for.
        let followed = Followed { link: self, id, news };
        let said = line(&Asked { id, ask: Line::App(ask) })?;
        let sent = send(&locked(&followed.link.asks), &said, &[]);
        sent?;
        Ok(followed)
    }

    /// Takes what docd says of the file `id`.
    fn hears(&self, id: u32, yes: &Yes) {
        let mut files = locked(&self.files);
        match yes {
            Yes::Ok => {
                // One that was closed meanwhile is nobody's.
                if let Some(news) = files.news.get(&id) {
                    news.came.notify_one();
                }
            }
            Yes::Refused(why) => {
                if let Some(news) = files.news.remove(&id) {
                    log::debug(format_args!("the file service follows a file no more: {why:?}"));
                    news.end();
                }
            }
        }
    }

    fn ends(&self) {
        let mut files = locked(&self.files);
        files.ended = true;
        files.news.drain().for_each(|(_, news)| news.end());
    }
}

/// Hears what docd says on the connection of `asking` until it ends, or
/// nothing is followed any more.
fn hear(mut asking: Asking, link: &Weak<Link>) {
    loop {
        let heard = asking.answered::<Yes>();
        let Some(link) = link.upgrade() else { return };
        match heard {
            Ok((id, yes, _)) => link.hears(id, &yes),
            Err(why) => {
                log::info(format_args!("the app hears no more of its files: {why}"));
                return link.ends();
            }
        }
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        // The thread that hears waits for this.
        let _ = locked(&self.asks).shutdown(Shutdown::Both);
    }
}

impl Followed {
    /// Waits until the file may be another, or this is over.
    pub(crate) async fn news(&self) {
        self.news.came.notified().await;
    }

    /// Whether docd tells no more of it.
    pub(crate) fn is_over(&self) -> bool {
        self.news.over.load(Ordering::Relaxed)
    }
}

impl Drop for Followed {
    fn drop(&mut self) {
        if locked(&self.link.files).news.remove(&self.id).is_none() {
            // It is over there as well.
            return;
        }
        let closes = line(&Asked { id: self.id, ask: Closes::Close });
        // One that is gone needs no word of it. The line is short, and docd
        // takes in what it is told at once.
        let _ = closes.and_then(|closes| send(&locked(&self.link.asks), &closes, &[]));
    }
}
