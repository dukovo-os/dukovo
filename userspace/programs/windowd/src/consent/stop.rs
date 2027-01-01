// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Stop: the person ends everything that AI clients do for them, at once and
//! until they say otherwise (ADR 1271).
//!
//! Super+Shift+Escape and the list of what the clients do lead to
//! [`Shell::stop_clients`]. It asks nobody: windowd tells actionsd, which ends
//! the calls, takes back what may be done and answers every card with a no.
//! actionsd hears of the Stop before any of those answers, or a client would
//! be told that the person declined the one thing that it asked for.
//! [`ACTING_FOR_THE_PERSON`] is the one list of what ends so. What becomes of
//! the work that is done by then, the person is asked after that
//! ([`super::after`]).
//!
//! actionsd keeps on the disk whether the clients are stopped, so it lasts
//! over a restart of either program. What the person did here is newer than
//! what actionsd read there: each time has a number, and what actionsd says
//! counts only once it has heard of the last one. Until it says so, a Stop has
//! an actionsd started whenever none runs, so that it is written down.

use smithay::reexports::wayland_server::backend::protocol::Argument;
use window_protocols::consent::{Answer, object};

use super::{Consents, STOPPED};
use crate::shell::Shell;

/// All that goes on in windowd for an AI client, each by what ends it. What a
/// client can have go on without a call that waits for it joins the list.
const ACTING_FOR_THE_PERSON: [fn(&mut Shell); 4] =
    [Shell::take_back_acts, Shell::refuse_cards, Shell::give_no_picture, Shell::ask_after_stop];

/// Whether the clients are stopped, and what the person did about it.
#[derive(Clone, Copy, Debug, Default)]
pub struct Stopped {
    now: bool,
    /// How many times they stopped them or let them go on, since windowd
    /// runs.
    times: u32,
    /// Whether an actionsd said that it has the last one, which it writes down
    /// before.
    kept: bool,
}

impl Consents {
    /// Whether the person stopped every client.
    pub fn is_stopped(&self) -> bool {
        self.stopped.now
    }

    /// Whether actionsd is to be started to write down what the person did.
    pub fn is_to_hear_of_stop(&self) -> bool {
        self.stopped.times > 0 && !self.stopped.kept
    }

    /// The person stops the clients, or lets them go on.
    fn person_stops(&mut self, stops: bool) {
        self.stopped = Stopped { now: stops, times: self.stopped.times + 1, kept: false };
    }

    fn say_stopped(&self) {
        let Stopped { now, times, .. } = self.stopped;
        self.tell(object::STOPPED, [Argument::Uint(times), Argument::Uint(now.into())]);
    }

    /// Tells an actionsd that has just come what the person did, if they did
    /// anything.
    pub(super) fn say_stopped_anew(&self) {
        if self.stopped.times > 0 {
            self.say_stopped();
        }
    }
}

impl Shell {
    /// Ends all that AI clients do, and takes nothing more from them until
    /// [`Shell::let_clients_go_on`]. It is safe to do twice.
    pub fn stop_clients(&mut self) {
        self.consents.person_stops(true);
        self.consents.say_stopped();
        self.end_for_clients();
        self.reader.did(STOPPED);
        self.changed.windows = true;
    }

    /// The person lets the clients go on.
    pub fn let_clients_go_on(&mut self) {
        if self.consents.is_stopped() {
            self.consents.person_stops(false);
            self.consents.say_stopped();
            self.go_on_after_stop();
            self.changed.windows = true;
        }
    }

    /// actionsd says whether the clients are `stopped`, having `heard` the
    /// person that many times.
    pub(super) fn heard_stopped(&mut self, heard: u32, stopped: bool) {
        if heard != self.consents.stopped.times {
            return;
        }
        self.consents.stopped.kept = true;
        if stopped == self.consents.is_stopped() {
            return;
        }
        self.consents.stopped.now = stopped;
        if stopped {
            self.end_for_clients();
        } else {
            self.go_on_after_stop();
        }
        self.changed.windows = true;
    }

    /// Ends what is on [`ACTING_FOR_THE_PERSON`].
    fn end_for_clients(&mut self) {
        for ends in ACTING_FOR_THE_PERSON {
            ends(self);
        }
    }

    /// Nothing that the person said yes to is done any more, and no card
    /// shows before others as it follows a yes.
    fn take_back_acts(&mut self) {
        self.consents.for_clients.empty();
        self.consents.allowed = None;
    }

    /// No client gets the picture that the person marks, or looks at, for it.
    fn give_no_picture(&mut self) {
        self.consents.pictures.empty();
    }

    /// Answers every card of a client's with a no, and takes it away.
    fn refuse_cards(&mut self) {
        let asked = std::mem::take(&mut self.consents.asked);
        for asked in &asked {
            self.consents.say_answered(&asked.object, Answer::Refused, 0);
        }
        self.withdraw(asked);
    }
}
