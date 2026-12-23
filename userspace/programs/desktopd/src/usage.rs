// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How often and how lately each launcher was started, for "Recent", the
//! order of search results and the mark "New".
//!
//! A launcher's weight is a count of its starts that halves every 14 days.
//! It is kept with the time it was last added to, and halved only when it
//! is read or added to, so that nothing runs while nothing is started and
//! rounding does not build up. A time that lies after the clock counts as
//! now: the wall clock may go back. "Recent" goes by a count of starts, not
//! by the clock.
//!
//! The record is `~/.local/state/desktopd/usage.json`, the person's alone.
//! One that does not read is set aside as `usage.json.bad` and begun again.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::store;

/// The record's place below the home folder.
pub const PERSONAL: &str = ".local/state/desktopd/usage.json";

/// In how many seconds a launcher's weight halves.
const HALF_LIFE_S: f64 = 14.0 * 86_400.0;

/// For how long an app that came is new, unless it is opened.
const NEW_FOR_S: u64 = 3 * 86_400;

/// For how long the counts of an app that is gone are kept, so that one
/// installed again is found as it was.
const KEPT_GONE_S: u64 = 30 * 86_400;

/// The most launchers counted: every one a list and the system can hold,
/// three times over for those that are gone.
const APPS_MOST: usize = 2048;

/// The most texts remembered with what was chosen after them.
const TYPED_MOST: usize = 200;

/// The most characters of a remembered text and of an ID.
const TEXT_MOST: usize = 64;
const ID_MOST: usize = 256;

/// The most bytes of the record, which every entry at its longest fits in.
const FILE_MOST: u64 = 2 * 1024 * 1024;

/// How far apart two writes of the record are at the least.
const WRITE_EVERY: Duration = Duration::from_secs(10);

/// What is kept of one launcher.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Counted {
    /// The weight at the time `at`.
    weight: f64,
    at: u64,
    /// The number of its last start, 0 before the first.
    seq: u64,
    /// When it was last started, in seconds since 1970.
    last: Option<u64>,
    /// When it came, until it is opened.
    came: Option<u64>,
    /// Since when no list has it.
    gone: Option<u64>,
}

impl Counted {
    /// The weight at `now`.
    fn weight_at(&self, now: u64) -> f64 {
        // Exact for any time between two starts that a machine sees.
        #[expect(clippy::cast_precision_loss, reason = "see above")]
        let since = now.saturating_sub(self.at) as f64;
        self.weight * (-since / HALF_LIFE_S).exp2()
    }
}

/// What was opened after a text was typed.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Typed {
    text: String,
    app: String,
    count: u32,
    seq: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Record {
    /// The count of all starts.
    seq: u64,
    /// Whether a list of apps was ever seen: the apps of the first are not
    /// new.
    listed: bool,
    apps: BTreeMap<String, Counted>,
    typed: Vec<Typed>,
}

/// How much a launcher counts in a search: greater is earlier.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Score {
    /// How often it was opened after typing that text.
    pub typed: u32,
    /// How often and how lately it was opened at all.
    pub weight: f64,
}

/// The record of the person's starts.
#[derive(Debug)]
pub struct Usage {
    file: PathBuf,
    record: Record,
    /// Whether the record holds what no [`Save`] took.
    dirty: bool,
    /// When the last [`Save`] was made, and whether it is under way.
    written: Option<Instant>,
    saving: bool,
    /// How many were made, and the last that is in the file.
    saves: u64,
    last: Arc<Mutex<u64>>,
}

/// The record as it was, to be written.
#[derive(Debug)]
pub struct Save {
    file: PathBuf,
    bytes: Vec<u8>,
    number: u64,
    last: Arc<Mutex<u64>>,
}

impl Save {
    /// Writes it, unless a later one was. It waits for the disk, and is not
    /// for the thread that draws.
    ///
    /// # Errors
    ///
    /// Why it was not written.
    pub fn write(self) -> io::Result<()> {
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        if self.number > *last {
            store::replace(&self.file, &self.bytes)?;
            *last = self.number;
        }
        Ok(())
    }
}

fn clean(text: &str, most: usize) -> bool {
    !text.is_empty() && text.chars().count() <= most && !text.chars().any(char::is_control)
}

/// The record in `bytes`, without what it cannot hold.
fn parse(bytes: &[u8]) -> Result<Record, String> {
    let mut record: Record = serde_json::from_slice(bytes).map_err(|why| why.to_string())?;
    record.apps.retain(|id, app| clean(id, ID_MOST) && app.weight.is_finite() && app.weight >= 0.0);
    record.typed.retain(|t| clean(&t.text, TEXT_MOST) && clean(&t.app, ID_MOST));
    record.typed.truncate(TYPED_MOST);
    while record.apps.len() > APPS_MOST {
        record.apps.pop_last();
    }
    Ok(record)
}

impl Usage {
    /// The record in `file`, or an empty one. The words say why a file that
    /// is there was not taken.
    #[must_use]
    pub fn load(file: PathBuf) -> (Usage, Option<String>) {
        let read = match store::read(&file, FILE_MOST) {
            Ok(bytes) => parse(&bytes),
            Err(why) if why.kind() == io::ErrorKind::NotFound => Ok(Record::default()),
            Err(why) => Err(why.to_string()),
        };
        let (record, wrong) = match read {
            Ok(record) => (record, None),
            Err(why) => {
                let mut aside = file.clone().into_os_string();
                aside.push(".bad");
                let kept = match fs::rename(&file, &aside) {
                    Ok(()) => format!("kept as {}", Path::new(&aside).display()),
                    Err(err) => format!("it cannot be set aside: {err}"),
                };
                (Record::default(), Some(format!("{}: {why}; {kept}", file.display())))
            }
        };
        let usage = Usage {
            file,
            record,
            dirty: false,
            written: None,
            saving: false,
            saves: 0,
            last: Arc::default(),
        };
        (usage, wrong)
    }

    /// The launcher `id` was started at `now`, in seconds since 1970. `typed`
    /// is the text typed when it was chosen in a search, as
    /// [`crate::search::Index::typed`] gives it, or empty.
    pub fn opened(&mut self, id: &str, typed: &str, now: u64) {
        if !clean(id, ID_MOST) {
            return;
        }
        self.record.seq += 1;
        let seq = self.record.seq;
        let app = self.record.apps.entry(id.to_owned()).or_default();
        app.weight = app.weight_at(now) + 1.0;
        app.at = now;
        app.last = Some(now);
        app.seq = seq;
        app.came = None;
        app.gone = None;
        let typed: String = typed.chars().take(TEXT_MOST).collect();
        if clean(&typed, TEXT_MOST) {
            let known = self.record.typed.iter_mut().find(|t| t.text == typed && t.app == id);
            if let Some(known) = known {
                known.count = known.count.saturating_add(1);
                known.seq = seq;
            } else {
                if self.record.typed.len() >= TYPED_MOST {
                    let least = self.record.typed.iter().enumerate();
                    let least = least.min_by_key(|(_, t)| (t.count, t.seq)).map(|(at, _)| at);
                    if let Some(least) = least {
                        self.record.typed.swap_remove(least);
                    }
                }
                let app = id.to_owned();
                self.record.typed.push(Typed { text: typed, app, count: 1, seq });
            }
        }
        self.trim();
        self.dirty = true;
    }

    /// Takes in the IDs of every app there is at `now`: marks those that
    /// came and those that are gone, and drops those gone for 30 days.
    ///
    /// The IDs dropped are returned. A pin of one of them is kept in
    /// desktop.json until then, hidden, in case the app comes back, and is
    /// for the caller to take out. `ids` is to be a whole list, never what
    /// is left while bundled is away.
    pub fn list<'a>(&mut self, ids: impl IntoIterator<Item = &'a str>, now: u64) -> Vec<String> {
        let ids: HashSet<&str> = ids.into_iter().filter(|id| clean(id, ID_MOST)).collect();
        let first = !self.record.listed;
        let mut changed = first;
        for &id in &ids {
            if let Some(app) = self.record.apps.get_mut(id) {
                changed |= app.gone.take().is_some();
                // A time ahead of the clock would keep the mark for good.
                if app.came.is_some_and(|came| came > now) {
                    app.came = Some(now);
                    changed = true;
                }
            } else {
                let came = (!first).then_some(now);
                self.record.apps.insert(id.to_owned(), Counted { came, ..Counted::default() });
                changed = true;
            }
        }
        let mut dropped = Vec::new();
        self.record.apps.retain(|id, app| {
            if ids.contains(id.as_str()) {
                return true;
            }
            changed |= app.gone.is_none();
            // Nothing else moves it: a clock that is wrong for a while and
            // then right again does not end the 30 days.
            let since = *app.gone.get_or_insert(now);
            let kept = now.saturating_sub(since) < KEPT_GONE_S;
            if !kept {
                dropped.push(id.clone());
            }
            kept
        });
        changed |= !dropped.is_empty();
        let apps = &self.record.apps;
        self.record.typed.retain(|t| apps.contains_key(&t.app));
        self.record.listed = true;
        self.trim();
        self.dirty |= changed;
        dropped
    }

    /// Takes `id` out of "Recent". What it counts in a search stays.
    pub fn forget_recent(&mut self, id: &str) {
        if let Some(app) = self.record.apps.get_mut(id) {
            self.dirty |= app.seq != 0;
            app.seq = 0;
        }
    }

    /// Empties "Recent". What each counts in a search stays.
    pub fn clear_recent(&mut self) {
        for app in self.record.apps.values_mut() {
            self.dirty |= app.seq != 0;
            app.seq = 0;
        }
    }

    /// Keeps the record within [`APPS_MOST`]: the gone go first, then the
    /// longest unused.
    fn trim(&mut self) {
        while self.record.apps.len() > APPS_MOST {
            let least =
                self.record.apps.iter().min_by_key(|(_, app)| (app.gone.is_none(), app.seq));
            let Some(id) = least.map(|(id, _)| id.clone()) else { return };
            self.record.apps.remove(&id);
        }
    }

    /// The `n` launchers started last, the latest first; those that are gone
    /// are left out.
    #[must_use]
    pub fn recent(&self, n: usize) -> Vec<&str> {
        let mut started: Vec<(u64, &str)> = self
            .record
            .apps
            .iter()
            .filter(|(_, app)| app.seq > 0 && app.gone.is_none())
            .map(|(id, app)| (app.seq, id.as_str()))
            .collect();
        started.sort_by(|a, b| b.cmp(a));
        started.into_iter().take(n).map(|(_, id)| id).collect()
    }

    /// When `id` was last started, in seconds since 1970.
    #[must_use]
    pub fn last(&self, id: &str) -> Option<u64> {
        self.record.apps.get(id)?.last
    }

    /// How much `id` counts at `now` in a search for `typed`.
    #[must_use]
    pub fn score(&self, id: &str, typed: &str, now: u64) -> Score {
        let after = self.record.typed.iter().find(|t| t.app == id && t.text == typed);
        Score {
            typed: after.map_or(0, |t| t.count),
            weight: self.record.apps.get(id).map_or(0.0, |app| app.weight_at(now)),
        }
    }

    /// Whether `id` is marked "New" at `now`.
    #[must_use]
    pub fn is_new(&self, id: &str, now: u64) -> bool {
        let came = self.record.apps.get(id).and_then(|app| app.came);
        came.is_some_and(|came| now.saturating_sub(came) < NEW_FOR_S)
    }

    /// When [`Usage::save`] is due, for the program's poll: never while there
    /// is nothing to write or the last is still being written.
    #[must_use]
    pub fn save_at(&self, now: Instant) -> Option<Instant> {
        let due = || self.written.map_or(now, |at| (at + WRITE_EVERY).max(now));
        (self.dirty && !self.saving).then(due)
    }

    /// The record to be written, if it holds what the file does not. The
    /// program asks for it when [`Usage::save_at`] is reached, and tells
    /// [`Usage::saved`] what became of it; dropping the record writes it
    /// too.
    ///
    /// # Errors
    ///
    /// Why there is none.
    pub fn save(&mut self, now: Instant) -> io::Result<Option<Save>> {
        if !self.dirty || self.saving {
            return Ok(None);
        }
        // A failure waits its turn too, or the program would spin on it.
        self.written = Some(now);
        self.made().map(Some)
    }

    fn made(&mut self) -> io::Result<Save> {
        let bytes = serde_json::to_vec(&self.record)?;
        (self.dirty, self.saving) = (false, true);
        self.saves += 1;
        let (file, last) = (self.file.clone(), Arc::clone(&self.last));
        Ok(Save { file, bytes, number: self.saves, last })
    }

    /// The last [`Save`] ended; one that was not written is made again when
    /// the next is due.
    pub fn saved(&mut self, written: bool) {
        self.saving = false;
        self.dirty |= !written;
    }
}

impl Drop for Usage {
    fn drop(&mut self) {
        if self.dirty || self.saving {
            // Nothing is left to tell of a failure at the end.
            let _ = self.made().and_then(Save::write);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    const DAY: u64 = 86_400;
    const NOW: u64 = 1_800_000_000;

    fn empty(name: &str) -> (Usage, PathBuf) {
        let file = crate::scratch::folder(name).join("desktopd/usage.json");
        (Usage::load(file.clone()).0, file)
    }

    #[test]
    fn a_weight_halves_every_fourteen_days() {
        let (mut usage, _) = empty("halves");
        usage.opened("a", "", NOW);
        assert!((usage.score("a", "", NOW + 14 * DAY).weight - 0.5).abs() < 1e-12);
        usage.opened("a", "", NOW + 14 * DAY);
        assert!((usage.score("a", "", NOW + 28 * DAY).weight - 0.75).abs() < 1e-12);
    }

    #[test]
    fn a_clock_that_goes_back_neither_grows_a_weight_nor_reorders_recent() {
        let (mut usage, _) = empty("back");
        usage.opened("a", "", NOW);
        usage.opened("b", "", NOW - 100 * DAY);
        assert!((usage.score("a", "", NOW - 50 * DAY).weight - 1.0).abs() < 1e-12);
        assert_eq!(usage.recent(5), ["b", "a"]);
        assert_eq!(usage.recent(1), ["b"]);
    }

    #[test]
    fn the_text_typed_counts_for_what_was_chosen_after_it() {
        let (mut usage, _) = empty("typed");
        usage.opened("a", "te", NOW);
        usage.opened("a", "te", NOW);
        assert_eq!(usage.score("a", "te", NOW).typed, 2);
        assert_eq!(usage.score("a", "ter", NOW).typed, 0);
        assert_eq!(usage.score("b", "te", NOW).typed, 0);
    }

    #[test]
    fn at_most_200_texts_are_kept_and_the_least_used_goes() {
        let (mut usage, _) = empty("texts");
        usage.opened("a", "often", NOW);
        usage.opened("a", "often", NOW);
        for n in 0..TYPED_MOST {
            usage.opened("a", &format!("t{n}"), NOW);
        }
        assert_eq!(usage.record.typed.len(), TYPED_MOST);
        assert_eq!(usage.score("a", "often", NOW).typed, 2);
        assert_eq!(usage.score("a", "t0", NOW).typed, 0);
        assert_eq!(usage.score("a", "t1", NOW).typed, 1);
    }

    #[test]
    fn an_app_that_came_is_new_for_three_days_or_until_opened() {
        let (mut usage, _) = empty("new");
        usage.list(["a"], NOW);
        assert!(!usage.is_new("a", NOW));
        usage.list(["a", "b", "c"], NOW);
        assert!(usage.is_new("b", NOW + 3 * DAY - 1));
        assert!(!usage.is_new("b", NOW + 3 * DAY));
        usage.opened("c", "", NOW);
        assert!(!usage.is_new("c", NOW));
        // The clock went back a year: the mark still ends three days on.
        usage.list(["a", "b", "c"], NOW - 365 * DAY);
        assert!(!usage.is_new("b", NOW - 362 * DAY));
    }

    #[test]
    fn counts_of_an_app_that_is_gone_are_dropped_after_30_days() {
        let (mut usage, _) = empty("gone");
        usage.list(["a", "b"], NOW);
        usage.opened("b", "bee", NOW);
        usage.list(["a"], NOW);
        assert!(usage.recent(5).is_empty());
        assert!(usage.list(["a"], NOW + 29 * DAY).is_empty());
        assert_eq!(usage.score("b", "bee", NOW).typed, 1);
        assert_eq!(usage.list(["a"], NOW + 30 * DAY), ["b"]);
        assert_eq!(usage.score("b", "bee", NOW), Score::default());
    }

    #[test]
    fn a_clock_that_was_wrong_for_a_while_does_not_drop_the_counts() {
        let (mut usage, _) = empty("clock");
        usage.list(["a", "b"], NOW);
        usage.list(["a"], NOW);
        // As a machine whose clock ran down starts.
        assert!(usage.list(["a"], 0).is_empty());
        assert!(usage.list(["a"], NOW + DAY).is_empty());
        assert_eq!(usage.list(["a"], NOW + 30 * DAY), ["b"]);
    }

    #[test]
    fn recent_forgets_one_or_all_and_a_search_still_counts_them() {
        let (mut usage, _) = empty("forget");
        usage.opened("a", "", NOW);
        usage.opened("b", "", NOW);
        usage.forget_recent("b");
        assert_eq!(usage.recent(5), ["a"]);
        usage.clear_recent();
        assert!(usage.recent(5).is_empty());
        assert!(usage.score("a", "", NOW).weight > 0.0);
    }

    #[test]
    fn the_record_is_written_for_the_person_alone_and_read_back() {
        let (mut usage, file) = empty("written");
        let start = Instant::now();
        assert_eq!(usage.save_at(start), None);
        usage.opened("a", "te", NOW);
        assert_eq!(usage.save_at(start), Some(start));
        let save = usage.save(start).unwrap().unwrap();
        usage.opened("b", "", NOW);
        assert_eq!(usage.save_at(start), None, "one after another");
        save.write().unwrap();
        usage.saved(true);
        assert_eq!(usage.save_at(start), Some(start + WRITE_EVERY));
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!((mode(&file), mode(file.parent().unwrap())), (0o600, 0o700));
        // Dropping it writes what waits.
        drop(usage);
        let (again, wrong) = Usage::load(file);
        assert_eq!((wrong, again.recent(5)), (None, vec!["b", "a"]));
        assert_eq!(again.score("a", "te", NOW).typed, 1);
    }

    #[test]
    fn an_older_save_never_takes_the_place_of_a_later_one() {
        let (mut usage, file) = empty("order");
        usage.opened("a", "", NOW);
        let late = usage.save(Instant::now()).unwrap().unwrap();
        usage.opened("b", "", NOW);
        drop(usage);
        late.write().unwrap();
        assert_eq!(Usage::load(file).0.recent(5), ["b", "a"]);
    }

    #[test]
    fn a_save_that_failed_is_made_again() {
        let (mut usage, file) = empty("again");
        let start = Instant::now();
        usage.opened("a", "", NOW);
        assert!(usage.save(start).unwrap().is_some());
        usage.saved(false);
        assert_eq!(usage.save_at(start), Some(start + WRITE_EVERY));
        usage.save(start).unwrap().unwrap().write().unwrap();
        assert_eq!(Usage::load(file).0.recent(5), ["a"]);
    }

    #[test]
    fn a_record_that_does_not_read_is_set_aside_and_begun_again() {
        let file = crate::scratch::folder("bad").join("usage.json");
        fs::write(&file, "{\"apps\": 3}").unwrap();
        let (usage, wrong) = Usage::load(file.clone());
        assert!(wrong.unwrap().contains("usage.json.bad"));
        assert!(usage.recent(5).is_empty() && !file.exists());
        assert_eq!(fs::read(file.with_extension("json.bad")).unwrap(), b"{\"apps\": 3}");
    }
}
