// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How far a job is, and in about how long it ends.

use std::collections::VecDeque;
use std::time::Duration;

use file_work::said::Progress;

/// What making a file costs beside its bytes, as bytes: a thousand small
/// files take longer than one file of their size.
const FILE_COST: u64 = 64 << 10;
/// How often a job says how far it is, at most.
const EVERY: Duration = Duration::from_millis(100);
/// How far back the speed is measured: long enough to be steady, short
/// enough to notice that the large file came to its end.
const LOOK_BACK: Duration = Duration::from_secs(10);
/// How long a job runs before it says when it ends.
const AT_LEAST: Duration = Duration::from_secs(2);

/// Counts what a job has done.
#[derive(Debug, Default)]
pub struct Pace {
    /// How many files and folders there are, and bytes in them.
    pub of: u64,
    /// See [`Pace::of`].
    pub bytes_of: u64,
    /// How many are done.
    pub done: u64,
    /// How many bytes are.
    pub bytes: u64,
    now: Option<String>,
    said: Option<Duration>,
    /// Moments, with the work that was done by then.
    marks: VecDeque<(Duration, u64)>,
}

impl Pace {
    /// Takes that the job is at the file `path`.
    pub fn at(&mut self, path: &str) {
        self.now = Some(path.to_owned());
    }

    fn work(&self) -> u64 {
        self.bytes.saturating_add(self.done.saturating_mul(FILE_COST))
    }

    /// What to say at the moment `now`, if it is time to say something.
    pub fn due(&mut self, now: Duration) -> Option<Progress> {
        if self.said.is_some_and(|said| now < said + EVERY) {
            return None;
        }
        self.said = Some(now);
        self.marks.push_back((now, self.work()));
        while self.marks.get(1).is_some_and(|&(then, _)| then + LOOK_BACK <= now) {
            self.marks.pop_front();
        }
        Some(self.progress())
    }

    /// Takes that the job goes on after it held still, which says nothing
    /// of its speed.
    pub fn rested(&mut self) {
        self.marks.clear();
        self.said = None;
    }

    /// How far the job is.
    #[must_use]
    pub fn progress(&self) -> Progress {
        // More can turn up on the way than was counted before.
        let (of, bytes_of) = (self.of.max(self.done), self.bytes_of.max(self.bytes));
        let all = bytes_of.saturating_add(of.saturating_mul(FILE_COST));
        let left_s = match (self.marks.front(), self.marks.back()) {
            (Some(&(first, before)), Some(&(last, after)))
                if last - first >= AT_LEAST && after > before =>
            {
                let took = (last - first).as_millis();
                let left = u128::from(all.saturating_sub(after));
                Some((left * took / u128::from(after - before)).div_ceil(1000) as u64)
            }
            _ => None,
        };
        let now = self.now.clone();
        Progress { done: self.done, of, bytes: self.bytes, bytes_of, now, left_s }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{EVERY, Pace};

    #[test]
    fn a_job_says_when_it_ends_by_how_fast_it_was_lately() {
        let mib = 1 << 20;
        let mut pace = Pace { of: 1, bytes_of: 100 * mib, ..Pace::default() };
        let second = |s| Duration::from_secs(s);
        assert_eq!(pace.due(second(0)).unwrap().left_s, None);
        pace.bytes = mib;
        assert!(pace.due(EVERY / 2).is_none(), "too soon");
        assert_eq!(pace.due(second(1)).unwrap().left_s, None, "too early to tell");
        for s in 2..=20 {
            pace.bytes = s * mib;
            pace.due(second(s));
        }
        assert_eq!(pace.progress().left_s, Some(81));
        // Ten times as fast from here: in ten seconds only that counts.
        for s in 21..=26 {
            pace.bytes = (20 + 10 * (s - 20)) * mib;
            pace.due(second(s));
        }
        let left = pace.progress().left_s.unwrap();
        assert!((2..=6).contains(&left), "{left}");
        pace.rested();
        assert_eq!(pace.progress().left_s, None);
    }

    #[test]
    fn many_small_files_count_as_work_and_more_than_was_counted_is_no_fault() {
        let mut pace = Pace { of: 100, ..Pace::default() };
        pace.due(Duration::ZERO);
        pace.done = 50;
        pace.due(Duration::from_secs(5));
        assert_eq!(pace.progress().left_s, Some(5));
        pace.done = 120;
        assert_eq!(pace.progress().of, 120);
    }
}
