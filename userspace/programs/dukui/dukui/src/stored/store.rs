// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! When the app's stored files are written (section 21.1 of the design).
//!
//! A change is written half a second after the last one of a run, and at
//! most five seconds after the first, so that a setting dragged without a
//! pause is still kept. The value is copied on the UI thread, and encoded
//! and written on the blocking pool, one write of a file at a time. A
//! write that fails is tried again at the next change and every 30
//! seconds; the window says so meanwhile (`Store::take_notices`).
//!
//! The window host calls [`Store::turn`] at each turn of its loop with the
//! frames' clock, and sleeps no longer than [`Store::wake_in`]. Quitting
//! writes at once what is still to be written, and the app waits for it as
//! for its `.latest` tasks.
//!
//! Before a model is written the file is looked at, and where another
//! program wrote it meanwhile nothing is written: the runtime puts the two
//! together ([`Written::Elsewhere`]) and the next write has both. The files
//! are looked at too as soon as the system says that one changed
//! ([`Store::listen`]), when the person comes back to the app, and when the
//! app asks ([`Store::look`]).

use std::any::TypeId;
use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde::de::DeserializeOwned;

use super::StoredStatus;
use super::disk::{Disk, Loaded, News};
use super::encode::{NoForm, Tree};
use super::held;
use crate::chain::SavedMark;
use crate::file::each_notice;
use crate::pool::{self, BlockingKind};
use crate::task::{Event, Inbox};
use crate::{FileError, FileErrorKind, Priority, log, system};

/// How long after the last change a file is written.
const QUIET: Duration = Duration::from_millis(500);

/// How long a run of changes may put the write off.
const LONGEST: Duration = Duration::from_secs(5);

/// How long after a failure a write is tried again.
const AGAIN: Duration = Duration::from_secs(30);

/// The folder in the app's data folder that holds what DukUI keeps for
/// itself, apart from the app's own files.
pub(crate) const OWN: &str = ".dukui";

/// Encodes a copy of a value, off the UI thread.
pub(crate) type Encode = Box<dyn FnOnce() -> Result<Tree, NoForm> + Send>;

/// One of the store's files, by its place in the store.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct FileId(usize);

/// Reads a model's file if another program wrote it.
type LookAgain = fn(&Disk) -> Option<News>;

/// How a write ended that did not fail.
#[derive(Debug)]
pub(crate) enum Written {
    /// The file holds the value.
    Whole,
    /// The file was only looked at, and is as it was.
    AsItWas,
    /// Nothing was written, since another program wrote the file.
    Elsewhere(Box<News>),
}

/// Something the person is told of a stored file, in a bar of the window
/// they used last.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Notice {
    /// Writing fails: the bar offers Try Again and goes once a write
    /// succeeds.
    Failing(FileError),
    /// The last write succeeded: the bar goes.
    Written,
    /// A damaged file was renamed to `name`, and the copy of the day before
    /// has taken its place or the defaults have.
    SetAside { name: String, yesterday: bool },
}

/// A run of changes waiting to be written, on the frames' clock.
#[derive(Clone, Copy)]
struct Waiting {
    first: u64,
    last: u64,
}

/// Where the value of a file comes from.
enum Source {
    /// The stored model of the type `model`, which `copy` copies as it is.
    Model { model: TypeId, copy: Box<dyn Fn() -> Encode>, look: LookAgain },
    /// DukUI, which gives each value to be written. What it keeps for
    /// itself is no loss the person is told of: a failure is only logged,
    /// and the next value is another try.
    Own(Option<Encode>),
}

struct File {
    disk: Arc<Disk>,
    source: Source,
    /// Whether the value changed since the last turn.
    changed: bool,
    /// Whether another program may have written the file.
    look: bool,
    waiting: Option<Waiting>,
    writing: bool,
    /// Whether the file is only being looked at.
    looking: bool,
    failed: Option<FileError>,
    /// When a failed write is tried again.
    again: Option<u64>,
    /// The marks of clients and pages on the value, which the file keeps
    /// beside it.
    marks: Arc<Vec<SavedMark>>,
}

/// The app's stored files and what is still to be written to them.
pub(crate) struct Store {
    folder: PathBuf,
    inbox: Arc<Inbox>,
    files: Vec<File>,
    notices: Vec<Notice>,
    /// Whether the bar that says writing fails shows.
    failing: bool,
    quitting: bool,
    /// Whether nothing waits for its time, as while the person signs out.
    hurried: bool,
    /// The same while another program waits for its turn.
    letting_go: bool,
    /// The failure a test gives every write.
    refuse: Option<FileErrorKind>,
    /// While a recording is played, what the app's files held as it began.
    /// Nothing is written until [`Store::was_played`].
    played: Option<BTreeMap<String, String>>,
}

fn nanos(time: Duration) -> u64 {
    u64::try_from(time.as_nanos()).unwrap_or(u64::MAX)
}

impl File {
    /// When the file is next to be written.
    fn due(&self) -> Option<u64> {
        if self.is_busy() {
            return None;
        }
        let change = self.waiting.map(|waiting| {
            let quiet = waiting.last.saturating_add(nanos(QUIET));
            quiet.min(waiting.first.saturating_add(nanos(LONGEST)))
        });
        change.into_iter().chain(self.again).min()
    }

    /// Whether the pool has the file in hand.
    fn is_busy(&self) -> bool {
        self.writing || self.looking
    }

    fn is_unwritten(&self) -> bool {
        self.changed || self.waiting.is_some() || self.writing
    }

    fn status(&self) -> StoredStatus {
        match &self.failed {
            Some(error) => StoredStatus::Failed(error.clone()),
            None if self.is_unwritten() => StoredStatus::Writing,
            None => StoredStatus::Saved,
        }
    }
}

impl Store {
    /// A store of files in `folder`, whose writes answer through `inbox`.
    pub(crate) fn new(folder: PathBuf, inbox: Arc<Inbox>) -> Store {
        Store {
            folder,
            inbox,
            files: Vec::new(),
            notices: Vec::new(),
            failing: false,
            quitting: false,
            hurried: false,
            letting_go: false,
            refuse: None,
            played: None,
        }
    }

    pub(crate) fn folder(&self) -> &Path {
        &self.folder
    }

    /// The file `name.toml` of DukUI's own, before it is read or written.
    pub(crate) fn disk(&self, name: &str) -> Arc<Disk> {
        Arc::new(Disk::new(self.folder.join(format!("{name}.toml"))))
    }

    /// Has each stored model begin with what `files` says of its file, by
    /// its name, whatever the file holds: a recording is played, and no
    /// file is touched until that has ended.
    pub(crate) fn begin_with(&mut self, files: BTreeMap<String, String>) {
        self.played = Some(files);
    }

    /// Reads the file `name.toml`, kept in `disk`, as a `T`, whose tree
    /// `encode` gives.
    pub(crate) fn load<T: DeserializeOwned>(
        &self,
        name: &str,
        disk: &Disk,
        encode: impl Fn(&T) -> Tree,
    ) -> Loaded<T> {
        match self.played.as_ref().map(|files| files.get(name)) {
            Some(Some(text)) => disk.load_text(text, encode),
            Some(None) => Loaded::nothing(),
            None => disk.load(encode),
        }
    }

    /// The recording was played, and the files are the app's from here on,
    /// as the app that was recorded left them. That one may have been ended
    /// before it wrote what it had last, so that after the `whole` recording
    /// every file is written that holds something else. After a part of it,
    /// a file is written once its model changes, for it may hold what came
    /// later.
    pub(crate) fn was_played(&mut self, whole: bool) {
        self.played = None;
        for file in &mut self.files {
            // A test's app has none of them yet.
            file.changed = !file.disk.take_over() || whole;
        }
    }

    /// What the stored model of the file `id` holds now, as the file would
    /// have it.
    pub(crate) fn state(&self, id: FileId) -> Option<Tree> {
        match &self.files[id.0].source {
            Source::Model { copy, .. } => copy()().ok(),
            Source::Own(_) => None,
        }
    }

    /// Keeps the stored model of the type `model`, which `copy` copies, in
    /// `disk`, which `look` looks at.
    pub(crate) fn keep(
        &mut self,
        disk: Arc<Disk>,
        model: TypeId,
        copy: impl Fn() -> Encode + 'static,
        look: LookAgain,
    ) -> FileId {
        self.add(disk, Source::Model { model, copy: Box::new(copy), look })
    }

    /// Has each stored model's file be looked at, since another program may
    /// have written it.
    pub(crate) fn look(&mut self) {
        for file in &mut self.files {
            file.look = matches!(file.source, Source::Model { .. });
        }
    }

    /// Has the stored models' files be looked at as soon as another program
    /// writes one, for as long as the app runs. A file that is not there is
    /// listened for too.
    pub(crate) fn listen(&self) {
        for file in self.files.iter().filter(|file| matches!(file.source, Source::Model { .. })) {
            let inbox = Arc::downgrade(&self.inbox);
            let hears =
                move || inbox.upgrade().map(|inbox| inbox.push(Event::StoredTouched)).is_some();
            pool::spawn_async(each_notice(file.disk.path().to_owned(), hears));
        }
    }

    /// Keeps what [`Store::put`] is given in `disk`, a file of DukUI's own.
    pub(crate) fn own(&mut self, disk: Arc<Disk>) -> FileId {
        self.add(disk, Source::Own(None))
    }

    fn add(&mut self, disk: Arc<Disk>, source: Source) -> FileId {
        self.files.push(File {
            disk,
            source,
            changed: false,
            look: false,
            waiting: None,
            writing: false,
            looking: false,
            failed: None,
            again: None,
            marks: Arc::default(),
        });
        FileId(self.files.len() - 1)
    }

    /// Writes `value` to DukUI's own file `id` at the next turn, or once
    /// the write under way ends; a value given meanwhile takes its place.
    pub(crate) fn put(&mut self, id: FileId, value: Encode) {
        let file = &mut self.files[id.0];
        file.source = Source::Own(Some(value));
        file.waiting = Some(Waiting { first: 0, last: 0 });
    }

    /// The value of the file `id` is written with `marks` from its next
    /// write on.
    pub(crate) fn set_marks(&mut self, id: FileId, marks: Vec<SavedMark>) {
        self.files[id.0].marks = Arc::new(marks);
    }

    /// The value of the file `id` may have changed.
    pub(crate) fn changed(&mut self, id: FileId) {
        // What is never written is not said to wait for it either.
        self.files[id.0].changed |= self.played.is_none();
    }

    /// The value of the file `id`, whose write gave way to another program's,
    /// is written at the next turn: it has waited its time.
    pub(crate) fn write_after(&mut self, id: FileId) {
        self.changed(id);
        self.files[id.0].again = Some(0);
    }

    /// The person is told of `notice` once a window shows.
    pub(crate) fn tell(&mut self, notice: Notice) {
        self.notices.push(notice);
    }

    /// What to tell the person since this was last asked.
    pub(crate) fn take_notices(&mut self) -> Vec<Notice> {
        std::mem::take(&mut self.notices)
    }

    /// Starts the writes whose time has come by `now`, or every one still
    /// to be made while the app quits.
    pub(crate) fn turn(&mut self, now: u64) {
        // Of an app that plays a recording, stands where one ended or goes
        // on from there apart, the files are another's.
        if self.played.is_some() {
            return;
        }
        let hurried = self.is_hurried();
        for index in 0..self.files.len() {
            let file = &mut self.files[index];
            if std::mem::take(&mut file.changed) {
                let first = file.waiting.map_or(now, |waiting| waiting.first);
                file.waiting = Some(Waiting { first, last: now });
            }
            if file.failed.is_some() && file.again.is_none() && !file.writing && !self.quitting {
                file.again = Some(now.saturating_add(nanos(AGAIN)));
            }
            let due = file.due().is_some_and(|due| due <= now);
            if due || (hurried && file.waiting.is_some() && !file.is_busy()) {
                self.write(index);
            } else if file.look && !file.is_busy() {
                self.only_look(index);
            }
        }
    }

    /// How long from `now` until a write is due.
    pub(crate) fn wake_in(&self, now: u64) -> Option<Duration> {
        if self.played.is_some() {
            return None;
        }
        if self.files.iter().any(|file| file.changed || file.look && !file.is_busy()) {
            return Some(Duration::ZERO);
        }
        let due = self.files.iter().filter_map(File::due).min()?;
        Some(Duration::from_nanos(due.saturating_sub(now)))
    }

    fn write(&mut self, index: usize) {
        let refuse = self.refuse;
        let file = &mut self.files[index];
        file.waiting = None;
        file.again = None;
        file.look = false;
        let (value, look) = match &mut file.source {
            Source::Model { copy, look, .. } => (Some(copy()), Some(*look)),
            Source::Own(given) => (given.take(), None),
        };
        let Some(encode) = value else { return };
        let (disk, marks) = (Arc::clone(&file.disk), Arc::clone(&file.marks));
        let today = system::today();
        file.writing = true;
        // DukUI's own files are the app's alone.
        let shared = look.map(|_| self.folder.clone());
        self.start(index, move || {
            let _held = shared.as_deref().map(held::hold).transpose()?;
            if let Some(news) = look.and_then(|look| look(&disk)) {
                return Ok(Written::Elsewhere(Box::new(news)));
            }
            if let Some(kind) = refuse {
                return Err(FileError::of(kind));
            }
            let tree = encode().map_err(|why| {
                log::info(format_args!("a stored value was not written: {why}"));
                FileError::of(FileErrorKind::Other)
            })?;
            disk.write(tree, &marks, today).map(|()| Written::Whole)
        });
    }

    /// Looks whether another program wrote the file at `index`, and writes
    /// nothing.
    fn only_look(&mut self, index: usize) {
        let file = &mut self.files[index];
        file.look = false;
        let Source::Model { look, .. } = file.source else { return };
        file.looking = true;
        let disk = Arc::clone(&file.disk);
        self.start(index, move || {
            Ok(look(&disk).map_or(Written::AsItWas, |news| Written::Elsewhere(Box::new(news))))
        });
    }

    /// Has the blocking pool do `write` for the file at `index`.
    fn start(
        &self,
        index: usize,
        write: impl FnOnce() -> Result<Written, FileError> + Send + 'static,
    ) {
        let inbox = Arc::clone(&self.inbox);
        let job = move || {
            // A field's own type may panic as it is encoded, which ends the
            // app as a panic in a task does.
            inbox.push(match catch_unwind(AssertUnwindSafe(write)) {
                Ok(written) => Event::Stored { file: FileId(index), written },
                Err(panic) => Event::Panicked(panic),
            });
        };
        // The reserve that `.latest` writes take, so that no work of the
        // app's holds a setting back.
        let (priority, urgent) = (Priority::Utility, self.quitting);
        pool::pools().blocking.push(priority, BlockingKind::LatestWrite, urgent, Box::new(job));
    }

    /// The write of the file `id` ended. Returns what another program wrote
    /// instead, whose keys the model takes before it is written.
    pub(crate) fn wrote(
        &mut self,
        id: FileId,
        written: Result<Written, FileError>,
    ) -> Option<News> {
        let file = &mut self.files[id.0];
        (file.writing, file.looking) = (false, false);
        match written {
            Ok(Written::Whole) => file.failed = None,
            Ok(Written::AsItWas) => return None,
            Ok(Written::Elsewhere(news)) => return Some(*news),
            Err(error) => {
                if file.failed.as_ref() != Some(&error) {
                    log::info(format_args!("a stored file could not be written: {error}"));
                }
                file.failed = matches!(file.source, Source::Model { .. }).then_some(error);
            }
        }
        let failing = self.files.iter().find_map(|file| file.failed.clone());
        match failing {
            Some(error) => self.notices.push(Notice::Failing(error)),
            None if self.failing => self.notices.push(Notice::Written),
            None => {}
        }
        self.failing = self.files.iter().any(|file| file.failed.is_some());
        None
    }

    /// Tries the failed writes again at the next turn: the bar's Try Again.
    pub(crate) fn try_again(&mut self) {
        for file in self.files.iter_mut().filter(|file| file.failed.is_some()) {
            file.again = Some(0);
        }
    }

    /// Writes what waits for its time at the next turn, or gives each file
    /// its own time again. A write that failed is tried once more.
    pub(crate) fn hurry(&mut self, hurried: bool) {
        self.hurried = hurried;
        if hurried {
            self.try_failed();
        }
    }

    /// Writes what waits for its time at the next turn, as
    /// [`Store::hurry`], since another program waits for its turn.
    pub(crate) fn let_go(&mut self, letting_go: bool) {
        self.letting_go = letting_go;
    }

    fn is_hurried(&self) -> bool {
        self.quitting || self.hurried || self.letting_go
    }

    fn try_failed(&mut self) {
        for file in &mut self.files {
            if file.failed.is_some() && !file.writing {
                file.changed = true;
            }
        }
    }

    /// The files not yet written, by their names.
    pub(crate) fn unwritten(&self) -> impl Iterator<Item = &Path> + '_ {
        let unwritten = |file: &&File| file.writing || file.is_unwritten();
        self.files.iter().filter(unwritten).map(|file| file.disk.path())
    }

    /// The app quits: what is still to be written is written at once, and
    /// a failure is not tried again.
    pub(crate) fn quit(&mut self) {
        self.quitting = true;
        self.try_failed();
    }

    /// How many files are still to be written: while the app runs, those
    /// being written or looked at, since the rest wait for their time.
    pub(crate) fn left(&self) -> usize {
        let hurried = self.is_hurried() && self.played.is_none();
        let left = |file: &&File| file.is_busy() || hurried && file.is_unwritten();
        self.files.iter().filter(left).count()
    }

    /// How the last write of each stored model went.
    pub(crate) fn statuses(&self) -> impl Iterator<Item = (TypeId, StoredStatus)> + '_ {
        self.files.iter().filter_map(|file| match file.source {
            Source::Model { model, .. } => Some((model, file.status())),
            Source::Own(_) => None,
        })
    }

    /// Has every write fail as `kind`, or none.
    #[cfg(feature = "testing")]
    pub(crate) fn refuse(&mut self, kind: Option<FileErrorKind>) {
        self.refuse = kind;
    }
}
