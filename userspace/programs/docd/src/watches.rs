// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Telling apps when to look at their files again.
//!
//! An app finds what it was handed below `/documents`, where docd is the
//! filesystem. A watch of the app's own there hears what apps do to a file,
//! and nothing of what any other program does to the file itself: nobody
//! asks docd's filesystem then. So docd watches the folder that the file
//! really is in, and tells the app each time that the file may hold
//! something else, have another name or be gone ([`Ask::Watch`]).
//!
//! It says only that it is time to look. One thread hears of the files of
//! all apps, and a look at a drive that does not answer would keep every
//! other app waiting; the app's own look keeps nobody but the app.
//!
//! An app that is never told: its request is not open any more, or the
//! drive tells of no changes, as a network drive does not of what other
//! computers do.
//!
//! [`Ask::Watch`]: file_work::apps::Ask::Watch

use std::collections::BTreeMap;
use std::io;
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use file_job::files::way_of_app;
use file_job::system::System;
use file_job::why::why;
use file_work::apps::{Answer, Refused};
use file_work::ask::{self, Answered};
use file_work::said::Why;
use file_work::split;
use sysapi::poll::{PollFd, poll};
use sysapi::watch::{Changed, Watch, Watched};

use crate::desk::Conn;
use crate::documents::Common;
use crate::hands::Hands;
use crate::outbox::Outbox;
use crate::process::thread;
use crate::report::report;
use crate::who::AppKey;

/// How long the thread rests after it told apps of changes. What comes
/// meanwhile is told once, so that a program that writes without end has no
/// app look without end.
pub(crate) const REST: Duration = Duration::from_millis(50);

/// How long it rests when the system does not say what changed.
const REST_AFTER_ERROR: Duration = Duration::from_secs(5);

/// A request: the connection and its number there.
type Asker = (Conn, u32);

/// A file or folder that an app follows.
#[derive(Debug)]
pub struct Followed {
    /// The app.
    pub app: AppKey,
    /// Where the app finds it.
    pub file: String,
    /// Where it really is, with no link on the way.
    pub place: String,
    /// Where the app is told of it.
    pub outbox: Arc<Outbox>,
}

/// Followed files, by the requests for it, each with what tells of it.
type Asked = BTreeMap<Asker, (Followed, On)>;

/// The watches that tell of one file: none until they are there.
#[derive(Clone, Copy, Debug, Default)]
struct On {
    /// Of the folder that it is in.
    above: Option<Watched>,
    /// Of itself, if it is a folder.
    within: Option<Watched>,
}

impl On {
    fn has(self, watched: Watched) -> bool {
        self.above == Some(watched) || self.within == Some(watched)
    }
}

/// What changes mean for one file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum News {
    /// Nothing.
    None,
    /// It may be another.
    Look,
    /// Nothing more is heard of it: a folder went, or was moved.
    Over,
}

/// The files that apps follow. The thread that tells of them ends with it.
pub struct Watches {
    shared: Arc<Shared>,
    _until: UnixStream,
}

struct Shared {
    watch: Watch,
    hands: Hands,
    /// The person's home.
    home: String,
    asked: Mutex<Asked>,
}

impl Watches {
    /// Follows nothing yet. `common` has what each app may know of, and `ends`
    /// is told of each request that is over and that the app did not close.
    ///
    /// # Errors
    ///
    /// When there can be no more watches or threads.
    pub fn new(common: Common, ends: impl Fn(Asker) + Send + 'static) -> io::Result<Watches> {
        let Common { hands, home, .. } = common;
        let shared =
            Arc::new(Shared { watch: Watch::new()?, hands, home, asked: Mutex::default() });
        let (until, closes) = UnixStream::pair()?;
        let tells = Arc::clone(&shared);
        thread("watches", move || tells.tell_until(&closes, &ends))?;
        Ok(Watches { shared, _until: until })
    }

    /// Takes that the request `asker` is to be told of `followed`. What it
    /// gives does so: it answers the request, and says whether it is still
    /// open then. It waits for the drive.
    pub fn follow(&self, asker: Asker, followed: Followed) -> impl FnOnce() -> bool + Send + use<> {
        let shared = Arc::clone(&self.shared);
        let place = followed.place.clone();
        // It is here before anything waits, so that a request that is closed
        // meanwhile is found.
        shared.asked().insert(asker, (followed, On::default()));
        move || shared.begin(asker, &place)
    }

    /// Takes that nobody waits for the request `asker` any more.
    pub fn drop(&self, asker: Asker) {
        self.shared.leave(|one| one == asker);
    }

    /// Takes that a connection is over.
    pub fn left(&self, conn: Conn) {
        self.shared.leave(|(one, _)| one == conn);
    }
}

impl Shared {
    fn asked(&self) -> MutexGuard<'_, Asked> {
        // Each change under the lock leaves the list whole.
        self.asked.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn begin(&self, asker: Asker, place: &str) -> bool {
        let watched = self.watches(place);
        let mut asked = self.asked();
        let Some((followed, on)) = asked.get_mut(&asker) else {
            // It was closed. Nobody else may want the watches either.
            self.stop(&asked, watched.unwrap_or_default(), place);
            return false;
        };
        match watched {
            Ok(watched) => {
                *on = watched;
                followed.tell(asker, Answer::Ok);
                true
            }
            Err(error) => {
                followed.tell(asker, Answer::Refused(Refused::Failed(why(&error))));
                asked.remove(&asker);
                false
            }
        }
    }

    /// Watches the file or folder at `place`.
    fn watches(&self, place: &str) -> io::Result<On> {
        let (folder, _) = split(place).ok_or(io::ErrorKind::InvalidInput)?;
        // Of both alike: a folder has one watch, whoever it is for.
        let watches = |folder: &str| self.watch.folder_and_written_files(Path::new(folder));
        let above = Some(watches(folder)?);
        // A file is no folder, which says so.
        let on = On { above, within: watches(place).ok() };
        // The watches follow links, and an app is to hear of nothing that it
        // does not have.
        if let Err(why) = way_of_app(&System, place, &self.home) {
            self.stop(&self.asked(), on, place);
            return Err(why.into());
        }
        Ok(on)
    }

    fn leave(&self, is_it: impl Fn(Asker) -> bool) {
        let mut asked = self.asked();
        let gone: Vec<Asker> = asked.keys().copied().filter(|asker| is_it(*asker)).collect();
        for asker in gone {
            self.remove(&mut asked, asker);
        }
    }

    fn remove(&self, asked: &mut Asked, asker: Asker) {
        if let Some((followed, on)) = asked.remove(&asker) {
            self.stop(asked, on, &followed.place);
        }
    }

    /// Stops those of the watches `on`, which are of `place`, that none of
    /// `asked` needs. One that begins now may have the same watch and not
    /// know it yet, but its place says so.
    fn stop(&self, asked: &Asked, on: On, place: &str) {
        let above = split(place).map(|(folder, _)| folder);
        for (watched, folder) in [(on.above, above), (on.within, Some(place))] {
            let Some(watched) = watched else { continue };
            let needs = |(followed, on): &(Followed, On)| {
                let its = split(&followed.place).map(|(folder, _)| folder);
                on.has(watched) || folder == its || folder == Some(&followed.place)
            };
            if !asked.values().any(needs) {
                self.watch.stop(watched);
            }
        }
    }

    /// Tells the apps what comes, until `until` closes.
    fn tell_until(&self, until: &UnixStream, ends: &impl Fn(Asker)) {
        loop {
            let mut fds = [
                PollFd::new(self.watch.as_fd(), libc::POLLIN),
                PollFd::new(until.as_fd(), libc::POLLIN),
            ];
            let changes = match poll(&mut fds, None) {
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => Err(error),
                Ok(_) if fds[1].revents() != 0 => return,
                Ok(_) => self.watch.changes(),
            };
            let rest = if changes.is_ok() { REST } else { REST_AFTER_ERROR };
            let changes = changes.unwrap_or_else(|error| {
                report(&format!("what became of apps' files is not known: {error}"));
                vec![Changed::Any]
            });
            self.tell(&changes).into_iter().for_each(ends);
            std::thread::sleep(rest);
        }
    }

    /// Tells the apps whose files `changes` may be of, and gives the
    /// requests that are over by it.
    fn tell(&self, changes: &[Changed]) -> Vec<Asker> {
        let mut asked = self.asked();
        let mut over = Vec::new();
        for (asker, (followed, on)) in asked.iter() {
            let news = changes.iter().map(|change| followed.news(*on, change)).max();
            let refused = match news.unwrap_or(News::None) {
                News::None => continue,
                News::Look if followed.is_its(&self.hands) => None,
                News::Look => Some(Refused::NotYours),
                News::Over => Some(Refused::Failed(Why::Missing)),
            };
            if refused.is_some() {
                over.push(*asker);
            }
            followed.tell(*asker, refused.map_or(Answer::Ok, Answer::Refused));
        }
        over.iter().for_each(|asker| self.remove(&mut asked, *asker));
        over
    }
}

impl Followed {
    /// Whether the app still has the file, and has it there.
    fn is_its(&self, hands: &Hands) -> bool {
        hands.find(&self.app, &self.file).is_some_and(|found| found.place() == self.place)
    }

    fn tell(&self, (_, id): Asker, answer: Answer) {
        if !self.outbox.put(&Answered { id, answer: ask::Answer::App(answer) }) {
            // The thread that writes ends the connection.
            self.outbox.close();
        }
    }

    /// What `change` means for it, which the watches `on` tell of.
    fn news(&self, on: On, change: &Changed) -> News {
        let its_name = || split(&self.place).map(|(_, name)| name);
        match change {
            Changed::Any => News::Look,
            Changed::Ended(watched) if on.has(*watched) => News::Over,
            Changed::Of(watched, Some(name)) if on.above == Some(*watched) => {
                if name.to_str() == its_name() { News::Look } else { News::None }
            }
            Changed::Of(watched, None) if on.above == Some(*watched) => News::Over,
            Changed::Of(watched, _) if on.within == Some(*watched) => News::Look,
            Changed::Ended(_) | Changed::Of(..) | Changed::Written(_) => News::None,
        }
    }
}
