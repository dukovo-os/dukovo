// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What each client did last and how much today, for the page of Settings
//! about AI assistants.
//!
//! The log is read for it once, a part at a time, when a page first asks
//! ([`Log::counts`]), and each record is counted as it is written from then
//! on, also one that is counted in place of being written. Records from before
//! the log had a client's key count for nobody. A count that is too low after
//! the service started anew says that a file of the log does not read, or that
//! the day's was full.

use std::collections::{BTreeMap, VecDeque};

use super::{Answered, By, Chain, End, Filter, InApp, Log, Reading, Record, What};

/// How many of its last actions are known of each client.
const LAST_MOST: usize = 8;

/// How many clients it knows. Past that the one goes that did anything longest
/// ago: programs that end with their process are new clients each time. Those
/// go first of whose last actions none ran, or a program that calls what it may
/// not, as one new process after the other, would have the rest forgotten.
const CLIENTS_MOST: usize = 1000;

/// What the clients did.
#[derive(Debug, Default)]
pub struct Tally {
    clients: BTreeMap<String, Of>,
}

/// What one of them did.
#[derive(Debug, Default)]
struct Of {
    /// The day of the person's time zone that is counted.
    day: String,
    /// How many of its actions ran that day.
    ran: u32,
    /// The last of them last.
    last: VecDeque<Did>,
}

/// An action of a client's, whether or not it ran.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Did {
    /// When, in seconds since 1970.
    pub at: u64,
    /// The app it was in.
    pub app: InApp,
    /// Its ID.
    pub action: String,
    /// The person's answer, if they were asked.
    pub answer: Option<Answered>,
    /// Whether it ran.
    pub ran: bool,
}

/// How far the log is counted.
#[derive(Debug, Default)]
pub(super) enum Counted {
    /// No page asked yet.
    #[default]
    Not,
    /// Some of it was read.
    Partly(Box<Reading>, Tally),
    /// All of it.
    All(Tally),
}

impl Counted {
    /// Counts `record`, which is written now. While the log is read it comes
    /// from there, as its file is read to the end.
    pub(super) fn take(&mut self, record: &Record) {
        if let Counted::All(tally) = self {
            tally.take(record);
        }
    }
}

impl Log {
    /// What the clients did, once all of the log is read. Each call reads a
    /// part, and says nothing until then.
    ///
    /// # Errors
    ///
    /// What the file system says of a file, which is passed over: the next
    /// call goes on with what is left.
    pub fn counts(&mut self) -> std::io::Result<Option<&Tally>> {
        if let Counted::Not = self.counted {
            // Where there are no files to read it is counted from now on.
            let reading = self.read(Filter::default());
            self.counted = Counted::All(Tally::default());
            self.counted = Counted::Partly(Box::new(reading?), Tally::default());
        }
        if let Counted::Partly(reading, tally) = &mut self.counted {
            reading.more()?.iter().flatten().for_each(|record| tally.take(record));
            // At once, so that no record is written in between.
            if reading.is_over() {
                self.counted = Counted::All(std::mem::take(tally));
                self.count_waiting();
            }
        }
        Ok(match &self.counted {
            Counted::All(tally) => Some(tally),
            Counted::Not | Counted::Partly(..) => None,
        })
    }
}

impl Tally {
    /// How many actions the client with this `key` ran on the day of `now`,
    /// in seconds since 1970.
    pub fn ran_on(&self, key: &str, now: u64) -> u32 {
        self.clients.get(key).filter(|of| of.day == day(now)).map_or(0, |of| of.ran)
    }

    /// What it did last, the last first.
    pub fn last(&self, key: &str) -> impl Iterator<Item = &Did> {
        self.clients.get(key).into_iter().flat_map(|of| of.last.iter().rev())
    }

    fn take(&mut self, record: &Record) {
        let By::Client { key, .. } = &record.by else { return };
        if key.is_empty() {
            return;
        }
        // Of calls that were only counted it is not known what they were.
        if let What::More { ran, .. } = record.what {
            return self.of(key).ran(record.at, ran);
        }
        let Some(did) = did(record) else { return };
        let of = self.of(key);
        if did.ran {
            of.ran(did.at, 1);
        }
        if of.last.len() >= LAST_MOST {
            of.last.pop_front();
        }
        of.last.push_back(did);
    }

    /// What it has of the client with this `key`, which may be new.
    fn of(&mut self, key: &str) -> &mut Of {
        if !self.clients.contains_key(key) && self.clients.len() >= CLIENTS_MOST {
            let last =
                |of: &Of| (of.last.iter().any(|did| did.ran), of.last.back().map(|did| did.at));
            let oldest = self.clients.iter().min_by_key(|(_, of)| last(of));
            if let Some(oldest) = oldest.map(|(key, _)| key.clone()) {
                self.clients.remove(&oldest);
            }
        }
        self.clients.entry(key.to_owned()).or_default()
    }
}

impl Of {
    /// `count` of its actions ran at `at`.
    fn ran(&mut self, at: u64, count: u32) {
        let day = day(at);
        if self.day != day {
            (self.day, self.ran) = (day, 0);
        }
        self.ran = self.ran.saturating_add(count);
    }
}

/// The action `record` tells of, if it tells of one.
pub fn did(record: &Record) -> Option<Did> {
    let app = record.app.clone()?;
    let (action, answer, ran) = match &record.what {
        What::Call { action, answer, end, .. } => {
            (action, *answer, matches!(end, End::Done { .. } | End::Gave))
        }
        What::Chain { first, action, what: Chain::NotScriptable } => {
            (action.as_ref().unwrap_or(first), Some(Answered::NotAllowed), false)
        }
        _ => return None,
    };
    Some(Did { at: record.at, app, action: action.clone(), answer, ran })
}

/// The day of the person's time zone that `at` is in; none for a time that no
/// calendar has, which then counts for no day that is.
fn day(at: u64) -> String {
    let at = i64::try_from(at).unwrap_or(i64::MAX);
    sysapi::time::format(at, "%F", false).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::samples::{key, program};

    /// What the client `client` did at `at`, which ran or not.
    fn record(client: usize, at: u64, ran: bool) -> Record {
        let why = || "The client may not use this app.".to_owned();
        let what = What::Call {
            action: "note.show".into(),
            arguments: Vec::new(),
            targets: Vec::new(),
            answer: None,
            end: if ran { End::Done { undo: None } } else { End::Not { why: why() } },
            said: super::super::Said::AtEnd,
        };
        let by = By::Client {
            name: "Terminal's client".into(),
            owner: program(1).owner,
            key: client.to_string(),
        };
        Record { at, by, app: Some(InApp { key: key("notes"), name: "Notes".into() }), what }
    }

    #[test]
    fn clients_that_ran_nothing_have_no_other_forgotten() {
        let mut tally = Tally::default();
        tally.take(&record(0, 100, true));
        for client in 1..2 * CLIENTS_MOST {
            tally.take(&record(client, 100 + client as u64, false));
        }
        assert_eq!((tally.clients.len(), tally.ran_on("0", 100)), (CLIENTS_MOST, 1));
        // Of those that ran something, the one that did longest ago goes.
        for client in 1..=CLIENTS_MOST {
            tally.take(&record(client, 9000 + client as u64, true));
        }
        assert_eq!((tally.clients.len(), tally.ran_on("0", 100)), (CLIENTS_MOST, 0));
    }
}
