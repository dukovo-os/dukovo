// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is inside files, for the programs that show it (ADR 1229).
//!
//! docd reads no file's inside itself: file-worker(8) does, a process for
//! each file. Here is who gets which answer when. A person scrolls faster
//! than a computer reads photos, so what nobody waits for any more is not
//! read, a preview goes before small pictures, and what is on another
//! computer never takes all the threads: one that does not answer holds up
//! only its like.

use std::collections::{HashMap, VecDeque};
use std::io::ErrorKind;
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use file_inside::{Look, Pixels, Workers};
use file_job::files::Files as _;
use file_job::system::System;
use file_work::inside::{Answer, Ask, Name, Nothing};
use file_work::join;
use file_work::lines::grouped;
use file_work::said::Group;
use file_work::split;
use settings_file::files::{Files, When};
use sysapi::memory::MemoryFile;

use crate::desk::Conn;
use crate::process::thread;
use crate::report::report;

mod fan;
pub mod kept;
mod phone;
mod smaller;
mod source;
#[cfg(test)]
pub(crate) mod tests;

use fan::{PRINTS, fan, pictures_in};
use kept::{Kept, Key, SIDES};
use smaller::smaller;
use source::{Ours, Place, Source, leads_away};

/// How many workers wait for a file at the most, from the first file that one
/// is needed for: a folder whose pictures are kept needs none.
const READY: usize = 2;

/// How long a thread waits for something to do before it ends, and with the
/// last one the workers that wait.
const IDLE: Duration = Duration::from_secs(20);

/// How many threads there may be, whatever the computer has.
const THREADS: std::ops::RangeInclusive<usize> = 2..=8;

/// The largest file that a picture is made of without being asked for by
/// itself, where none are kept: on a stick or another computer.
const LARGE: u64 = 50_000_000;

/// Of how many files it is known that they have no picture.
const REFUSED_MAX: usize = 4096;

/// For how long the settings count as they were read.
const SETTINGS: Duration = Duration::from_secs(1);

/// Who asked: the connection, and its request.
type Asker = (Conn, u32);

/// An answer and what comes beside it.
pub type Told = (Answer, Vec<OwnedFd>);

/// Takes the answers to a request, all of them at once.
type Tell = Box<dyn FnOnce(Vec<Told>) + Send>;

/// The insides of files.
pub struct Looks {
    shared: Arc<Shared>,
    threads_most: usize,
}

/// What the threads share.
struct Shared {
    workers: Workers,
    kept: Kept,
    /// The drive that they are kept on.
    ours: Ours,
    /// The system's settings of files, and the person's own.
    settings: (PathBuf, PathBuf),
    /// The socket of phone-files(8).
    phones: PathBuf,
    /// Whose files show a picture, and when that was read.
    when: Mutex<Option<(Instant, When)>>,
    refused: Mutex<HashMap<Key, Nothing>>,
    queue: Mutex<Queue>,
    came: Condvar,
}

/// What is to be done.
#[derive(Default)]
struct Queue {
    waiting: VecDeque<Wanted>,
    /// What is being done, by whoever asked, with what to set when they no
    /// longer wait for it.
    working: Vec<(Asker, Arc<AtomicBool>)>,
    threads: usize,
    /// How many of them wait for something to do.
    idle: usize,
    /// How many read what is away.
    away: usize,
    /// How many may.
    away_most: usize,
}

/// Something that is asked.
struct Wanted {
    asker: Asker,
    ask: Ask,
    /// Whether the file is on another computer.
    is_away: bool,
    tell: Tell,
}

impl Wanted {
    /// The file that it is about.
    fn file(&self) -> Option<&str> {
        match &self.ask {
            Ask::Picture { file, .. } | Ask::Preview { file, .. } => Some(file),
            Ask::Kept { .. } => None,
        }
    }
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    // Nothing that holds one of these can fail half way.
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Queue {
    /// Where the next thing to do is.
    fn next(&self) -> Option<usize> {
        let has_room = self.away < self.away_most;
        self.waiting.iter().position(|wanted| has_room || !wanted.is_away)
    }
}

impl Looks {
    /// Those that `workers` read, whose pictures are kept as `kept`. The
    /// `settings` are the system's and the person's own, and phone-files(8)
    /// is at the socket `phones`.
    #[must_use]
    pub fn new(
        workers: Workers,
        kept: Kept,
        settings: (PathBuf, PathBuf),
        phones: PathBuf,
    ) -> Looks {
        let cores = std::thread::available_parallelism().map_or(1, usize::from);
        let threads_most = cores.clamp(*THREADS.start(), *THREADS.end());
        // The folder itself is made only at the first picture.
        let ours = Ours::of(kept.folder().parent().unwrap_or(kept.folder()));
        let queue = Queue { away_most: threads_most / 2, ..Queue::default() };
        let shared = Shared {
            workers,
            kept,
            ours,
            settings,
            phones,
            when: Mutex::default(),
            refused: Mutex::default(),
            queue: Mutex::new(queue),
            came: Condvar::new(),
        };
        Looks { shared: Arc::new(shared), threads_most }
    }

    /// Has `tell` take the answers to `ask`, unless the asker leaves before.
    /// It is called on another thread.
    pub fn ask(&self, asker: Asker, ask: Ask, tell: impl FnOnce(Vec<Told>) + Send + 'static) {
        let is_first = !matches!(ask, Ask::Picture { .. });
        // By the path alone: where a link leads is not looked at here, but
        // by the thread that would go there.
        let mut wanted = Wanted { asker, ask, is_away: false, tell: Box::new(tell) };
        wanted.is_away = wanted.file().is_some_and(|file| System.drive(file).remote);
        let mut queue = lock(&self.shared.queue);
        if is_first {
            queue.waiting.push_front(wanted);
        } else {
            queue.waiting.push_back(wanted);
        }
        if queue.idle >= queue.waiting.len() || queue.threads >= self.threads_most {
            drop(queue);
            self.shared.came.notify_one();
            return;
        }
        queue.threads += 1;
        let is_only = queue.threads == 1;
        drop(queue);
        let shared = self.shared.clone();
        if let Err(why) = thread("looks", move || shared.work(is_only)) {
            // Another one does it, or the next to come.
            lock(&self.shared.queue).threads -= 1;
            report(&format!("there is no thread: {why}"));
        }
    }

    /// Takes that nobody waits for the answer to a request any more.
    pub fn drop(&self, asker: Asker) {
        self.leave(|one| one == asker);
    }

    /// Takes that a connection is over.
    pub fn left(&self, conn: Conn) {
        self.leave(|(one, _)| one == conn);
    }

    fn leave(&self, is_it: impl Fn(Asker) -> bool) {
        let mut queue = lock(&self.shared.queue);
        queue.waiting.retain(|wanted| !is_it(wanted.asker));
        for (_, gone) in queue.working.iter().filter(|(asker, _)| is_it(*asker)) {
            gone.store(true, Ordering::Relaxed);
        }
    }

    /// Has the pictures go that are of files that are gone, on a thread of
    /// its own.
    pub fn sweep(&self) {
        let shared = self.shared.clone();
        let swept = thread("sweep", move || {
            // Without a folder there is nothing to take away.
            let _ = shared.kept.sweep();
        });
        if let Err(why) = swept {
            report(&format!("there is no thread: {why}"));
        }
    }
}

impl Shared {
    /// Does what is to be done until there was nothing for some time.
    fn work(&self, is_only: bool) {
        if is_only {
            self.workers.keep_ready(READY);
        }
        let mut queue = lock(&self.queue);
        loop {
            let Some(mut wanted) = queue.next().and_then(|at| queue.waiting.remove(at)) else {
                queue.idle += 1;
                let nothing = |queue: &mut Queue| queue.next().is_none();
                let waited = self.came.wait_timeout_while(queue, IDLE, nothing);
                let (now, waited) = waited.unwrap_or_else(PoisonError::into_inner);
                queue = now;
                queue.idle -= 1;
                if waited.timed_out() && nothing(&mut queue) {
                    break;
                }
                continue;
            };
            let gone = Arc::new(AtomicBool::new(false));
            queue.working.push((wanted.asker, gone.clone()));
            queue.away += usize::from(wanted.is_away);
            drop(queue);
            // Another computer that is off keeps whoever asks it something
            // waiting, so what is there has its own turn.
            if !wanted.is_away && wanted.file().is_some_and(leads_away) {
                wanted.is_away = true;
                queue = lock(&self.queue);
                queue.working.retain(|(_, one)| !Arc::ptr_eq(one, &gone));
                if !gone.load(Ordering::Relaxed) {
                    queue.waiting.push_front(wanted);
                }
                continue;
            }
            let told = self.answer(&wanted.ask);
            if !gone.load(Ordering::Relaxed) {
                (wanted.tell)(told);
            }
            queue = lock(&self.queue);
            queue.working.retain(|(_, one)| !Arc::ptr_eq(one, &gone));
            if wanted.is_away {
                queue.away -= 1;
                // One that was passed over may have its turn now.
                self.came.notify_one();
            }
        }
        queue.threads -= 1;
        if queue.threads == 0 {
            drop(queue);
            self.workers.keep_ready(0);
        }
    }

    fn answer(&self, ask: &Ask) -> Vec<Told> {
        let told = match ask {
            Ask::Picture { file, side, large } => {
                self.picture(file, *side, *large).and_then(|Pixels { picture, bytes }| {
                    Ok(vec![(Answer::Picture(picture), vec![beside(&bytes)?])])
                })
            }
            Ask::Preview { file, side } => self.preview(file, *side),
            Ask::Kept { clear } => Ok(vec![(Answer::Kept(self.kept(*clear)), Vec::new())]),
        };
        told.unwrap_or_else(|why| vec![(Answer::Nothing(why), Vec::new())])
    }

    /// How many bytes the pictures take that are kept, once they are taken
    /// away if they are to be cleared.
    fn kept(&self, clear: bool) -> u64 {
        let cleared = if clear { self.kept.clear() } else { Ok(()) };
        cleared.and_then(|()| self.kept.bytes()).unwrap_or_else(|why| {
            // Without a folder there are none.
            if why.kind() != ErrorKind::NotFound {
                report(&format!("the small pictures are not read or cleared: {why}"));
            }
            self.kept.bytes().unwrap_or_default()
        })
    }

    /// Whether small pictures are shown, by the settings.
    fn when(&self) -> When {
        let mut when = lock(&self.when);
        match *when {
            Some((read, when)) if read.elapsed() < SETTINGS => when,
            _ => {
                // The programs that show the settings say what is wrong in
                // them.
                let (system, own) = &self.settings;
                let pictures = Files::read(system, Some(own)).0.pictures;
                *when = Some((Instant::now(), pictures));
                pictures
            }
        }
    }

    /// The picture of the file at `path`, no side longer than `side`.
    /// `large` is whether a person asked for this one.
    fn picture(&self, path: &str, side: u32, large: bool) -> Result<Pixels, Nothing> {
        let when = self.when();
        if when == When::Never {
            return Err(Nothing::NotHere);
        }
        if let Some((_, name)) = split(path)
            && let Some(small) = phone::small(&self.phones, path)
        {
            return self.workers.picture(&small, name, side);
        }
        let source = match Source::open(path, &self.ours) {
            Err(Nothing::Unknown) => return self.folder(path, side),
            source => source?,
        };
        let is_shown = match source.place {
            Place::Ours => true,
            Place::Here => large || source.size <= LARGE,
            Place::Away => large || (when == When::Always && source.size <= LARGE),
        };
        if !is_shown {
            return Err(Nothing::NotHere);
        }
        if let Some(why) = lock(&self.refused).get(&source.key) {
            return Err(*why);
        }
        let whole = SIDES.into_iter().find(|&whole| side <= whole);
        let Some(whole) = whole.filter(|_| source.place == Place::Ours) else {
            return self.read(&source, side);
        };
        if let Some(pixels) = self.kept.get(&source.key, whole) {
            return Ok(smaller(pixels, side));
        }
        let pixels = self.read(&source, whole)?;
        if let Err(why) = self.kept.put(&source.key, whole, path, &pixels) {
            // It is made again the next time.
            report(&format!("a small picture is not kept: {why}"));
        }
        Ok(smaller(pixels, side))
    }

    /// What the folder at `path` shows of the pictures in it, in a strip
    /// `side` wide. Only one on the drive that pictures are kept on shows
    /// any: of another one they would be made anew each time.
    fn folder(&self, path: &str, side: u32) -> Result<Pixels, Nothing> {
        let real = System.real(path).map_err(|_| Nothing::Unread)?;
        if !self.ours.has(&real) {
            return Err(Nothing::NotHere);
        }
        let names = pictures_in(Path::new(&real)).map_err(|_| Nothing::Unknown)?;
        let picture = |name: String| self.picture(&join(&real, &name), side, false).ok();
        // One that is damaged makes way for the next, but not for ever.
        let tried = names.into_iter().take(2 * PRINTS);
        let prints: Vec<_> = tried.filter_map(picture).take(PRINTS).collect();
        if prints.is_empty() { Err(Nothing::Unknown) } else { Ok(fan(&prints, side)) }
    }

    /// Has a worker make the picture of `source`, and remembers of which
    /// file there is none.
    fn read(&self, source: &Source, side: u32) -> Result<Pixels, Nothing> {
        let pixels = self.workers.picture(&source.file, &source.name, side);
        if let Err(why) = pixels
            && !matches!(why, Nothing::Busy | Nothing::Unread)
        {
            let mut refused = lock(&self.refused);
            if refused.len() >= REFUSED_MAX {
                refused.clear();
            }
            refused.insert(source.key, why);
        }
        pixels
    }

    fn preview(&self, path: &str, side: u32) -> Result<Vec<Told>, Nothing> {
        let source = Source::open(path, &self.ours)?;
        let look = self.workers.preview(&source.file, &source.name, side)?;
        let Look { preview, pixels, names } = look;
        let pixels = if preview.picture.is_some() { vec![beside(&pixels)?] } else { Vec::new() };
        let mut told = vec![(Answer::Preview(Box::new(preview)), pixels)];
        let mut groups = grouped(names, |name: &Name| name.path.len() + 100).into_iter().peekable();
        while let Some(rows) = groups.next() {
            let more = groups.peek().is_some();
            told.push((Answer::Names(Group { rows, more }), Vec::new()));
        }
        Ok(told)
    }
}

/// Memory that has `pixels`, for another program to read.
fn beside(pixels: &[u8]) -> Result<OwnedFd, Nothing> {
    let give = || {
        let mut file = MemoryFile::new()?;
        file.set_len(pixels.len() as u64)?;
        let (mut mapping, file) = file.seal_and_give(pixels.len())?;
        mapping.bytes_mut().copy_from_slice(pixels);
        Ok(file)
    };
    give().map_err(|why: std::io::Error| {
        report(&format!("a picture has no memory: {why}"));
        Nothing::Busy
    })
}
