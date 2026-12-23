// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What starts by itself at a sign-in: the apps that were open when the
//! person signed out ("Open my apps again"), then their startup apps, one
//! every 200 ms, quietly and none twice.
//!
//! The note of the open apps is `~/.local/state/desktopd/session.json`,
//! kept as the windows come and go. It says whether the person signed out,
//! so that a session that ended without it is asked about first. A mark in
//! the runtime folder, with the number of the window server's process,
//! tells a desktopd that is started again within a session, which starts
//! nothing. How long each startup app took to its first window is in
//! `startup.json` beside the note, for the Settings program.
//!
//! When an app did not start at sign-in, the system's log has what the
//! window server said of it.

use std::collections::{BTreeMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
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

/// How long a window is waited for to time an app: what takes longer is not
/// its start any more.
const TIMED_FOR: Duration = Duration::from_secs(60);

/// The most bytes of the note, which [`APPS_MOST`] IDs at their longest
/// fit in.
const NOTE_MOST: u64 = 16 * 1024;

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Note {
    signed_out: bool,
    open: Vec<String>,
}

/// What a sign-in found to open again.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    /// The apps that were open.
    pub open: Vec<String>,
    /// Whether the session that had them ended without a sign-out.
    pub crashed: bool,
}

/// The starts of a sign-in and the note of what is open.
#[derive(Debug, Default)]
pub struct Startup {
    /// The home folder; none where nothing is noted or started.
    home: Option<PathBuf>,
    /// What a sign-in found, until the apps are known.
    found: Option<Found>,
    queue: VecDeque<String>,
    started: HashSet<String>,
    /// The startup apps among them, whose time is measured.
    timed: HashSet<String>,
    waits: BTreeMap<String, Instant>,
    times: BTreeMap<String, u64>,
    open: Vec<String>,
    /// Whether the person is signing out, after which the windows that
    /// close are not the ones to forget.
    leaving: bool,
}

/// The first [`APPS_MOST`] of `ids`, each once.
fn bounded(ids: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut seen = HashSet::new();
    ids.into_iter().filter(|id| seen.insert(id.clone())).take(APPS_MOST).collect()
}

impl Startup {
    /// Of the person whose home folder is `home`, in the session of the
    /// window server with the process number `server`, with `runtime` the
    /// runtime folder. Without one nothing is started or noted.
    #[must_use]
    pub fn begin(home: &Path, runtime: Option<&Path>, server: u32) -> (Startup, Option<String>) {
        let Some(runtime) = runtime else { return (Startup::default(), None) };
        let note: Note = store::read(&home.join(NOTE), NOTE_MOST)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        let open = bounded(note.open);
        let mark = runtime.join(MARK);
        let server = server.to_string();
        let again = store::read(&mark, 16).is_ok_and(|kept| kept == server.as_bytes());
        let mut startup = Startup { home: Some(home.to_owned()), ..Startup::default() };
        if again {
            startup.open = open;
            return (startup, None);
        }
        startup.found = Some(Found { open, crashed: !note.signed_out });
        // What was found is opened once.
        startup.write(false);
        let wrong = store::replace(&mark, server.as_bytes()).err();
        (startup, wrong.map(|why| format!("{}: {why}", mark.display())))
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

    /// Has `open` and then `apps` be started, none that has been.
    pub fn line_up(&mut self, open: &[String], apps: &[&str]) {
        self.timed.extend(apps.iter().take(APPS_MOST).map(|&id| id.to_owned()));
        for id in open.iter().map(String::as_str).chain(apps.iter().copied()) {
            let there = self.queue.iter().any(|queued| queued == id);
            if !there && !self.started.contains(id) && self.queue.len() < 2 * APPS_MOST {
                self.queue.push_back(id.to_owned());
            }
        }
    }

    /// Whether an app waits to be started.
    #[must_use]
    pub fn waiting(&self) -> bool {
        !self.queue.is_empty()
    }

    /// The next app to start, at `now`.
    pub fn next(&mut self, now: Instant) -> Option<String> {
        let id = self.queue.pop_front()?;
        self.started.insert(id.clone());
        if self.timed.contains(&id) {
            self.waits.insert(id.clone(), now);
        }
        Some(id)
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
        if self.times.len() != before {
            self.keep_times();
        }
        if !self.leaving && open != self.open {
            self.open = open;
            self.write(false);
        }
    }

    /// The person signs out, restarts or shuts down.
    pub fn leave(&mut self) {
        self.leaving = true;
        self.write(true);
    }

    /// They stay after all, as that was refused.
    pub fn stay(&mut self) {
        if std::mem::take(&mut self.leaving) {
            self.write(false);
        }
    }

    /// Writes the note. It is small, and has to be there before the session
    /// ends, so it is written here and not later.
    fn write(&self, signed_out: bool) {
        let Some(home) = &self.home else { return };
        let note = Note { signed_out, open: self.open.clone() };
        let path = home.join(NOTE);
        if let Err(why) = serde_json::to_vec(&note)
            .map_err(std::io::Error::other)
            .and_then(|text| store::replace(&path, &text))
        {
            crate::log::say(&format!("the open apps are not noted: {why}"));
        }
    }

    fn keep_times(&mut self) {
        let Some(home) = &self.home else { return };
        let path = home.join(TIMES);
        // Those of earlier sign-ins stay until the app starts again.
        let mut all: BTreeMap<String, u64> = store::read(&path, NOTE_MOST)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        all.extend(self.times.clone());
        all.retain(|id, _| self.timed.contains(id));
        if let Err(why) = serde_json::to_vec(&all)
            .map_err(std::io::Error::other)
            .and_then(|text| store::replace(&path, &text))
        {
            crate::log::say(&format!("the startup times are not kept: {why}"));
        }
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

    fn drain(startup: &mut Startup) -> Vec<String> {
        std::iter::from_fn(|| startup.next(Instant::now())).collect()
    }

    #[test]
    fn what_was_open_at_a_sign_out_is_found_at_the_next_sign_in_and_only_once() {
        let (home, runtime) = folders("startup-once");
        let (mut first, wrong) = Startup::begin(&home, Some(&runtime), 1);
        assert_eq!(wrong, None);
        first.windows(ids(&["a", "b", "a"]), Instant::now());
        first.leave();
        // The windows close as the session ends.
        first.windows([], Instant::now());
        let (mut next, _) = Startup::begin(&home, Some(&runtime), 2);
        assert_eq!(next.found(), Some(Found { open: ids(&["a", "b"]), crashed: false }));
        assert_eq!(next.found(), None);
        let (mut third, _) = Startup::begin(&home, Some(&runtime), 3);
        assert_eq!(third.found(), Some(Found { open: Vec::new(), crashed: true }));
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn a_session_without_a_sign_out_is_told_and_a_refused_one_counts_as_none() {
        let (home, runtime) = folders("startup-crash");
        let (mut first, _) = Startup::begin(&home, Some(&runtime), 1);
        first.windows(ids(&["a"]), Instant::now());
        first.leave();
        first.stay();
        let (mut next, _) = Startup::begin(&home, Some(&runtime), 2);
        assert_eq!(next.found(), Some(Found { open: ids(&["a"]), crashed: true }));
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn a_desktopd_started_again_within_a_session_finds_nothing() {
        let (home, runtime) = folders("startup-again");
        let (mut first, _) = Startup::begin(&home, Some(&runtime), 7);
        first.windows(ids(&["a"]), Instant::now());
        let (mut again, _) = Startup::begin(&home, Some(&runtime), 7);
        assert!(!again.finds());
        // What is open stays noted.
        again.leave();
        let (mut next, _) = Startup::begin(&home, Some(&runtime), 8);
        assert_eq!(next.found().unwrap().open, ids(&["a"]));
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn open_apps_go_first_then_startup_apps_and_none_twice_and_at_most_thirty_two() {
        let mut startup = Startup::default();
        startup.line_up(&ids(&["b", "a"]), &["a", "c"]);
        assert_eq!(drain(&mut startup), ["b", "a", "c"]);
        startup.line_up(&ids(&["a", "d"]), &[]);
        assert_eq!(drain(&mut startup), ["d"]);
        let many: Vec<String> = (0..100).map(|n| format!("app{n}")).collect();
        assert_eq!(bounded(many).len(), APPS_MOST);
    }

    #[test]
    fn a_startup_app_s_time_to_its_first_window_is_kept_and_nothing_else_s() {
        let (home, runtime) = folders("startup-times");
        let (mut startup, _) = Startup::begin(&home, Some(&runtime), 1);
        startup.line_up(&ids(&["open"]), &["a", "slow"]);
        let began = Instant::now();
        while startup.next(began).is_some() {}
        startup.windows(ids(&["a", "open"]), began + Duration::from_millis(350));
        startup.windows(ids(&["a", "slow"]), began + TIMED_FOR + EVERY);
        let kept: BTreeMap<String, u64> =
            serde_json::from_slice(&fs::read(home.join(TIMES)).unwrap()).unwrap();
        assert_eq!(kept, BTreeMap::from([("a".to_owned(), 350)]));
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn without_a_runtime_folder_nothing_is_noted() {
        let home = crate::scratch::folder("startup-none");
        let (mut startup, _) = Startup::begin(&home, None, 1);
        startup.windows(ids(&["a"]), Instant::now());
        startup.leave();
        assert!(!startup.finds() && !home.join(NOTE).exists());
        fs::remove_dir_all(home).unwrap();
    }
}
