// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Stop: the person ends everything that clients do, and nothing is taken
//! of any until they let clients go on.
//!
//! It is on the disk before anything else is done, so that a service that
//! ends halfway through is one that starts stopped. A state that cannot be
//! read counts as stopped, since the person can always let clients go on
//! and cannot take back what one did meanwhile. Letting them go on needs the
//! person: at the desktop, whose window server says so, or typing
//! `actions stop off`. Anyone may stop, which only makes less possible.
//!
//! When clients are refused as stopped and the person did not stop them,
//! look in the service's log for a `stopped.json` that did not read.

use actions::manage::Reply;
use serde::{Deserialize, Serialize};

use super::{Broker, Conn, Stage, note};
use crate::log::{By, What};
use crate::now::Now;
use crate::state::Does;
use crate::store::{Store, Version};
use crate::told::Told;

/// The store's file.
const FILE: &str = "stopped.json";

/// The form of the file.
const VERSION: u32 = 1;

/// What the store has.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Stored {
    version: Version<VERSION>,
    stopped: bool,
}

/// What of the state is not where it belongs yet. Whether clients are
/// stopped is [`State::stopped`](crate::state::State::stopped).
#[derive(Debug, Default)]
pub(super) struct Stop {
    /// Whether the disk does not have it that clients are stopped.
    unsaved: bool,
    /// The number of the window server's last word about it, 0 for none.
    heard: u32,
}

/// Whether clients are stopped, as `store` has it; and, for the log, why
/// that was not read.
pub(super) fn open(store: &Store) -> (bool, Option<String>) {
    let (stored, lost) = store.read::<Stored>(FILE);
    (stored.stopped || lost.is_some(), lost)
}

fn write(store: &Store, stopped: bool) -> std::io::Result<()> {
    store.write(FILE, &Stored { version: Version, stopped })
}

impl Broker {
    /// Tells the window server what the service began with.
    pub(super) fn says_whether_stopped(&mut self) {
        let does = Does::Stopped { heard: self.stop.heard, stopped: self.state.stopped };
        self.state.does.push(does);
    }

    /// The window server says that the person stopped every client, or lets
    /// them go on, as its word `number`.
    pub(super) fn stopped_at_desktop(&mut self, number: u32, stopped: bool, now: Now) {
        self.stop.heard = number;
        // One that cannot be kept is in the system's log, and what the
        // window server is told is how it is.
        let _ = self.stops(stopped, &By::Person, now);
        self.says_whether_stopped();
    }

    /// `by` asks on `conn` whether clients are stopped, or stops them or lets
    /// them go on: whoever may do so was looked at.
    pub(super) fn stop_managed(&mut self, conn: Conn, on: Option<bool>, by: &By, now: Now) {
        if let Some(on) = on {
            if let Err(why) = self.stops(on, by, now) {
                return self.fails(conn, &why);
            }
            self.says_whether_stopped();
        }
        self.replies(conn, &[Reply::Stopped { on: self.state.stopped }]);
    }

    /// Stops every client, or lets them go on.
    ///
    /// # Errors
    ///
    /// That the disk did not take it, in words for the person. Clients that
    /// were to go on stay stopped then, and those that were stopped are, for
    /// as long as the service runs: the disk is tried again.
    fn stops(&mut self, stopped: bool, by: &By, now: Now) -> Result<(), String> {
        let kept = write(&self.store, stopped);
        let kept = kept.map_err(|error| format!("this cannot be kept on the disk: {error}"));
        if let Err(why) = &kept {
            self.state.does.push(Does::Report { why: format!("stopping every client: {why}") });
            if !stopped {
                return kept;
            }
        }
        self.stop.unsaved = kept.is_err();
        let was = std::mem::replace(&mut self.state.stopped, stopped);
        if was != stopped {
            note(&mut self.state, by.clone(), None, What::Stopped { on: stopped }, now);
        }
        if stopped {
            // Again if they were: whatever is open is one too many.
            self.calls.stop(&mut self.state, now);
            self.stop_the_rest(now);
        }
        kept
    }

    /// Ends what waits for the person and is no call.
    fn stop_the_rest(&mut self, now: Now) {
        let why = Told::StoppedByThePerson.to_string();
        self.stops_data(&why, now);
        let remotes = self.conns.iter().filter_map(|(conn, one)| match one.stage {
            Stage::Remotes(card) => Some((*conn, card)),
            _ => None,
        });
        for (conn, card) in remotes.collect::<Vec<_>>() {
            self.state.does.push(Does::Withdraw { card });
            self.fails(conn, &why);
        }
    }

    /// Tries again to keep on the disk that clients are stopped, if it did
    /// not take that.
    pub(super) fn keeps_stopped(&mut self) {
        if self.stop.unsaved && write(&self.store, self.state.stopped).is_ok() {
            self.stop.unsaved = false;
        }
    }
}
