// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What starts by itself at a sign-in: the apps that were open when the
//! person signed out ("Open my apps again"), then their startup apps, one
//! every 200 ms, quietly and none twice.
//!
//! The note of the open apps is `~/.local/state/desktopd/session.json`,
//! kept as the windows come and go. It says whether the person signed out,
//! so that a session that ended without it is asked about first. That they
//! do is the window server's word (`signing_out`), whoever asked for it and
//! before a window is asked to close: until it is taken back the windows
//! that go are not the ones to forget.
//!
//! A mark in the runtime folder, with the number of the session and of the
//! window server's process, tells the starts within a session apart from a
//! sign-in: a desktopd that is started again starts nothing, and one whose
//! window server started again asks about the apps that were open and
//! starts no startup app a second time. Most of those come back to the new
//! window server by themselves, so it asks after [`RETURNS_WITHIN`], and
//! about the others alone.
//!
//! How long each startup app took to its first window is in `startup.json`
//! beside the note, for the Settings program.
//!
//! The files are written on a thread of their own, one [`Writing`] at a
//! time, as a disk may take its time and the desktop is drawn here. Only
//! the note of a sign-out is waited for: the session may end right after.
//!
//! When an app did not start at sign-in, the system's log has what the
//! window server said of it.

use std::collections::{BTreeMap, HashSet, VecDeque};
use std::iter;
use std::mem::take;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::store;

/// The note of the open apps, below the home folder.
pub const NOTE: &str = ".local/state/desktopd/session.json";

/// The times of the startup apps, below the home folder.
pub const TIMES: &str = ".local/state/desktopd/startup.json";

/// The mark of the session, in the runtime folder.
pub const MARK: &str = "desktopd-session";

/// The most startup apps started at a sign-in, and the most open apps noted:
/// more than a person starts a day with.
pub const APPS_MOST: usize = 32;

/// How far apart two starts are.
pub const EVERY: Duration = Duration::from_millis(200);

/// How long the apps that were open have to come back to a window server that
/// started again before the person is asked about the others, from when the
/// desktop starts. An app of DukUI's tries to connect at once and, where that
/// fails, again 1 and 3 seconds later (`TRIES` in its host's `connection.rs`):
/// this is time for the third try and for its window. One that comes later
/// leaves the question then.
pub const RETURNS_WITHIN: Duration = Duration::from_secs(4);

/// How long a window is waited for to time an app: what takes longer is not
/// its start any more.
const TIMED_FOR: Duration = Duration::from_secs(60);

/// The most bytes of the note, which [`APPS_MOST`] IDs at their longest
/// fit in.
const NOTE_MOST: u64 = 16 * 1024;

/// The most bytes of the mark: the start it is of, and while a sign-in is on
/// its way the [`APPS_MOST`] apps that were open and the twice as many that it
/// may have started, each a launcher ID of at most two file names.
const MARK_MOST: u64 = 60 * 1024;

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Note {
    signed_out: bool,
    open: Vec<String>,
}

/// Which start of the desktop this is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Started {
    /// The number of the login session, the same from the sign-in to the
    /// sign-out.
    pub session: u32,
    /// The number of the window server's process.
    pub server: u32,
}

impl Started {
    /// The desktop of the session that the environment names in
    /// `XDG_SESSION_ID` as `session` and of the window server `server`. One
    /// that runs in no session of its own, as at a console, is as long as
    /// its window server is.
    #[must_use]
    pub fn of(session: Option<&str>, server: u32) -> Started {
        let session = session.and_then(|number| number.parse().ok()).unwrap_or(server);
        Started { session, server }
    }

    fn mark(self) -> String {
        format!("{} {}", self.session, self.server)
    }
}

/// What a sign-in found to open again, or a window server that started
/// again.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    /// The apps that were open.
    pub open: Vec<String>,
    /// Whether what had them ended without a sign-out.
    pub crashed: bool,
    /// Whether the person signed in, and the startup apps are to start.
    pub signed_in: bool,
}

/// What is to be written of the note and the times, at once or on another
/// thread.
#[derive(Debug)]
pub struct Writing {
    home: PathBuf,
    note: Option<Note>,
    /// The times that were measured, and the apps whose times are kept.
    times: Option<(BTreeMap<String, u64>, HashSet<String>)>,
    /// Its place in the order in which they were made.
    number: u64,
    /// The number of the last whose note was written, held while one is.
    written: Arc<Mutex<u64>>,
}

impl Writing {
    /// Writes it. A note that a later one went before is passed over: that
    /// is how things are.
    pub fn write(self) {
        let mut written = self.written.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(times) = &self.times {
            keep_times(&self.home.join(TIMES), times);
        }
        if let Some(note) = self.note.filter(|_| *written < self.number) {
            *written = self.number;
            if let Err(why) = put(&self.home.join(NOTE), &note) {
                crate::log::say(&format!("the open apps are not noted: {why}"));
            }
        }
    }
}

/// Has `path` hold `value`, in JSON.
fn put(path: &Path, value: &impl Serialize) -> std::io::Result<()> {
    let text = serde_json::to_vec(value).map_err(std::io::Error::other)?;
    store::replace(path, &text)
}

/// Adds `measured` to the times in `path`, and lets go of those of apps
/// that are not of `apps`.
fn keep_times(path: &Path, (measured, apps): &(BTreeMap<String, u64>, HashSet<String>)) {
    // Those of earlier sign-ins stay until the app starts again.
    let mut all: BTreeMap<String, u64> = store::read(path, NOTE_MOST)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    all.extend(measured.clone());
    all.retain(|id, _| apps.contains(id));
    if let Err(why) = put(path, &all) {
        crate::log::say(&format!("the startup times are not kept: {why}"));
    }
}

/// The starts of a sign-in and the note of what is open.
#[derive(Debug, Default)]
pub struct Startup {
    /// The home folder; none where nothing is noted or started.
    home: Option<PathBuf>,
    /// What a sign-in found, until the apps are known.
    found: Option<Found>,
    /// Whether the apps it names may still come back by themselves.
    returns: bool,
    queue: VecDeque<Next>,
    started: HashSet<String>,
    /// The mark's file, and its first lines: the start, and what kind of
    /// sign-in it found.
    mark: Option<(PathBuf, String)>,
    /// Those that the sign-in found open, which the mark holds until it is
    /// through: the note is of what is open now.
    pending: Vec<String>,
    /// The startup apps among them, whose time is measured.
    timed: HashSet<String>,
    waits: BTreeMap<String, Instant>,
    times: BTreeMap<String, u64>,
    /// The apps that have windows.
    open: Vec<String>,
    /// Those that were open as the person began to sign out, while they do.
    leaving: Option<Vec<String>>,
    /// Whether the note, and the times, are to be written.
    note_due: bool,
    times_due: bool,
    /// Whether a [`Writing`] is on its way.
    writes: bool,
    /// The number of the last that was made.
    number: u64,
    written: Arc<Mutex<u64>>,
}

/// An app to start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Next {
    /// The ID of its launcher.
    pub id: String,
    /// Whether it is a startup app that was not open: its manifest may say
    /// how it starts by itself, such as without a window. One that was open
    /// comes back as the person had it.
    pub by_itself: bool,
}

/// The first [`APPS_MOST`] of `ids`, each once.
fn bounded(ids: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut seen = HashSet::new();
    ids.into_iter().filter(|id| seen.insert(id.clone())).take(APPS_MOST).collect()
}

impl Startup {
    /// Of the person whose home folder is `home`, as `started` says which
    /// start it is, with `runtime` the runtime folder. Without one nothing
    /// is started or noted.
    #[must_use]
    pub fn begin(
        home: &Path,
        runtime: Option<&Path>,
        started: Started,
    ) -> (Startup, Option<String>) {
        let Some(runtime) = runtime else { return (Startup::default(), None) };
        let note: Note = store::read(&home.join(NOTE), NOTE_MOST)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        let mut open = bounded(note.open);
        let mark = runtime.join(MARK);
        let kept = store::read(&mark, MARK_MOST).ok();
        let kept = kept.as_deref().and_then(|kept| std::str::from_utf8(kept).ok());
        let mut lines = kept.unwrap_or_default().lines();
        let (of, kind) = (lines.next(), lines.next());
        let mut startup = Startup { home: Some(home.to_owned()), ..Startup::default() };
        let (signed_in, crashed) = if of == Some(&started.mark()) {
            // Without a second line the sign-in is through.
            let Some(kind) = kind else {
                startup.open = open;
                return (startup, None);
            };
            // One that ended on its way: what is left of it goes on.
            let mut left = Vec::new();
            for line in lines.take(3 * APPS_MOST) {
                match line.split_once(' ') {
                    Some(("open", id)) => left.push(id.to_owned()),
                    Some(("started", id)) => {
                        startup.started.insert(id.to_owned());
                    }
                    _ => {}
                }
            }
            open = bounded(left);
            (kind.starts_with("in"), kind.ends_with("crashed"))
        } else {
            let session = of.and_then(|of| of.split_once(' ')).map(|(session, _)| session);
            let signed_in = session != Some(&started.session.to_string());
            // Within a session nothing ends with a sign-out.
            (signed_in, !(signed_in && note.signed_out))
        };
        open.retain(|id| !startup.started.contains(id));
        startup.pending.clone_from(&open);
        startup.found = Some(Found { open, crashed, signed_in });
        startup.returns = !signed_in;
        startup.note_due = true;
        let kind = [["again", "again crashed"], ["in", "in crashed"]];
        let kind = kind[usize::from(signed_in)][usize::from(crashed)];
        startup.mark = Some((mark, format!("{}\n{kind}", started.mark())));
        let wrong = startup.keep_mark().err();
        (startup, wrong)
    }

    /// Writes how far the sign-in is: the apps it has started while it is on
    /// its way, so that none starts twice, and the start alone once it is
    /// through.
    fn keep_mark(&mut self) -> Result<(), String> {
        let Some((path, head)) = &self.mark else { return Ok(()) };
        let through = self.found.is_none() && self.queue.is_empty();
        let text = if through {
            self.pending.clear();
            head.lines().next().unwrap_or_default().to_owned()
        } else {
            let open = self.pending.iter().filter(|id| !self.started.contains(*id));
            let mut started: Vec<&String> = self.started.iter().collect();
            started.sort_unstable();
            let open = open.map(|id| format!("open {id}"));
            let started = started.into_iter().map(|id| format!("started {id}"));
            iter::once(head.clone()).chain(open).chain(started).collect::<Vec<_>>().join("\n")
        };
        store::replace(path, text.as_bytes()).map_err(|why| format!("{}: {why}", path.display()))
    }

    /// As [`Startup::keep_mark`], saying what is wrong.
    fn mark_progress(&mut self) {
        if let Err(why) = self.keep_mark() {
            crate::log::say(&why);
        }
    }

    /// What the sign-in found, while it still waits for the apps.
    #[must_use]
    pub fn waits_with(&self) -> Option<&Found> {
        self.found.as_ref()
    }

    /// What the sign-in found, once: the caller asks for it when it knows
    /// the apps.
    pub fn found(&mut self) -> Option<Found> {
        self.found.take()
    }

    /// Whether what a sign-in found still waits.
    #[must_use]
    pub fn finds(&self) -> bool {
        self.found.is_some()
    }

    /// Whether the apps that were open may still come back by themselves, as
    /// they do for [`RETURNS_WITHIN`] after a window server started again.
    #[must_use]
    pub fn returns(&self) -> bool {
        self.returns
    }

    /// They have had their time for that.
    pub fn returned(&mut self) {
        self.returns = false;
    }

    /// Has `open` and then `apps` be started, none that has been.
    pub fn line_up(&mut self, open: &[String], apps: &[&str]) {
        self.timed.extend(apps.iter().take(APPS_MOST).map(|&id| id.to_owned()));
        let open = open.iter().map(|id| (id.as_str(), false));
        for (id, by_itself) in open.chain(apps.iter().map(|&id| (id, true))) {
            let there = self.queue.iter().any(|queued| queued.id == id);
            if !there && !self.started.contains(id) && self.queue.len() < 2 * APPS_MOST {
                self.queue.push_back(Next { id: id.to_owned(), by_itself });
            }
        }
        self.mark_progress();
    }

    /// Whether an app waits to be started.
    #[must_use]
    pub fn waiting(&self) -> bool {
        !self.queue.is_empty()
    }

    /// The next app to start, at `now`.
    pub fn next(&mut self, now: Instant) -> Option<Next> {
        let next = self.queue.pop_front()?;
        self.started.insert(next.id.clone());
        // Before it starts, so that it is not started again.
        self.mark_progress();
        if self.timed.contains(&next.id) {
            self.waits.insert(next.id.clone(), now);
        }
        Some(next)
    }

    /// Takes in that the windows are of the launchers `open`, at `now`:
    /// times the apps whose first window came, and notes what is open.
    pub fn windows(&mut self, open: impl IntoIterator<Item = String>, now: Instant) {
        if self.home.is_none() {
            return;
        }
        let open = bounded(open);
        let before = self.times.len();
        for id in &open {
            if let Some(began) = self.waits.remove(id) {
                let took = now.saturating_duration_since(began);
                if took <= TIMED_FOR {
                    self.times.insert(id.clone(), u64::try_from(took.as_millis()).unwrap_or(0));
                }
            }
        }
        self.times_due |= self.times.len() != before;
        if open != self.open {
            self.open = open;
            self.note_due |= self.leaving.is_none();
        }
    }

    /// The session signs out, as the window server says: what is open is
    /// noted at once, before a window closes. Returns when it is on the
    /// disk, as the session ends in a moment.
    pub fn leave(&mut self) {
        if self.leaving.is_some() {
            return;
        }
        self.leaving = Some(self.open.clone());
        self.note_due = true;
        if let Some(writing) = self.writing() {
            writing.write();
        }
    }

    /// It does not after all: what is open is noted as before.
    pub fn stay(&mut self) {
        self.note_due |= self.leaving.take().is_some();
    }

    /// What is to be written, for a thread of its own, if something is and
    /// nothing is on its way. [`Startup::wrote`] says when it is done.
    pub fn next_write(&mut self) -> Option<Writing> {
        if self.writes {
            return None;
        }
        let writing = self.writing();
        self.writes = writing.is_some();
        writing
    }

    /// What [`Startup::next_write`] gave is written.
    pub fn wrote(&mut self) {
        self.writes = false;
    }

    /// The note and the times as they are, each if it is due.
    fn writing(&mut self) -> Option<Writing> {
        let home = self.home.clone()?;
        let (note, times) = (take(&mut self.note_due), take(&mut self.times_due));
        if !(note || times) {
            return None;
        }
        self.number += 1;
        let open = self.leaving.as_ref().unwrap_or(&self.open);
        Some(Writing {
            home,
            note: note.then(|| Note { signed_out: self.leaving.is_some(), open: open.clone() }),
            times: times.then(|| (self.times.clone(), self.timed.clone())),
            number: self.number,
            written: Arc::clone(&self.written),
        })
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn ids(ids: &[&str]) -> Vec<String> {
        ids.iter().map(|&id| id.to_owned()).collect()
    }

    fn folders(name: &str) -> (PathBuf, PathBuf) {
        let folder = crate::scratch::folder(name);
        let runtime = folder.join("run");
        fs::create_dir_all(&runtime).unwrap();
        (folder, runtime)
    }

    /// The desktop of the session `session` with its window server
    /// `server`.
    fn starts(home: &Path, session: u32, server: u32) -> Startup {
        let started = Started { session, server };
        let (startup, wrong) = Startup::begin(home, Some(&home.join("run")), started);
        assert_eq!(wrong, None);
        startup
    }

    /// Writes what is due, as the desktop's thread for it does.
    fn writes(startup: &mut Startup) {
        while let Some(writing) = startup.next_write() {
            writing.write();
            startup.wrote();
        }
    }

    /// The windows come to be of `open`, which is noted if it is to be.
    fn has(startup: &mut Startup, open: &[&str]) {
        startup.windows(ids(open), Instant::now());
        writes(startup);
    }

    /// The note as it is on the disk.
    fn note(home: &Path) -> (bool, Vec<String>) {
        let note: Note = serde_json::from_slice(&fs::read(home.join(NOTE)).unwrap()).unwrap();
        (note.signed_out, note.open)
    }

    fn drain(startup: &mut Startup) -> Vec<String> {
        std::iter::from_fn(|| startup.next(Instant::now())).map(|next| next.id).collect()
    }

    #[test]
    fn what_was_open_at_a_sign_out_is_found_at_the_next_sign_in_and_only_once() {
        let (home, _) = folders("startup-once");
        let mut first = starts(&home, 1, 1);
        has(&mut first, &["a", "b", "a"]);
        first.leave();
        let mut next = starts(&home, 2, 2);
        writes(&mut next);
        let found = Found { open: ids(&["a", "b"]), crashed: false, signed_in: true };
        assert_eq!(next.found(), Some(found));
        assert_eq!(next.found(), None);
        let found = Found { open: Vec::new(), crashed: true, signed_in: true };
        assert_eq!(starts(&home, 3, 3).found(), Some(found));
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn the_windows_that_go_one_by_one_as_the_session_signs_out_stay_noted() {
        let (home, _) = folders("startup-one-by-one");
        let mut startup = starts(&home, 1, 1);
        has(&mut startup, &["a", "b", "c"]);
        startup.leave();
        for left in [&["b", "c"][..], &["c"], &[]] {
            // It is said again with every other change of the session.
            startup.leave();
            has(&mut startup, left);
            assert_eq!(note(&home), (true, ids(&["a", "b", "c"])));
        }
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn after_a_canceled_sign_out_the_next_one_notes_what_is_open_then() {
        let (home, _) = folders("startup-canceled");
        let mut startup = starts(&home, 1, 1);
        has(&mut startup, &["a", "b"]);
        startup.leave();
        // One closed before the person canceled it.
        has(&mut startup, &["b"]);
        startup.stay();
        writes(&mut startup);
        assert_eq!(note(&home), (false, ids(&["b"])));
        has(&mut startup, &["b", "c"]);
        assert_eq!(note(&home), (false, ids(&["b", "c"])));
        startup.leave();
        has(&mut startup, &[]);
        assert_eq!(note(&home), (true, ids(&["b", "c"])));
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn a_desktopd_started_again_within_a_session_finds_nothing() {
        let (home, _) = folders("startup-again");
        let mut first = starts(&home, 7, 70);
        // It was through with what it found.
        first.found();
        first.line_up(&[], &[]);
        has(&mut first, &["a"]);
        let mut again = starts(&home, 7, 70);
        assert!(!again.finds());
        // What is open stays noted.
        again.leave();
        assert_eq!(starts(&home, 8, 80).found().unwrap().open, ids(&["a"]));
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn a_desktopd_that_ends_amid_a_sign_in_goes_on_with_what_is_left() {
        let (home, _) = folders("startup-amid");
        let mut before = starts(&home, 1, 1);
        has(&mut before, &["a", "b"]);
        before.leave();
        let mut first = starts(&home, 2, 2);
        writes(&mut first);
        let found = first.found().unwrap();
        first.line_up(&found.open, &["c"]);
        assert_eq!(first.next(Instant::now()).unwrap().id, "a");
        writes(&mut first);
        let mut second = starts(&home, 2, 2);
        let found = Found { open: ids(&["b"]), crashed: false, signed_in: true };
        assert_eq!(second.found(), Some(found.clone()));
        second.line_up(&found.open, &["a", "c"]);
        assert_eq!(drain(&mut second), ["b", "c"]);
        assert!(!starts(&home, 2, 2).finds(), "it is through");
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn a_window_server_started_again_within_a_session_is_no_sign_in() {
        let (home, _) = folders("startup-server");
        has(&mut starts(&home, 7, 70), &["a"]);
        let mut again = starts(&home, 7, 71);
        let found = Found { open: ids(&["a"]), crashed: true, signed_in: false };
        assert_eq!(again.found(), Some(found));
        assert!(again.returns());
        again.returned();
        assert!(!again.returns());
        // It ended while the session was on its way out.
        has(&mut again, &["a"]);
        again.leave();
        assert!(starts(&home, 7, 72).found().unwrap().crashed);
        // The next session is one, though its window server has the number.
        let mut next = starts(&home, 8, 72);
        assert!(next.found().unwrap().signed_in && !next.returns());
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn a_desktop_in_no_session_is_as_long_as_its_window_server() {
        assert_eq!(Started::of(Some("12"), 70), Started { session: 12, server: 70 });
        for none in [None, Some(""), Some("c1")] {
            assert_eq!(Started::of(none, 70), Started { session: 70, server: 70 });
        }
    }

    #[test]
    fn one_list_is_written_at_a_time_and_the_latest_last() {
        let (home, _) = folders("startup-order");
        let mut startup = starts(&home, 1, 1);
        startup.windows(ids(&["a"]), Instant::now());
        let first = startup.next_write().unwrap();
        startup.windows(ids(&["a", "b"]), Instant::now());
        startup.windows(ids(&["b"]), Instant::now());
        assert!(startup.next_write().is_none(), "one is on its way");
        first.write();
        startup.wrote();
        writes(&mut startup);
        assert_eq!(note(&home), (false, ids(&["b"])));
        // One that is on its way as the session signs out comes too late.
        startup.windows(ids(&["c"]), Instant::now());
        let late = startup.next_write().unwrap();
        startup.leave();
        late.write();
        assert_eq!(note(&home), (true, ids(&["c"])));
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn open_apps_go_first_then_startup_apps_and_none_twice_and_at_most_thirty_two() {
        let mut startup = Startup::default();
        startup.line_up(&ids(&["b", "a"]), &["a", "c"]);
        let by_itself: Vec<bool> = startup.queue.iter().map(|next| next.by_itself).collect();
        assert_eq!(by_itself, [false, false, true], "one that was open comes back as it was");
        assert_eq!(drain(&mut startup), ["b", "a", "c"]);
        startup.line_up(&ids(&["a", "d"]), &[]);
        assert_eq!(drain(&mut startup), ["d"]);
        let many: Vec<String> = (0..100).map(|n| format!("app{n}")).collect();
        assert_eq!(bounded(many).len(), APPS_MOST);
    }

    #[test]
    fn a_startup_app_s_time_to_its_first_window_is_kept_and_nothing_else_s() {
        let (home, _) = folders("startup-times");
        let mut startup = starts(&home, 1, 1);
        startup.line_up(&ids(&["open"]), &["a", "slow"]);
        let began = Instant::now();
        while startup.next(began).is_some() {}
        startup.windows(ids(&["a", "open"]), began + Duration::from_millis(350));
        startup.windows(ids(&["a", "slow"]), began + TIMED_FOR + EVERY);
        writes(&mut startup);
        let kept: BTreeMap<String, u64> =
            serde_json::from_slice(&fs::read(home.join(TIMES)).unwrap()).unwrap();
        assert_eq!(kept, BTreeMap::from([("a".to_owned(), 350)]));
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn without_a_runtime_folder_nothing_is_noted() {
        let home = crate::scratch::folder("startup-none");
        let (mut startup, _) = Startup::begin(&home, None, Started { session: 1, server: 1 });
        has(&mut startup, &["a"]);
        startup.leave();
        assert!(!startup.finds() && !home.join(NOTE).exists());
        fs::remove_dir_all(home).unwrap();
    }
}
