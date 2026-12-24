// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How long a test app's frames took (section 23.2 of the design), and
//! the budgets section 44.1 holds them to.
//!
//! The headless engine draws on no display, so it reports building only:
//! each frame's time from the start of its layout to the end of its
//! paint, on the frames' clock, and a frame is missed when its building
//! alone overran a refresh. A test app made with [`TestApp::frames`]
//! also reads the render thread's frame timeline, which says how long
//! each frame took to draw and whether it showed later than the refresh
//! it was drawn for.

use std::collections::BTreeMap;
use std::time::Duration;

use super::TestApp;
use super::app::REFRESH;

/// Section 44.1's budgets, which the speed gate uses, so an app's test
/// holds itself to the same numbers.
pub mod budget {
    use std::time::Duration;

    /// Limits the median time from a key to the frame committed.
    pub const TYPING_MEDIAN: Duration = Duration::from_millis(4);
    /// Limits the 99th percentile of the time from a key to the frame committed.
    pub const TYPING_P99: Duration = Duration::from_millis(8);
    /// Limits the 99th percentile of the time to build or draw a frame at 60 Hz.
    pub const FRAME_P99_60HZ: Duration = Duration::from_millis(12);
    /// Limits the 99th percentile of the time to build or draw a frame at 120 Hz.
    pub const FRAME_P99_120HZ: Duration = Duration::from_millis(7);
    /// Limits the 99th percentile of the time from a window's new size to the
    /// frame committed.
    pub const RESIZE_P99: Duration = Duration::from_millis(16);
}

/// Holds the times of the frames that a stretch of a test made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrameTimes {
    /// How long each frame took to build, in order.
    builds: Vec<Duration>,
    /// How long each frame took to draw, on a display.
    draws: Option<Vec<Duration>>,
    missed: usize,
}

impl FrameTimes {
    /// How many frames were built.
    #[must_use]
    pub fn count(&self) -> usize {
        self.builds.len()
    }

    /// The refreshes missed: on a display, the frames that showed later
    /// than the refresh they were drawn for; headless, the frames whose
    /// building alone took longer than a 60 Hz refresh.
    #[must_use]
    pub fn missed(&self) -> usize {
        self.missed
    }

    /// The median time to build a frame; zero when none was built.
    #[must_use]
    pub fn build_median(&self) -> Duration {
        percentile(&self.builds, 50)
    }

    /// The 99th percentile of the time to build a frame; zero when none
    /// was built.
    #[must_use]
    pub fn build_p99(&self) -> Duration {
        percentile(&self.builds, 99)
    }

    /// The 99th percentile of the time to draw a frame, on a display;
    /// `None` headless, where no frame is drawn to be shown.
    #[must_use]
    pub fn draw_p99(&self) -> Option<Duration> {
        self.draws.as_ref().map(|draws| percentile(draws, 99))
    }
}

/// The `percent`th percentile of `times`, by the nearest rank.
fn percentile(times: &[Duration], percent: usize) -> Duration {
    let mut sorted = times.to_vec();
    sorted.sort_unstable();
    let rank = (sorted.len() * percent).div_ceil(100);
    sorted.get(rank.saturating_sub(1)).copied().unwrap_or_default()
}

impl TestApp {
    /// Settles, runs `work`, such as a scroll through 100,000 rows, settles
    /// again, and gives the times of the frames that made.
    pub fn frame_times(&mut self, work: impl FnOnce(&mut TestApp)) -> FrameTimes {
        self.settle_work();
        let real_frames = self.real_frames;
        let engine = self.engine_mut();
        let before = engine.host.timeline().last().map_or(0, |record| record.number);
        engine.builds = Some(Vec::new());
        engine.recording = real_frames.then(BTreeMap::new);
        work(self);
        self.settle_work();
        let engine = self.engine_mut();
        let builds: Vec<Duration> = (engine.builds.take().unwrap_or_default().into_iter())
            .map(|(start, end)| Duration::from_nanos(end.saturating_sub(start)))
            .collect();
        match engine.recording.take() {
            None => {
                let refresh = Duration::from_nanos(REFRESH);
                let missed = builds.iter().filter(|build| **build > refresh).count();
                FrameTimes { builds, draws: None, missed }
            }
            Some(recording) => {
                let records: Vec<_> = recording
                    .into_values()
                    .filter(|record| record.number > before && record.build.is_some())
                    .collect();
                let draws = records
                    .iter()
                    .map(|record| Duration::from_nanos(record.commit.saturating_sub(record.render)))
                    .collect();
                let missed = records.iter().filter(|record| record.missed()).count();
                FrameTimes { builds, draws: Some(draws), missed }
            }
        }
    }
}

/// Frame times of builds and draws of these many nanoseconds, and of
/// `missed` refreshes missed, for the tests of their reading.
#[cfg(test)]
pub(super) fn times(builds: &[u64], draws: Option<&[u64]>, missed: usize) -> FrameTimes {
    let nanos = |times: &[u64]| times.iter().copied().map(Duration::from_nanos).collect();
    FrameTimes { builds: nanos(builds), draws: draws.map(nanos), missed }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: u64 = 1_000_000;

    #[test]
    fn a_percentile_is_the_nearest_rank() {
        let hundred: Vec<u64> = (1..=100).rev().map(|ms| ms * MS).collect();
        let frames = times(&hundred, None, 0);
        assert_eq!(frames.count(), 100);
        assert_eq!(frames.build_median(), Duration::from_millis(50));
        assert_eq!(frames.build_p99(), Duration::from_millis(99));
        let one = times(&[3 * MS], None, 0);
        assert_eq!(one.build_median(), Duration::from_millis(3));
        assert_eq!(one.build_p99(), Duration::from_millis(3));
        assert_eq!(times(&[], None, 0).build_p99(), Duration::ZERO);
    }

    #[test]
    fn headless_frames_report_no_drawing() {
        let headless = times(&[MS], None, 0);
        assert_eq!(headless.draw_p99(), None);
        let drawn = times(&[MS], Some(&[2 * MS, 9 * MS]), 1);
        assert_eq!(drawn.draw_p99(), Some(Duration::from_millis(9)));
        assert_eq!(drawn.missed(), 1);
    }

    #[test]
    fn the_budgets_are_section_44_1s() {
        assert_eq!(budget::TYPING_MEDIAN, Duration::from_millis(4));
        assert_eq!(budget::TYPING_P99, Duration::from_millis(8));
        assert_eq!(budget::FRAME_P99_60HZ, Duration::from_millis(12));
        assert_eq!(budget::FRAME_P99_120HZ, Duration::from_millis(7));
        assert_eq!(budget::RESIZE_P99, Duration::from_millis(16));
    }
}
