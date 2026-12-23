// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A relay read step by step, by a program that sends the inputs itself: it
//! sends one, waits until the frames that answer it have ended, and sends the
//! next, so that the pairing (`pairing.rs`) finds each input between two
//! silences.

use std::time::Duration;

use sysapi::time::monotonic_ns;

use crate::pairing::{LATE, SILENCE, drew, since};
use crate::{Passed, Relay};

/// How far past the silence a step waits, so that the next input is not left
/// out for a commit at its edge.
const MARGIN: Duration = Duration::from_millis(50);

/// How long a step waits for frames to end, as those of a thing that never
/// stops moving do not.
const NEVER_QUIET: Duration = Duration::from_secs(10);

/// Between two looks at what passed.
const LOOK_AGAIN: Duration = Duration::from_millis(10);

/// A relay, and what has passed it since it was last forgotten.
#[derive(Debug)]
pub struct Watch {
    relay: Relay,
    passed: Vec<Passed>,
}

impl Watch {
    /// Watches what passes `relay`.
    pub fn new(relay: Relay) -> Watch {
        Watch { relay, passed: Vec::new() }
    }

    /// What passed since it was last forgotten, oldest first.
    pub fn passed(&mut self) -> &[Passed] {
        let had = self.passed.len();
        self.passed.extend(self.relay.take());
        if self.passed.len() > had {
            // Each direction has a thread that writes down what it read, and
            // one may be late to.
            self.passed.sort_by_key(|passed| passed.at_ns);
        }
        &self.passed
    }

    /// Forgets what passed until now.
    pub fn forget(&mut self) {
        self.relay.take();
        self.passed.clear();
    }

    /// Waits until no frame has come for as long as the pairing asks before
    /// an input.
    pub fn settle(&mut self) {
        self.wait_quiet(monotonic_ns(), SILENCE + MARGIN);
    }

    /// Waits until the frames that answer an input sent after `sent_ns`, on
    /// CLOCK_MONOTONIC, have ended, or until one would be too late.
    pub fn settle_after(&mut self, sent_ns: u64) {
        self.wait_quiet(sent_ns, LATE);
    }

    /// Waits until the last frame after `from_ns` is [`SILENCE`] ago, or
    /// `none` has gone by without one.
    fn wait_quiet(&mut self, from_ns: u64, none: Duration) {
        loop {
            std::thread::sleep(LOOK_AGAIN);
            let last = last_frame(self.passed(), u64::MAX).filter(|&last| last >= from_ns);
            let now = monotonic_ns();
            let quiet = match last {
                Some(last) => since(last, now) >= SILENCE + MARGIN,
                None => since(from_ns, now) >= none,
            };
            if quiet || since(from_ns, now) >= NEVER_QUIET {
                return;
            }
        }
    }

    /// Waits until every app that came has gone, for at most `limit`, and
    /// forgets what they sent.
    pub fn wait_gone(&mut self, limit: Duration) {
        self.relay.wait_gone(limit);
        self.forget();
    }
}

/// When the last commit with pixels up to `until_ns` came.
pub fn last_frame(passed: &[Passed], until_ns: u64) -> Option<u64> {
    let frame = |passed: &&Passed| passed.at_ns <= until_ns && drew(passed.what);
    passed.iter().rev().find(frame).map(|frame| frame.at_ns)
}

/// The times between each commit with pixels and the one before it.
pub fn beats(passed: &[Passed]) -> Vec<Duration> {
    let frames: Vec<u64> =
        passed.iter().filter(|passed| drew(passed.what)).map(|frame| frame.at_ns).collect();
    frames.windows(2).map(|pair| since(pair[0], pair[1])).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::What;

    fn frame(at_ns: u64, pixels: bool) -> Passed {
        Passed { at_ns, app: 1, what: What::Commit { surface: 1, pixels, acked: None } }
    }

    #[test]
    fn the_last_frame_and_the_beats_are_of_commits_with_pixels() {
        let passed = [frame(10, true), frame(20, false), frame(40, true), frame(45, false)];
        assert_eq!(last_frame(&passed, u64::MAX), Some(40));
        assert_eq!(last_frame(&passed, 39), Some(10));
        assert_eq!(last_frame(&passed, 9), None);
        assert_eq!(beats(&passed), [Duration::from_nanos(30)]);
        assert_eq!(beats(&passed[..1]), []);
    }
}
