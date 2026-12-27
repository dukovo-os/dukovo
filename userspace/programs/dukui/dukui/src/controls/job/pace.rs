// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! [`Pace`]: how fast work goes and how long it has left, from amounts and
//! the times they were seen at. It reads no clock of its own.

use std::collections::VecDeque;
use std::time::Duration;

/// Over about how long the speed is smoothed: a measure counts the more the
/// longer it covers.
const SMOOTHING: f64 = 3.0;

/// How much of the way the time left goes to a new estimate at each second.
const DRIFT: f64 = 0.2;

/// How many times faster than before one measure counts as at the most, for
/// files that were there already and take no time.
const LEAP: f64 = 10.0;

/// A measure that comes later than this many seconds, and this many times
/// later than the one before it did, tells of a computer that slept and not
/// of the work.
const GAP: (f64, f64) = (60.0, 20.0);

/// For how many seconds nothing is done before the work stands still.
const STILL: f64 = 5.0;

/// The longest time left that is worth a word: thirty days, in seconds.
const LONGEST: f64 = 30.0 * 86_400.0;

/// How many measures are kept, for a line of the speed over time.
const KEPT: usize = 60;

/// How fast work goes and how long it has left. Feed it what is done as it
/// goes on; the speed is smoothed, and the time left counts down without
/// jumping.
#[derive(Clone, Debug, Default)]
pub struct Pace {
    /// When it was fed last, and what was done then.
    last: Option<(Duration, u64)>,
    /// How many seconds the last measure covered.
    step: f64,
    speed: Option<f64>,
    /// For how many seconds nothing was done.
    still: f64,
    /// The seconds left as shown, and the amount they were counted to.
    left: Option<(f64, u64)>,
    /// The speed of each measure as it was, the oldest first.
    measured: VecDeque<u64>,
}

impl Pace {
    /// A pace of work that has not been measured.
    #[must_use]
    pub fn new() -> Pace {
        Pace::default()
    }

    /// The work had done `done` of `of` at `at`, a time on a clock such as
    /// the one since the app started. Where `of` is 0, how much there is to
    /// do is not known, and there is no time left. Work that went back, a
    /// clock that did, and one that leapt ahead are none of the speed: it is
    /// measured on from there.
    pub fn feed(&mut self, at: Duration, done: u64, of: u64) {
        let Some((then, before)) = self.last else {
            self.last = Some((at, done));
            return;
        };
        if at == then {
            return;
        }
        self.last = Some((at, done));
        if at < then || done < before {
            // The time left is counted anew.
            self.left = None;
            return;
        }
        let seconds = (at - then).as_secs_f64();
        let step = std::mem::replace(&mut self.step, seconds);
        let slept = seconds > GAP.0 && seconds > GAP.1 * step;
        let mut measured = (done - before) as f64 / seconds;
        if let Some(speed) = self.speed {
            if slept {
                return;
            }
            if speed >= 1.0 {
                measured = measured.min(speed * LEAP);
            }
        }
        self.measured.push_back(measured.round() as u64);
        if self.measured.len() > KEPT {
            self.measured.pop_front();
        }
        self.still = if done == before { self.still + seconds } else { 0.0 };
        let weight = seconds / (seconds + SMOOTHING);
        let speed = self.speed.map_or(measured, |speed| speed + (measured - speed) * weight);
        self.speed = Some(speed);
        let estimate = of.saturating_sub(done) as f64 / speed;
        // Nothing done yet makes the estimate one that is no number.
        if of == 0 || self.still >= STILL || !(0.0..=LONGEST).contains(&estimate) {
            self.left = None;
            return;
        }
        let left = match self.left {
            Some((left, counted_to)) if counted_to == of => {
                let left = (left - seconds).max(0.0);
                left + (estimate - left) * (DRIFT * seconds).min(1.0)
            }
            _ => estimate,
        };
        self.left = Some((left, of));
    }

    /// The work rests, as when it is paused: the time until it is fed again
    /// is none of its speed.
    pub fn rest(&mut self) {
        self.last = None;
    }

    /// The amount done a second, once that can be told.
    #[must_use]
    pub fn speed(&self) -> Option<u64> {
        self.speed.map(|speed| speed.round() as u64)
    }

    /// The speed of each of the last sixty measures, not smoothed, the oldest
    /// first: what a small chart of the speed over time draws.
    pub fn speeds(&self) -> impl ExactSizeIterator<Item = u64> + '_ {
        self.measured.iter().copied()
    }

    /// How long the work has left, once that can be told: none while it
    /// stands still, while how much there is to do is not known, and when it
    /// would be longer than a month.
    #[must_use]
    pub fn left(&self) -> Option<Duration> {
        self.left.map(|(left, _)| Duration::from_secs(left.ceil() as u64))
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::Pace;

    fn at(seconds: u64) -> Duration {
        Duration::from_secs(seconds)
    }

    #[test]
    fn the_speed_and_the_time_left_come_with_the_second_measure() {
        let mut pace = Pace::new();
        pace.feed(at(0), 0, 1000);
        assert_eq!((pace.speed(), pace.left()), (None, None));
        pace.feed(at(1), 100, 1000);
        assert_eq!((pace.speed(), pace.left()), (Some(100), Some(at(9))));
    }

    #[test]
    fn one_quick_second_does_not_move_the_speed_or_the_time_left_far() {
        let mut pace = Pace::new();
        for second in 0..10 {
            pace.feed(at(second), second * 100, 10_000);
        }
        pace.feed(at(10), 1900, 10_000);
        let speed = pace.speed().expect("measured");
        assert!((200..400).contains(&speed), "{speed}");
        // A plain estimate would fall from 91 seconds to 8.
        let left = pace.left().expect("measured").as_secs();
        assert!((70..91).contains(&left), "{left}");
    }

    #[test]
    fn a_rest_is_none_of_the_speed_and_work_that_stands_has_no_time_left() {
        let mut pace = Pace::new();
        pace.feed(at(0), 0, 1000);
        pace.feed(at(1), 100, 1000);
        pace.rest();
        pace.feed(at(100), 100, 1000);
        assert_eq!(pace.speed(), Some(100));
        let mut still = Pace::new();
        still.feed(at(0), 5, 10);
        still.feed(at(1), 5, 10);
        assert_eq!((still.speed(), still.left()), (Some(0), None));
    }

    #[test]
    fn the_last_sixty_measures_are_kept_as_they_were() {
        let mut pace = Pace::new();
        pace.feed(at(0), 0, 0);
        assert_eq!(pace.speeds().len(), 0, "one measure tells no speed");
        pace.feed(at(2), 200, 0);
        pace.feed(at(3), 500, 0);
        assert_eq!(pace.speeds().collect::<Vec<_>>(), [100, 300]);
        for second in 4..200 {
            pace.feed(at(second), 500, 0);
        }
        assert_eq!(pace.speeds().collect::<Vec<_>>(), [0; 60]);
    }

    /// A pace that did 100 a second for ten seconds.
    fn steady() -> Pace {
        let mut pace = Pace::new();
        for second in 0..=10 {
            pace.feed(at(second), second * 100, 1_000_000);
        }
        pace
    }

    #[test]
    fn an_amount_that_jumps_moves_the_speed_for_seconds_and_not_for_minutes() {
        let mut pace = steady();
        let left = pace.left().expect("measured").as_secs();
        // Half of it was there already.
        pace.feed(at(11), 500_000, 1_000_000);
        for second in 12..32 {
            pace.feed(at(second), 500_000 + (second - 11) * 100, 1_000_000);
            assert!(pace.left().expect("measured").as_secs() > left / 20, "at {second}");
        }
        let speed = pace.speed().expect("measured");
        assert!((100..110).contains(&speed), "{speed}");
    }

    #[test]
    fn work_that_stands_after_it_went_has_no_time_left_until_it_goes_on() {
        let mut pace = steady();
        for second in 11..20 {
            pace.feed(at(second), 1000, 1_000_000);
        }
        assert_eq!(pace.left(), None);
        pace.feed(at(20), 1100, 1_000_000);
        assert!(pace.left().is_some());
    }

    #[test]
    fn work_and_a_clock_that_go_back_leave_the_speed_and_go_on_from_there() {
        for (when, done) in [(at(11), 200), (at(3), 1000), (at(3), 200)] {
            let mut pace = steady();
            pace.feed(when, done, 1_000_000);
            assert_eq!(pace.speed(), Some(100));
            pace.feed(when + at(1), done + 100, 1_000_000);
            assert_eq!(pace.speed(), Some(100), "from {when:?} and {done}");
            assert!(pace.left().is_some());
        }
    }

    #[test]
    fn a_night_asleep_is_none_of_the_speed() {
        let mut pace = steady();
        pace.feed(at(30_000), 1010, 1_000_000);
        assert_eq!(pace.speed(), Some(100));
        // Work that is measured every ten minutes is still measured.
        let mut slow = Pace::new();
        for step in 0..4 {
            slow.feed(at(step * 600), step * 60_000, 1_000_000);
        }
        assert_eq!(slow.speed(), Some(100));
    }

    #[test]
    fn no_time_is_left_of_a_whole_that_is_not_known_or_that_takes_years() {
        for of in [0, u64::MAX] {
            let mut pace = Pace::new();
            pace.feed(at(0), 0, of);
            pace.feed(at(1), 100, of);
            assert_eq!((pace.speed(), pace.left()), (Some(100), None));
        }
    }
}
