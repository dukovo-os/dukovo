// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! When a window server that is gone is looked for, and when the looking
//! stops (ADRs 0865 and 0866).
//!
//! The desktop keeps the socket the environment names through a restart
//! of the window server, and a runner brings the app's socket to each
//! one in turn, so a game that connects to the same name again finds the
//! window server that replaced the first. It tries every [`EVERY`] and
//! stops [`WITHIN`] after the window server was lost, or after the game
//! started if none ever answered. The schedule is a plain value of times, so that the
//! tests need no clock.

use std::time::{Duration, Instant};

/// How long a window server is looked for before the game gives up.
pub const WITHIN: Duration = Duration::from_secs(30);

/// How long the game waits between two tries.
pub const EVERY: Duration = Duration::from_millis(250);

/// What is to be done at a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    /// Nothing yet.
    Wait,
    /// Connect to the socket.
    Connect,
    /// No window server answered in [`WITHIN`].
    GiveUp,
}

/// The tries made, and the end of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Search {
    /// When to connect next: not while a connection waits to be told
    /// what the window server offers.
    attempt: Option<Instant>,
    give_up: Instant,
}

impl Search {
    /// The search of a game that has no window server at `now`: the
    /// first try is [`EVERY`] later, so that a window server that is
    /// starting again has begun to listen.
    #[must_use]
    pub fn lost(now: Instant) -> Search {
        Search { attempt: Some(now + EVERY), give_up: now + WITHIN }
    }

    /// The search of a game whose connection waits at `now` for the
    /// window server to say what it offers.
    #[must_use]
    pub fn waiting(now: Instant) -> Search {
        Search { attempt: None, give_up: now + WITHIN }
    }

    /// What is to be done at `now`.
    #[must_use]
    pub fn at(&self, now: Instant) -> Next {
        if now >= self.give_up {
            Next::GiveUp
        } else if self.attempt.is_some_and(|attempt| now >= attempt) {
            Next::Connect
        } else {
            Next::Wait
        }
    }

    /// The next time something is to be done.
    #[must_use]
    pub fn due(&self) -> Instant {
        self.attempt.map_or(self.give_up, |attempt| attempt.min(self.give_up))
    }

    /// The try at `now` found no window server: another is due after
    /// [`EVERY`].
    pub fn refused(&mut self, now: Instant) {
        self.attempt = Some(now + EVERY);
    }

    /// The try connected: no more are made, but the search still ends
    /// when the window server does not say what it offers in time.
    pub fn connected(&mut self) {
        self.attempt = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_server_that_is_gone_is_tried_for_after_a_quarter_of_a_second() {
        let start = Instant::now();
        let search = Search::lost(start);
        assert_eq!(search.at(start), Next::Wait);
        assert_eq!(search.at(start + EVERY - Duration::from_millis(1)), Next::Wait);
        assert_eq!(search.at(start + EVERY), Next::Connect);
        assert_eq!(search.due(), start + EVERY);
    }

    #[test]
    fn each_refusal_puts_the_next_try_a_quarter_of_a_second_on() {
        let start = Instant::now();
        let mut search = Search::lost(start);
        let mut now = start;
        let mut tries = 0;
        while search.at(now) != Next::GiveUp {
            if search.at(now) == Next::Connect {
                tries += 1;
                search.refused(now);
            }
            now = search.due();
        }
        // One try every 250 milliseconds, the last at 29.75 seconds: at
        // 30 the search is over.
        assert_eq!(now, start + WITHIN);
        assert_eq!(tries, 119);
    }

    #[test]
    fn a_connection_that_never_says_what_the_window_server_offers_is_given_up() {
        let start = Instant::now();
        let mut search = Search::lost(start);
        search.connected();
        assert_eq!(search.at(start + Duration::from_secs(29)), Next::Wait);
        assert_eq!(search.due(), start + WITHIN);
        assert_eq!(search.at(start + WITHIN), Next::GiveUp);
    }

    #[test]
    fn a_game_that_started_waits_as_long_for_the_first_answer() {
        let start = Instant::now();
        let search = Search::waiting(start);
        assert_eq!(search.at(start + Duration::from_secs(1)), Next::Wait);
        assert_eq!(search.at(start + WITHIN), Next::GiveUp);
    }

    #[test]
    fn the_end_comes_before_a_try_that_falls_after_it() {
        let start = Instant::now();
        let mut search = Search::lost(start);
        search.refused(start + WITHIN - Duration::from_millis(100));
        assert_eq!(search.due(), start + WITHIN);
        assert_eq!(search.at(start + WITHIN), Next::GiveUp);
    }
}
