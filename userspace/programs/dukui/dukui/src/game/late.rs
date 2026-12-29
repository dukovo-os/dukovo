// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Whether the frames of a game's loop come when they are due, which
//! [`RenderFrame::late_for`](super::RenderFrame::late_for) tells it.
//!
//! A frame is late when it shows half its time or more after it was due: the
//! screen then had the one before it for a refresh too long. One such frame
//! says nothing, since another program may have had the processor, so the
//! time of those that are late is added up, and that of those that are not is
//! taken off again.

use std::time::Duration;

/// The most a single frame adds, in nanoseconds: a computer that stood still
/// for a while is not one that is too slow for the game.
const MOST_OF_ONE: u64 = 250_000_000;

/// For how long the frames of a loop have come late, in nanoseconds.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Late(u64);

impl Late {
    /// Takes in a frame that shows `since` after the one before it and was
    /// due `beat` after it, both in nanoseconds.
    pub(super) fn frame(&mut self, since: u64, beat: u64) {
        self.0 = if since > beat.saturating_add(beat / 2) {
            self.0.saturating_add(since.min(MOST_OF_ONE))
        } else {
            self.0.saturating_sub(since)
        };
    }

    /// For how long they have.
    pub(super) fn time(self) -> Duration {
        Duration::from_nanos(self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BEAT: u64 = 16_666_667;

    /// Whether three seconds are late after `frames`, each so many beats
    /// after the last, over and over for ten.
    fn is_late(frames: &[u64]) -> bool {
        let mut late = Late::default();
        let mut time = 0;
        for beats in frames.iter().cycle() {
            late.frame(beats * BEAT, BEAT);
            time += beats * BEAT;
            if time > 10_000_000_000 {
                break;
            }
        }
        late.time() >= Duration::from_secs(3)
    }

    #[test]
    fn frames_are_late_once_most_of_the_time_goes_to_those_that_miss_a_refresh() {
        assert!(!is_late(&[1]));
        assert!(is_late(&[2]), "every frame misses one");
        assert!(is_late(&[1, 2]), "every other one does");
        assert!(!is_late(&[1, 1, 2]), "one in three does");
    }

    #[test]
    fn a_computer_that_stood_still_is_not_late_for_long_and_time_makes_it_good() {
        let mut late = Late::default();
        late.frame(20_000_000_000, BEAT);
        assert_eq!(late.time(), Duration::from_nanos(MOST_OF_ONE));
        for _ in 0..15 {
            late.frame(BEAT, BEAT);
        }
        assert_eq!(late.time(), Duration::ZERO);
    }
}
