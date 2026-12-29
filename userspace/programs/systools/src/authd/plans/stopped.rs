// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The administrator's work that an AI client of the person's began, once the
//! person stops every client (ADR 1271).
//!
//! The window server says so. What was only asked for is refused, with its
//! prompt, and so is what is asked for until the clients go on. A job waits
//! before its next part: the one that it is at is done to its end, since half
//! a command is worse than one. authd tells the window server how many wait,
//! which asks the person whether they go on or end. Where no window server is
//! left to ask in that session, they end. An authd that starts anew knows
//! none of the jobs that run, so nobody could stop them: a client's job ends
//! with the authd that began it, before its next part.
//!
//! The job hears of it on its connection to authd, a byte at a time
//! ([`Word`]). The log has a line for each word that a job is told.

use std::io::{ErrorKind, Read, Write as _};
use std::os::unix::net::UnixStream;
use std::time::Instant;

use accounts::request::{Answer, ClientsWork, WorkWaits};
use accounts::shown;

use super::super::{Authd, Client, Peer};
use super::{Plans, called, canceled, lease};

/// Why a job of a client's did no more, for the person and the client.
pub(super) const WHY: &str = "every AI client was stopped";

/// Why a job of a client's did no more after the authd that began it was gone.
const UNSTOPPABLE: &str = "authd started anew, and could not have stopped it";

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
/// waits ends with authd, as nobody can let it go on then, and so does one
/// that an AI client began (`by_client`), as nobody can stop it then.
pub(super) fn goes_on(link: &mut UnixStream, by_client: bool) -> bool {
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
            // Nothing was said.
            Err(err) if err.kind() == ErrorKind::WouldBlock => return true,
            // authd is gone.
            Ok(_) | Err(_) => {
                if by_client {
                    eprintln!("authd: work that an AI client began does no more: {UNSTOPPABLE}");
                }
                return !waits && !by_client;
            }
        }
    }
}

/// Notes among `clients` that the window server `process` said `work`: the
/// screen session that it answers for. None for any other program.
fn says(clients: &mut [Client], process: u64, work: ClientsWork) -> Option<u64> {
    let mut its = clients.iter_mut().filter(|c| !c.done && c.peer.process == process);
    let (server, screen) = its.find_map(|c| c.presses.map(|screen| (c, screen)))?;
    server.clients_stopped = work != ClientsWork::GoesOn;
    Some(screen)
}

/// Whether the AI clients of the screen session `screen` are stopped, as its
/// window server among `clients` last said.
pub(super) fn are_stopped(clients: &[Client], screen: u64) -> bool {
    clients.iter().any(|c| c.presses == Some(screen) && !c.done && c.clients_stopped)
}

impl Plans {
    /// How many jobs that a client began in the screen session `screen` wait.
    pub(super) fn waiting(&self, screen: u64) -> usize {
        let running = self.jobs.iter().filter(|job| job.came.is_none());
        running.filter(|job| job.client_in == Some(screen) && job.waits).count()
    }

    /// Has each job that a client began in the screen session `screen` hear
    /// `work`, and gives how many wait then.
    fn hears(&mut self, screen: u64, work: ClientsWork) -> usize {
        let running = self.jobs.iter_mut().filter(|job| job.came.is_none());
        for job in running.filter(|job| job.client_in == Some(screen)) {
            let waits = work == ClientsWork::Waits;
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
        self.waiting(screen)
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
        let Some(screen) = says(&mut self.clients, peer.process, work) else {
            let why = "only the window server says that the AI clients are stopped";
            return Answer::Refused(why.into());
        };
        let asks = |c: &Client| {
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
