// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! When the UI thread builds a window's next frame (section 35.2 of the
//! design): at once after input when no frame waits to show, and
//! otherwise late enough to take the newest input and early enough that
//! building, drawing and half a millisecond end a latch lead before the
//! refresh after the waiting frame's. So the UI thread builds at most one
//! frame ahead of the one being drawn.
//!
//! The refresh and the lead come with the window's `FrameTiming`; when a
//! frame showed and how long the render thread took to draw come from its
//! frame timeline, read each time a frame is planned. Times are
//! nanoseconds on the monotonic clock.

use dukui_platform::FrameTiming;

use crate::render::Record;
use crate::render::pacing::Pacing;

/// A window's frame planning.
#[derive(Debug, Default)]
pub(crate) struct Planner {
    pacing: Pacing,
    /// The last frame handed over, while it has not shown: when it was
    /// built, which the timeline's record of it gives back, and the
    /// refresh it was planned for.
    waiting: Option<((u64, u64), u64)>,
    /// The number of the newest record whose drawing time was counted.
    counted: u64,
}

impl Planner {
    /// How long the window's screen shows a frame, in nanoseconds.
    pub(crate) fn refresh(&self) -> u64 {
        self.pacing.refresh()
    }

    /// The window server told how the window's frames are timed.
    pub(crate) fn timed(&mut self, timing: &FrameTiming) {
        self.pacing.timed(timing);
    }

    /// Reads the window's recent frames, oldest first: how long each took
    /// from its hand-over to its commit, when the newest that showed did,
    /// and whether the waiting frame has shown or never will.
    pub(crate) fn heard(&mut self, records: &[Record]) {
        let counted = self.counted;
        for record in records.iter().filter(|record| record.number > counted) {
            // From the hand-over, so that the frames of other windows that
            // the render thread drew first count too. A longer wait is one
            // for a buffer, which no earlier start ends sooner.
            let handed = record.build.map_or(record.render, |(_, end)| end);
            let waited = record.render.saturating_sub(handed);
            let waited = if waited < self.pacing.refresh() / 2 { waited } else { 0 };
            self.pacing.rendered(record.commit.saturating_sub(record.render) + waited);
            self.counted = record.number;
        }
        if let Some(shown) = records.iter().rev().find_map(|record| record.presented) {
            self.pacing.presented(shown, None);
        }
        if let Some((built, _)) = self.waiting
            && records.iter().rev().any(|record| {
                record.build == Some(built) && (record.presented.is_some() || record.discarded)
            })
        {
            self.waiting = None;
        }
    }

    /// When a frame asked for at `now` starts to be built.
    pub(crate) fn start(&self, now: u64) -> u64 {
        match self.waiting {
            None => now,
            Some((_, shows)) => self.pacing.build_frame(now, shows).0,
        }
    }

    /// When a frame begun at `start` is to show: the time its element
    /// motions are drawn at.
    pub(crate) fn shows(&self, start: u64) -> u64 {
        let after = self.waiting.map_or(0, |(_, shows)| shows);
        self.pacing.built_now(start, after)
    }

    /// When the next frame of an animation the app draws itself starts to
    /// be built, and when it is to show: the first refresh that can be
    /// made from `now`, and a beat of `most` frames a second at most after
    /// the one that showed at `last`.
    pub(crate) fn animation(&self, now: u64, last: Option<u64>, most: Option<u32>) -> (u64, u64) {
        self.pacing.build_frame(now, self.pacing.beat_after(last.unwrap_or(0), most))
    }

    /// A frame was built from `start` to `end`, to show at `shows`, and
    /// handed over.
    pub(crate) fn built(&mut self, (start, end): (u64, u64), shows: u64) {
        self.pacing.built(end.saturating_sub(start));
        self.waiting = Some(((start, end), shows));
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    const MS: u64 = 1_000_000;
    const REFRESH: u64 = 16_666_667;
    /// Half a millisecond to spare and an idle thread's late wake, as
    /// pacing counts them.
    const SPARE: u64 = 500_000 + 260_000;

    fn sixty_with_a_two_ms_lead() -> Planner {
        let mut planner = Planner::default();
        planner.timed(&FrameTiming {
            refresh: Some(Duration::from_nanos(REFRESH)),
            lead: Duration::from_millis(2),
            variable: false,
            screen: None,
        });
        planner
    }

    fn shown(number: u64, build: (u64, u64), presented: u64) -> Record {
        Record {
            number,
            build: Some(build),
            render: build.1,
            commit: build.1,
            presented: Some(presented),
            ..Record::default()
        }
    }

    /// Hands over a frame built in the span `build`, as the host does.
    fn built(planner: &mut Planner, build: (u64, u64)) {
        let shows = planner.shows(build.0);
        planner.built(build, shows);
    }

    #[test]
    fn input_with_no_frame_waiting_is_built_at_once() {
        let mut planner = sixty_with_a_two_ms_lead();
        planner.heard(&[shown(1, (90 * MS, 90 * MS), 100 * MS)]);
        assert_eq!(planner.start(105 * MS), 105 * MS);
    }

    #[test]
    fn input_while_a_frame_waits_is_built_for_the_next_refresh_a_lead_before_its_latch() {
        let mut planner = sixty_with_a_two_ms_lead();
        planner.heard(&[shown(1, (90 * MS, 90 * MS), 100 * MS)]);
        built(&mut planner, (105 * MS, 105 * MS));
        // The first frame aims at the refresh after the one at 100 ms;
        // the next at the one after that, and starts the lead, the
        // building and drawing it needs and the margin before it.
        let next_refresh = 100 * MS + 2 * REFRESH;
        assert_eq!(planner.start(106 * MS), next_refresh - 2 * MS - SPARE);
    }

    #[test]
    fn a_frame_begun_a_little_late_is_for_the_refresh_it_was_planned_for() {
        let mut planner = sixty_with_a_two_ms_lead();
        planner.heard(&[shown(1, (90 * MS, 90 * MS), 100 * MS)]);
        built(&mut planner, (105 * MS, 105 * MS));
        let start = planner.start(105 * MS);
        for late in [0, 50_000, 260_000, SPARE] {
            assert_eq!(planner.shows(start + late), 100 * MS + 2 * REFRESH, "{late} ns late");
        }
        assert_eq!(planner.shows(start + SPARE + 1), 100 * MS + 3 * REFRESH, "too late to make it");
    }

    #[test]
    fn frames_built_one_after_another_show_at_every_refresh() {
        let mut planner = sixty_with_a_two_ms_lead();
        planner.heard(&[shown(1, (90 * MS, 91 * MS), 100 * MS)]);
        let mut start = 105 * MS;
        for number in 2..30 {
            // A thread wakes a little after the time it asked for.
            let build = (start + MS / 10, start + MS);
            let shows = planner.shows(build.0);
            assert_eq!(shows, 100 * MS + (number - 1) * REFRESH, "frame {number}");
            planner.built(build, shows);
            // The next one is planned before this one shows.
            start = planner.start(build.1);
            planner.heard(&[shown(number, build, shows)]);
        }
    }

    #[test]
    fn once_the_waiting_frame_shows_the_next_input_is_built_at_once_again() {
        let mut planner = sixty_with_a_two_ms_lead();
        planner.heard(&[shown(1, (90 * MS, 90 * MS), 100 * MS)]);
        built(&mut planner, (105 * MS, 106 * MS));
        planner.heard(&[shown(2, (105 * MS, 106 * MS), 100 * MS + REFRESH)]);
        assert_eq!(planner.start(120 * MS), 120 * MS);
    }

    #[test]
    fn a_waiting_frame_that_never_shows_lets_the_next_input_be_built_at_once() {
        let mut planner = sixty_with_a_two_ms_lead();
        let first = shown(1, (90 * MS, 90 * MS), 100 * MS);
        planner.heard(&[first]);
        built(&mut planner, (105 * MS, 106 * MS));
        // It drew no pixel and committed nothing, so it shows never.
        let unchanged =
            Record { number: 2, build: Some((105 * MS, 106 * MS)), discarded: true, ..first };
        let unchanged = Record { presented: None, ..unchanged };
        planner.heard(&[first, unchanged]);
        assert_eq!(planner.start(110 * MS), 110 * MS);
    }

    #[test]
    fn the_time_drawing_took_moves_the_start_earlier() {
        let mut planner = sixty_with_a_two_ms_lead();
        let mut slow = shown(1, (90 * MS, 90 * MS), 100 * MS);
        slow.commit = slow.render + 3 * MS;
        planner.heard(&[slow]);
        built(&mut planner, (105 * MS, 105 * MS));
        let next_refresh = 100 * MS + 2 * REFRESH;
        assert_eq!(planner.start(106 * MS), next_refresh - 2 * MS - 3 * MS - SPARE);
    }

    #[test]
    fn a_wait_behind_other_windows_frames_moves_it_too_and_one_for_a_buffer_does_not() {
        for (waited, counted) in [(4 * MS, 4 * MS), (12 * MS, 0)] {
            let mut planner = sixty_with_a_two_ms_lead();
            let mut frame = shown(1, (80 * MS, 80 * MS), 100 * MS);
            frame.render = 80 * MS + waited;
            frame.commit = frame.render + 3 * MS;
            planner.heard(&[frame]);
            built(&mut planner, (105 * MS, 105 * MS));
            let next_refresh = 100 * MS + 2 * REFRESH;
            let work = counted + 3 * MS;
            assert_eq!(planner.start(106 * MS), next_refresh - 2 * MS - work - SPARE);
        }
    }
}
