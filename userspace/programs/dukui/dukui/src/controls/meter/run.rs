// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A meter that runs out (`meter(..).runs_out(duration)`): how long it has
//! run on the window's clock, and when it next looks or reads different.
//!
//! The window wakes for it only then: when the fill is a device pixel
//! shorter, or a second fewer is left. No command runs and no view is built
//! for it. The UI thread draws each step, as an element layer moves whole
//! elements and no part of one (docs/deferred.md). When a bar stands
//! still, look at whether the window asks it ([`Run::due`]).

use std::time::Duration;

/// The least between two steps, which is a frame of a fast display.
const STEP_LEAST: Duration = Duration::from_millis(8);

/// One run of a bar from its value down.
#[derive(Clone, Copy, Debug)]
pub(super) struct Run {
    lasts: Duration,
    /// How long it ran before `since`.
    before: Duration,
    /// When it last began to run, on the window's clock; none while held,
    /// and before the window's clock first reached it.
    since: Option<Duration>,
    /// How long it had run in all when the window's clock last reached it,
    /// which is what it shows.
    ran: Duration,
    pub(super) held: bool,
}

impl Run {
    pub(super) fn new(lasts: Duration, held: bool) -> Run {
        let (before, since, ran) = (Duration::ZERO, None, Duration::ZERO);
        Run { lasts, before, since, ran, held }
    }

    /// The time left.
    pub(super) fn left(&self) -> Duration {
        self.lasts.saturating_sub(self.ran)
    }

    /// The seconds left, a part of one counting as one.
    pub(super) fn seconds_left(&self) -> u64 {
        seconds_of(self.left())
    }

    /// The whole run in seconds, counted as [`Run::seconds_left`] is.
    pub(super) fn seconds(&self) -> u64 {
        seconds_of(self.lasts)
    }

    /// The share of the run that is left: smoothly, or, `stepped`, by whole
    /// seconds, as for a person who reduces motion.
    pub(super) fn share_left(&self, stepped: bool) -> f64 {
        let (left, whole) = if stepped {
            (self.seconds_left() as f64, self.seconds() as f64)
        } else {
            (self.left().as_secs_f64(), self.lasts.as_secs_f64())
        };
        if whole > 0.0 { left / whole } else { 0.0 }
    }

    /// When the window's clock is next to reach it, for a fill `pixels`
    /// device pixels long when full; none while it is held or over.
    pub(super) fn due(&self, pixels: f64, stepped: bool) -> Option<Duration> {
        // It was let go, or held, since the clock last reached it.
        if self.held == self.since.is_some() {
            return Some(Duration::ZERO);
        }
        let since = self.since?;
        if self.left().is_zero() {
            return None;
        }
        // When a second fewer is left.
        let second = self.left().saturating_sub(Duration::from_secs(self.seconds_left() - 1));
        let shown = (pixels * self.share_left(false)).round();
        let pixel = (!stepped && pixels > 0.0 && shown > 0.0).then(|| {
            let under = self.lasts.mul_f64(((shown - 0.5) / pixels).clamp(0.0, 1.0));
            // Just past the half pixel, which would round up.
            self.left().saturating_sub(under) + Duration::from_micros(10)
        });
        let step = pixel.map_or(second, |pixel| pixel.min(second)).max(STEP_LEAST);
        // What it ran is counted from `since`, after `before`.
        Some(since + (self.ran + step).saturating_sub(self.before))
    }

    /// The window's clock reached `now`.
    pub(super) fn tick(&mut self, now: Duration) {
        let running = self.since.map_or(Duration::ZERO, |since| now.saturating_sub(since));
        self.ran = (self.before + running).min(self.lasts);
        match (self.held, self.since) {
            (true, Some(_)) => {
                self.before = self.ran;
                self.since = None;
            }
            (false, None) => self.since = Some(now),
            _ => {}
        }
    }
}

fn seconds_of(time: Duration) -> u64 {
    time.as_secs() + u64::from(time.subsec_nanos() > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    #[test]
    fn it_counts_only_the_time_it_was_not_held() {
        let mut run = Run::new(8 * SECOND, false);
        assert_eq!(run.due(150.0, false), Some(Duration::ZERO));
        run.tick(10 * SECOND);
        run.tick(13 * SECOND);
        assert_eq!(run.seconds_left(), 5);
        run.held = true;
        run.tick(13 * SECOND);
        assert_eq!(run.due(150.0, false), None);
        run.held = false;
        run.tick(60 * SECOND);
        assert_eq!(run.left(), 5 * SECOND);
        run.tick(99 * SECOND);
        assert_eq!((run.left(), run.due(150.0, false)), (Duration::ZERO, None));
    }

    #[test]
    fn it_is_next_due_a_pixel_on_and_by_whole_seconds_when_stepped() {
        let mut run = Run::new(8 * SECOND, false);
        run.tick(Duration::ZERO);
        // A bar of 160 pixels loses one each twentieth of a second.
        let first = run.due(160.0, false).expect("it runs");
        assert!(first > Duration::from_millis(20) && first <= Duration::from_millis(50));
        assert_eq!(run.due(160.0, true), Some(SECOND));
        run.tick(SECOND);
        assert_eq!(run.share_left(true), 0.875);
    }
}
