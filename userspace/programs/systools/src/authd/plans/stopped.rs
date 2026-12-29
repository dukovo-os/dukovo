// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The administrator's work that an AI client of the person's began, once the
//! person stops every client (ADR 1271).
//!
//! The window server says so. What was only asked for is refused, with its
//! prompt. A job waits before its next part: the one that it is at is done to
//! its end, since half a command is worse than one. authd tells the window
//! server how many wait, which asks the person whether they go on or end.
//! Where no window server is left to ask in that session, they end.
//!
//! The job hears of it on its connection to authd, a byte at a time
//! ([`Word`]). The log has a line for each word that a job is told.

use std::io::{ErrorKind, Read, Write as _};
use std::os::unix::net::UnixStream;
use std::time::Instant;

use accounts::request::{Answer, ClientsWork, WorkWaits};
use accounts::shown;

use super::super::{Authd, Peer};
use super::{Plans, called, canceled, lease};

/// Why a job of a client's did no more, for the person and the client.
pub(super) const WHY: &str = "every AI client was stopped";

/// What authd tells a job.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
enum Word {
    Wait = b'w',
    GoOn = b'g',
    End = b'e',
}

/// Whether the next part of a job is to be done, by what authd said on
/// `link`: one that is to wait comes back once it goes on or ends. A job that
/// waits ends with authd, as nobody can let it go on then.
pub(super) fn goes_on(link: &mut UnixStream) -> bool {
    let mut waits = false;
    loop {
        if link.set_nonblocking(!waits).is_err() {
            return false;
        }
        let mut word = [0];
        match link.read(&mut word) {
            Ok(1) if word[0] == Word::Wait as u8 => waits = true,
            Ok(1) if word[0] == Word::GoOn as u8 => waits = false,
            Ok(1) => return false,
            Err(err) if err.kind() == ErrorKind::Interrupted => {}
            // Nothing was said, or authd is gone.
            Ok(_) | Err(_) => return !waits,
        }
    }
}

impl Plans {
    /// Has each job that a client began in the screen session `screen` hear
    /// `work`, and gives how many wait then.
    fn hears(&mut self, screen: u64, work: ClientsWork) -> usize {
        let running = self.jobs.iter_mut().filter(|job| job.came.is_none());
        let mut waiting = 0;
        for job in running.filter(|job| job.client_in == Some(screen)) {
            let waits = work == ClientsWork::Waits;
            waiting += usize::from(waits);
            let word = match work {
                ClientsWork::Waits => Word::Wait,
                ClientsWork::GoesOn => Word::GoOn,
                ClientsWork::Ends => Word::End,
            };
            // One that waits does not have to be told again, and one that
            // does not wait has nothing to go on with.
            if job.waits == waits && work != ClientsWork::Ends {
                continue;
            }
            job.waits = waits;
            audit!(
                "{} that an AI client of {}'s began, process {}, is told: {word:?}",
                called(job.plan.kind()),
                shown(&job.person),
                job.process
            );
            // A job that just ended hears nothing, and its end is noted.
            let _ = (&job.link).write_all(&[word as u8]);
        }
        waiting
    }
}

impl Authd {
    /// `clients-work`: the window server `peer` says what becomes of what the
    /// AI clients of its session began.
    pub(in super::super) fn clients_work(
        &mut self,
        work: ClientsWork,
        peer: Peer,
        now: Instant,
    ) -> Answer {
        let its = |c: &&super::super::Client| !c.done && c.peer.process == peer.process;
        let Some(screen) = self.clients.iter().filter(its).find_map(|server| server.presses) else {
            let why = "only the window server says that the AI clients are stopped";
            return Answer::Refused(why.into());
        };
        let asks = |c: &super::super::Client| {
            c.plan.as_ref().is_some_and(|plan| plan.by_client && plan.screen == Some(screen))
        };
        if work != ClientsWork::GoesOn {
            for client in self.clients.iter_mut().filter(|client| asks(client)) {
                match &mut client.asked {
                    // The prompt closes with its time, which is over.
                    Some(asked) => asked.until = now,
                    None => client.answer(&canceled(), now, now),
                }
            }
        }
        let waiting = self.plans.hears(screen, work);
        self.says_what_waits(screen, waiting, now);
        Answer::Done(String::new())
    }

    /// Tells the window server of `screen` that `waiting` jobs of clients wait
    /// for the person's word.
    pub(super) fn says_what_waits(&mut self, screen: u64, waiting: usize, now: Instant) {
        let server = self.clients.iter_mut().find(|c| c.presses == Some(screen) && !c.done);
        if let Some(server) = server {
            server.tell(WorkWaits(waiting).encode().as_bytes(), now);
        }
    }

    /// Ends the jobs that wait in a screen session where no window server can
    /// ask the person any more.
    pub(in super::super) fn end_unasked_work(&mut self) {
        let waiting = self.plans.jobs.iter().filter(|job| job.waits && job.came.is_none());
        let screens: Vec<u64> = waiting.filter_map(|job| job.client_in).collect();
        for screen in screens {
            if lease::server_of(&self.clients, screen).is_none() {
                self.plans.hears(screen, ClientsWork::Ends);
            }
        }
    }
}

#[cfg(test)]
mod tests;
