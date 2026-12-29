// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What keeps the log from being made to grow. A record of what changed
//! nothing and that nobody was asked about is quiet
//! ([`Log::write_quiet`]). A client has a hundred of those in a minute each
//! for itself, and one record with a count stands for the rest. The first in a
//! minute that gave the client something of an app has its own record past
//! those too, so that no client hides which app it read among calls that read
//! nothing. Once the file of the day holds [`QUIET_DAY_MOST`] no quiet one goes
//! in, and from [`REFUSED_DAY_MOST`] on none that gave nothing: one record a day
//! says how many there were. What changed something, or what the person
//! was asked about, goes in for as long as [`Log::takes`] says so; past
//! [`DAY_MOST`] nothing that could change anything begins.
//!
//! The counts wait in memory until their minute or their day is over, until
//! somebody reads the log, or until the service ends ([`Log::settle`]). A
//! count that is missing after a crash was of the last minute, or of a day
//! whose file was full.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::time::Duration;

use super::{By, End, Log, Record, What, day_of, file_of};
use crate::now::Now;

/// How many quiet records of one client are written in a minute: more than
/// somebody reads, and at some 300 bytes each no more than 45 MB in a day.
const QUIET_MOST: u32 = 100;

/// How many kinds of reads of a client have a record in a minute past those:
/// more than there are apps on most computers.
const KINDS_MOST: usize = 100;

/// The time that a client's quiet records are counted for.
const MINUTE: Duration = Duration::from_mins(1);

/// How many clients are counted at once: far more than connect at once. Past
/// that the one goes whose minute began first, with its count.
const CLIENTS_MOST: usize = 1000;

/// How many bytes of a day's file quiet records may fill: about a hundred
/// thousand of them. Thirty such days are 1 GB, which a disk that Dukovo
/// installs on has. Clients that begin as one new process after the other have
/// a hundred records each, and end here.
pub(super) const QUIET_DAY_MOST: u64 = 32 << 20;

/// How many of those bytes there may be before a record of what gave nothing
/// is only counted, as a refused call: any program can have as many of those as
/// it likes with nobody's yes, and what a client that was let in reads has the
/// rest.
pub(super) const REFUSED_DAY_MOST: u64 = QUIET_DAY_MOST / 2;

/// How many bytes the file of a day has before clients may change nothing
/// more until the next day. What changes something is some kilobytes, and goes
/// thirty times in a minute with no card at the most: only a client that means
/// to fill the file gets there.
pub(super) const DAY_MOST: u64 = 64 << 20;

/// Quiet records that are not written, as they are one too many.
#[derive(Debug, Default)]
pub(super) struct Quiet {
    /// By the client.
    clients: BTreeMap<String, Minute>,
    /// Those of a day whose file has no more room for them, of every client.
    full: Option<Rest>,
    /// The day whose file is said to be full, and whether that is said of
    /// what changes something too.
    said: Option<(String, bool)>,
}

/// The minute of a client.
#[derive(Debug)]
struct Minute {
    /// When it is over.
    ends: Duration,
    /// How many records it has in the log.
    written: u32,
    /// What it was given, by [`kind_given`]: each has a record.
    given: BTreeSet<(String, String)>,
    /// The rest.
    rest: Option<Rest>,
}

/// Records that are counted and not written.
#[derive(Clone, Debug)]
struct Rest {
    by: By,
    /// When the last of them was.
    at: u64,
    calls: u32,
    /// How many of them were answered.
    ran: u32,
}

impl Rest {
    /// None yet, by whoever `record` is by.
    fn of(by: &By) -> Rest {
        Rest { by: by.clone(), at: 0, calls: 0, ran: 0 }
    }

    fn take(&mut self, record: &Record) {
        let (calls, ran) = match record.what {
            What::More { calls, ran } => (calls, ran),
            What::Call { end: End::Gave | End::Done { .. }, .. } => (1, 1),
            _ => (1, 0),
        };
        self.at = record.at;
        self.calls = self.calls.saturating_add(calls);
        self.ran = self.ran.saturating_add(ran);
    }

    fn record(self) -> Record {
        let what = What::More { calls: self.calls, ran: self.ran };
        Record { at: self.at, by: self.by, app: None, what }
    }
}

/// Whose records are counted together: a client's, or an app's own.
fn whose(record: &Record) -> String {
    match (&record.by, &record.app) {
        (By::Client { key, .. }, _) => key.clone(),
        (_, Some(app)) => format!("app {}", app.key.id),
        (_, None) => String::new(),
    }
}

/// The app and the action that `record` says something was given of, if it does.
fn kind_given(record: &Record) -> Option<(String, String)> {
    let action = match &record.what {
        What::Call { action, end: End::Gave | End::Done { .. }, .. } => action.as_str(),
        What::Read { what } => what,
        What::Data { end: End::Done { .. }, .. } => "",
        _ => return None,
    };
    let app = record.app.as_ref().map_or_default(|app| app.key.id.clone());
    Some((app, action.to_owned()))
}

impl Quiet {
    /// Whether `record` is one too many for its client at `tick`. It is
    /// counted if so. What another client's minute left is put in `over`.
    fn counts(&mut self, record: &Record, tick: Duration, over: &mut Vec<Record>) -> bool {
        self.ended(tick, over);
        let whose = whose(record);
        if self.clients.len() >= CLIENTS_MOST && !self.clients.contains_key(&whose) {
            let first = self.clients.iter().min_by_key(|(_, minute)| minute.ends);
            if let Some(first) = first.map(|(whose, _)| whose.clone()) {
                let minute = self.clients.remove(&first);
                over.extend(minute.and_then(|minute| minute.rest).map(Rest::record));
            }
        }
        let new = || Minute { ends: tick + MINUTE, written: 0, given: BTreeSet::new(), rest: None };
        let minute = self.clients.entry(whose).or_insert_with(new);
        let has_room = minute.given.len() < KINDS_MOST;
        let is_first = kind_given(record).is_some_and(|kind| has_room && minute.given.insert(kind));
        if minute.written < QUIET_MOST || is_first {
            minute.written = minute.written.saturating_add(1);
            return false;
        }
        minute.rest.get_or_insert_with(|| Rest::of(&record.by)).take(record);
        true
    }

    /// Puts the counts of the minutes that are over at `tick` in `over`.
    fn ended(&mut self, tick: Duration, over: &mut Vec<Record>) {
        self.clients.retain(|_, minute| {
            let goes_on = minute.ends > tick;
            if !goes_on {
                over.extend(minute.rest.take().map(Rest::record));
            }
            goes_on
        });
    }

    /// The counts that wait, as records of now.
    fn waiting(&self) -> impl Iterator<Item = Record> {
        let rests = self.clients.values().filter_map(|minute| minute.rest.as_ref());
        rests.chain(&self.full).cloned().map(Rest::record)
    }
}

impl Log {
    /// Adds `record`, of what changed nothing and that nobody was asked
    /// about, or counts it where its client has too many of those.
    ///
    /// # Errors
    ///
    /// As [`write`](Log::write).
    pub fn write_quiet(&mut self, record: Record, now: Now) -> io::Result<()> {
        let mut over = Vec::new();
        let counted = self.quiet.counts(&record, now.tick, &mut over);
        self.add(&over)?;
        if counted {
            self.counted.take(&record);
            return Ok(());
        }
        let length = self.length_of(record.at);
        let gave = kind_given(&record).is_some();
        if length < if gave { QUIET_DAY_MOST } else { REFUSED_DAY_MOST } {
            return self.write(record);
        }
        self.counted.take(&record);
        self.quiet.full.get_or_insert_with(|| Rest::of(&By::Service)).take(&record);
        if length < QUIET_DAY_MOST { Ok(()) } else { self.says_full(record.at, false) }
    }

    /// Whether what happens can be written down at `now`. After a write that
    /// failed this tries again.
    pub fn takes(&mut self, now: Now) -> bool {
        if self.length_of(now.wall) >= DAY_MOST {
            // That it is full is worth a line, and nothing goes on without.
            let _ = self.says_full(now.wall, true);
            return false;
        }
        self.catch_up().is_ok()
    }

    /// When a count is to be written next.
    pub fn next_tick(&self) -> Option<Duration> {
        let minutes = self.quiet.clients.values().filter(|minute| minute.rest.is_some());
        minutes.map(|minute| minute.ends).min()
    }

    /// Writes the counts of the minutes that are over, and that of a day that
    /// is.
    ///
    /// # Errors
    ///
    /// As [`write`](Log::write).
    pub fn tick(&mut self, now: Now) -> io::Result<()> {
        let mut over = Vec::new();
        self.quiet.ended(now.tick, &mut over);
        let is_over = |rest: &mut Rest| day_of(rest.at) != day_of(now.wall);
        over.extend(self.quiet.full.take_if(is_over).map(Rest::record));
        self.add(&over)
    }

    /// Writes every count that waits, before somebody reads the log or the
    /// service ends.
    ///
    /// # Errors
    ///
    /// As [`write`](Log::write).
    pub fn settle(&mut self) -> io::Result<()> {
        let minutes = self.quiet.clients.values_mut();
        let counts = minutes.filter_map(|minute| minute.rest.take()).map(Rest::record);
        let counts: Vec<Record> = counts.collect();
        self.add(&counts)?;
        let full = self.quiet.full.take().map(Rest::record);
        self.add(full.as_slice())
    }

    /// Counts what waits, which the files do not have yet, for a page that
    /// has just read them.
    pub(super) fn count_waiting(&mut self) {
        self.quiet.waiting().for_each(|record| self.counted.take(&record));
    }

    /// Writes `counts`, whose calls were counted as they came. Once the file
    /// of the day is full, those of one client go into the count of all.
    fn add(&mut self, counts: &[Record]) -> io::Result<()> {
        if counts.is_empty() {
            return Ok(());
        }
        for record in counts {
            if record.by != By::Service && self.length_of(record.at) >= QUIET_DAY_MOST {
                self.quiet.full.get_or_insert_with(|| Rest::of(&By::Service)).take(record);
            } else {
                self.queue(record)?;
            }
        }
        self.catch_up()
    }

    /// Says once a day, at `at`, that its file is full: for what changes
    /// nothing, or for what does too.
    fn says_full(&mut self, at: u64, changes: bool) -> io::Result<()> {
        let day = day_of(at);
        let is_said = |(said, all): &(String, bool)| *said == day && (*all || !changes);
        if self.quiet.said.as_ref().is_some_and(is_said) {
            return Ok(());
        }
        self.quiet.said = Some((day, changes));
        self.write(Record { at, by: By::Service, app: None, what: What::Full { changes } })
    }

    /// How long the file of the day of `at` is.
    fn length_of(&self, at: u64) -> u64 {
        let day = day_of(at);
        match &self.today {
            Some(today) if today.day == day => today.length,
            // One that cannot be looked at cannot be written either, which
            // the write says.
            _ => self.folder.open_at(file_of(&day), false).map_or(0, |file| {
                std::fs::File::from(file).metadata().map_or(0, |metadata| metadata.len())
            }),
        }
    }
}
