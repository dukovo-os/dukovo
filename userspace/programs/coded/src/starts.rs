// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How often a parser may be started: a text that ends every parser that
//! reads it must not keep the computer busy.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// For how long a start counts.
const WHILE: Duration = Duration::from_mins(1);

/// How many parsers one process has started in that time. One more than an
/// app needs that opens three texts of the worst kind.
const OF_A_PROCESS: usize = 4;

/// How many all of one person's have, whose number they can otherwise make
/// as large as they like.
const OF_A_PERSON: usize = 60;

/// The starts of the last minute.
#[derive(Debug, Default)]
pub(crate) struct Starts(VecDeque<Start>);

#[derive(Debug)]
struct Start {
    at: Instant,
    person: u32,
    process: u64,
}

impl Starts {
    /// Counts a start, or says that there were enough.
    pub(crate) fn may_start(&mut self, person: u32, process: u64, now: Instant) -> bool {
        while self.0.front().is_some_and(|start| now.duration_since(start.at) >= WHILE) {
            self.0.pop_front();
        }
        let of_person = self.0.iter().filter(|start| start.person == person);
        let of_process = of_person.clone().filter(|start| start.process == process);
        let may = of_process.count() < OF_A_PROCESS && of_person.count() < OF_A_PERSON;
        if may {
            self.0.push_back(Start { at: now, person, process });
        }
        may
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_process_and_a_person_start_so_many_in_a_minute() {
        let (mut starts, now) = (Starts::default(), Instant::now());
        for _ in 0..OF_A_PROCESS {
            assert!(starts.may_start(1000, 7, now));
        }
        assert!(!starts.may_start(1000, 7, now));
        for process in 0..(OF_A_PERSON - OF_A_PROCESS) as u64 {
            assert!(starts.may_start(1000, 100 + process, now));
        }
        assert!(!starts.may_start(1000, 8, now));
        assert!(starts.may_start(1001, 9, now), "another person's are their own");
        assert!(starts.may_start(1000, 7, now + WHILE));
        assert_eq!(starts.0.len(), 1);
    }
}
