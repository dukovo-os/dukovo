// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Pacing: when a frame starts, so that it is committed before the
//! latch of the refresh it is for and no sooner than it needs to be
//! (sections 38.2 and 44.1).
//!
//! The window server latches a commit a lead before each refresh
//! (`dukovo_frame_clock_v1`, ADR 1078). A frame shows at the first
//! refresh whose latch it makes. A frame starts at that refresh, less
//! the lead, the longest of the recent times its work took, half a
//! millisecond to spare, and how late an idle thread's timed wake comes
//! (about 260 microseconds, by the pools spike). What is to spare is there
//! to be used: a frame that begins late, a thread's wake having taken
//! longer, is for its refresh as long as the work alone still makes it.
//! Counted for the one after, it would show at its own all the same, and
//! the next frame would leave a refresh out. Times are nanoseconds on the
//! monotonic clock.

use std::time::Duration;

use dukui_platform::FrameTiming;

/// Time to spare before a latch.
const MARGIN: u64 = 500_000;

/// How late an idle thread's timed wake comes (the pools spike).
const IDLE_WAKE: u64 = 260_000;

/// A refresh to pace by until the window server tells one.
const UNKNOWN_REFRESH: u64 = 16_666_667;

/// The recent times one kind of work took.
#[derive(Clone, Copy, Debug, Default)]
struct Recent {
    took: [u64; 8],
    next: usize,
}

impl Recent {
    fn add(&mut self, took: u64) {
        self.took[self.next] = took;
        self.next = (self.next + 1) % self.took.len();
    }

    /// The longest of them.
    fn most(&self) -> u64 {
        self.took.iter().copied().max().unwrap_or(0)
    }
}

/// A window's pacing.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Pacing {
    refresh: u64,
    lead: u64,
    variable: bool,
    /// A refresh the window was shown at.
    anchor: Option<u64>,
    builds: Recent,
    renders: Recent,
    /// Pieces of work between frames: a layer's pixels or a band.
    pieces: Recent,
}

impl Default for Pacing {
    fn default() -> Self {
        Self {
            refresh: UNKNOWN_REFRESH,
            lead: 0,
            variable: false,
            anchor: None,
            builds: Recent::default(),
            renders: Recent::default(),
            pieces: Recent::default(),
        }
    }
}

/// Nanoseconds of `duration`, as many as a `u64` holds.
fn nanos(duration: Duration) -> u64 {
    u64::try_from(duration.as_nanos()).unwrap_or(u64::MAX)
}

impl Pacing {
    /// The window server told how the window's frames are timed.
    pub(crate) fn timed(&mut self, timing: &FrameTiming) {
        self.refresh = timing.refresh.map_or(UNKNOWN_REFRESH, nanos).max(1);
        self.lead = nanos(timing.lead);
        self.variable = timing.variable;
    }

    /// The screen's refresh, or what is paced by until it is known.
    pub(crate) fn refresh(&self) -> u64 {
        self.refresh
    }

    /// A frame showed at `time`, at a refresh of `refresh` if told.
    pub(crate) fn presented(&mut self, time: u64, refresh: Option<Duration>) {
        self.anchor = Some(time);
        if let Some(refresh) = refresh {
            self.refresh = nanos(refresh).max(1);
        }
    }

    /// The UI thread took `took` to build a frame.
    pub(crate) fn built(&mut self, took: u64) {
        self.builds.add(took);
    }

    /// The render thread took `took` to draw and commit a frame.
    pub(crate) fn rendered(&mut self, took: u64) {
        self.renders.add(took);
    }

    /// The render thread took `took` for a piece of work between frames.
    pub(crate) fn pieced(&mut self, took: u64) {
        self.pieces.add(took);
    }

    /// Whether a piece of work between frames, begun at `now`, ends before
    /// a frame due to start at `start`, as the recent ones took.
    pub(crate) fn room(&self, now: u64, start: u64) -> bool {
        now.saturating_add(self.pieces.most() + MARGIN) <= start
    }

    /// The refresh at which a frame committed at `ready` shows: the first
    /// whose latch is at or after `ready`; on a screen that refreshes
    /// when a frame is ready, a lead after `ready`, and no sooner than a
    /// refresh after the last.
    pub(crate) fn shows_at(&self, ready: u64) -> u64 {
        let soonest = ready.saturating_add(self.lead);
        let Some(anchor) = self.anchor else { return soonest };
        if self.variable {
            return soonest.max(anchor.saturating_add(self.refresh));
        }
        if soonest <= anchor {
            return anchor;
        }
        let refreshes = (soonest - anchor).div_ceil(self.refresh);
        anchor.saturating_add(refreshes.saturating_mul(self.refresh))
    }

    /// The next time after `now` by which a frame must be committed to
    /// show at a refresh.
    pub(crate) fn latch(&self, now: u64) -> u64 {
        self.shows_at(now).saturating_sub(self.lead)
    }

    /// When a frame the render thread draws by itself, a motion's, starts
    /// so that it shows at the soonest refresh after `after` it can make
    /// from `now`, and that refresh.
    pub(crate) fn render_frame(&self, now: u64, after: u64) -> (u64, u64) {
        self.frame(now, self.renders.most(), after)
    }

    /// When the UI thread starts building a frame so that the render
    /// thread can draw it for the soonest refresh it can make from `now`,
    /// and that refresh.
    pub(crate) fn build_frame(&self, now: u64, after: u64) -> (u64, u64) {
        self.frame(now, self.builds.most() + self.renders.most(), after)
    }

    /// The refresh a frame the UI thread builds from `now` shows at, one
    /// after `after`: a frame begun a little after the start
    /// [`Pacing::build_frame`] gave it is still for its refresh.
    pub(crate) fn built_now(&self, now: u64, after: u64) -> u64 {
        self.shows_after(now + self.builds.most() + self.renders.most(), after)
    }

    /// The least time from one frame to the next of an animation that is
    /// to show `most` frames a second at most: a whole number of
    /// refreshes, so that its beat is even.
    pub(crate) fn beat(&self, most: Option<u32>) -> u64 {
        let Some(most) = most else { return self.refresh };
        let shortest = 1_000_000_000 / u64::from(most.max(1));
        // A screen of 60 Hz refreshes a hair faster or slower than that.
        let shortest = shortest - shortest / 100;
        self.refresh * shortest.div_ceil(self.refresh).max(1)
    }

    /// The refresh after which the next frame of such an animation shows,
    /// once one was drawn for `last` (0 for none).
    pub(crate) fn beat_after(&self, last: u64, most: Option<u32>) -> u64 {
        if last == 0 { 0 } else { last + self.beat(most) - self.refresh }
    }

    /// Whether a frame drawn from `now` still makes the latch of the
    /// refresh at `shows`.
    pub(crate) fn makes(&self, now: u64, shows: u64) -> bool {
        now + self.renders.most() <= shows.saturating_sub(self.lead)
    }

    /// The refresh a frame drawn from `now` shows at.
    pub(crate) fn drawn_now(&self, now: u64) -> u64 {
        self.shows_at(now + self.renders.most())
    }

    /// The refresh after `after` that a frame committed at `ready` shows
    /// at. `after` is the one a frame was last drawn for (0 for none):
    /// until the window server says when a frame showed, refreshes are
    /// counted from that one.
    fn shows_after(&self, ready: u64, after: u64) -> u64 {
        let ready = ready.max(after.saturating_add(1).saturating_sub(self.lead));
        if self.anchor.is_none() && after > 0 {
            after.saturating_add(self.refresh).max(ready.saturating_add(self.lead))
        } else {
            self.shows_at(ready)
        }
    }

    /// Start and refresh for work that takes `work`, for a refresh after
    /// `after`, the one a frame was last drawn for (0 for none).
    fn frame(&self, now: u64, work: u64, after: u64) -> (u64, u64) {
        let need = work + MARGIN + IDLE_WAKE;
        let shows = self.shows_after(now + need, after);
        let start = shows.saturating_sub(self.lead + need).max(now);
        (start, shows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: u64 = 1_000_000;

    #[test]
    fn a_slower_beat_is_a_whole_number_of_refreshes() {
        for (screen, most, shown) in [
            (60.0, None, 60.0),
            (144.0, None, 144.0),
            (60.003, Some(60), 60.003),
            (120.0, Some(60), 60.0),
            (144.0, Some(60), 48.0),
            (165.0, Some(60), 55.0),
            (75.0, Some(60), 37.5),
            (60.0, Some(30), 30.0),
            (144.0, Some(30), 28.8),
        ] {
            let mut pacing = Pacing::default();
            pacing.timed(&FrameTiming {
                refresh: Some(Duration::from_secs_f64(1.0 / screen)),
                lead: Duration::from_millis(2),
                variable: false,
                screen: None,
            });
            let beat = Duration::from_nanos(pacing.beat(most)).as_secs_f64();
            assert!((beat * shown - 1.0).abs() < 1e-3, "{screen} Hz at {most:?}: {beat} s");
        }
    }

    fn sixty() -> Pacing {
        let mut pacing = Pacing::default();
        pacing.timed(&FrameTiming {
            refresh: Some(Duration::from_nanos(16_666_667)),
            lead: Duration::from_millis(2),
            variable: false,
            screen: None,
        });
        pacing.presented(100 * MS, None);
        pacing
    }

    #[test]
    fn a_frame_shows_at_the_first_refresh_whose_latch_it_makes() {
        let pacing = sixty();
        let refresh = 16_666_667;
        assert_eq!(pacing.shows_at(100 * MS + 10 * MS), 100 * MS + refresh);
        assert_eq!(
            pacing.shows_at(100 * MS + refresh - 2 * MS),
            100 * MS + refresh,
            "at the latch"
        );
        assert_eq!(pacing.shows_at(100 * MS + refresh - 2 * MS + 1), 100 * MS + 2 * refresh);
    }

    #[test]
    fn a_motion_frame_starts_its_work_and_margins_before_the_latch() {
        let mut pacing = sixty();
        pacing.rendered(3 * MS);
        pacing.rendered(MS);
        let now = 100 * MS + MS;
        let (start, shows) = pacing.render_frame(now, 0);
        assert_eq!(shows, 100 * MS + 16_666_667);
        assert_eq!(
            start,
            shows - 2 * MS - 3 * MS - MARGIN - IDLE_WAKE,
            "the longest recent render"
        );
        let late = 100 * MS + 12 * MS;
        let (start, shows) = pacing.render_frame(late, 0);
        assert_eq!(
            (start, shows),
            (late.max(start), 100 * MS + 2 * 16_666_667),
            "too late for the first"
        );
    }

    #[test]
    fn a_frame_begun_late_is_for_its_refresh_while_the_work_alone_makes_it() {
        let mut pacing = sixty();
        pacing.rendered(3 * MS);
        let (start, shows) = pacing.render_frame(100 * MS, 0);
        let last = start + MARGIN + IDLE_WAKE;
        assert!(pacing.makes(last, shows) && !pacing.makes(last + 1, shows));
        assert_eq!(pacing.drawn_now(last), shows);
        assert_eq!(pacing.drawn_now(last + 1), shows + 16_666_667);
        assert_eq!(pacing.built_now(last, 0), shows);
        assert_eq!(pacing.built_now(last + 1, 0), shows + 16_666_667);
    }

    #[test]
    fn a_ui_frame_starts_earlier_by_its_build() {
        let mut pacing = sixty();
        pacing.rendered(2 * MS);
        pacing.built(4 * MS);
        let (start, shows) = pacing.build_frame(100 * MS, 0);
        assert_eq!(start, shows - 2 * MS - 6 * MS - MARGIN - IDLE_WAKE);
    }

    #[test]
    fn a_screen_that_refreshes_when_ready_shows_a_lead_later_but_no_sooner_than_a_refresh() {
        let mut pacing = sixty();
        pacing.timed(&FrameTiming {
            refresh: Some(Duration::from_nanos(6_944_444)),
            lead: Duration::from_millis(1),
            variable: true,
            screen: None,
        });
        assert_eq!(pacing.shows_at(100 * MS + 20 * MS), 121 * MS);
        assert_eq!(pacing.shows_at(100 * MS + MS), 100 * MS + 6_944_444);
    }

    #[test]
    fn a_frame_is_drawn_once_for_each_refresh() {
        let pacing = sixty();
        let (_, first) = pacing.render_frame(101 * MS, 0);
        let (start, second) = pacing.render_frame(101 * MS, first);
        assert_eq!(second, first + 16_666_667);
        assert!(start > 101 * MS);
        let unknown = Pacing::default();
        let (_, first) = unknown.render_frame(MS, 0);
        assert_eq!(unknown.render_frame(MS, first).1, first + 16_666_667);
    }

    #[test]
    fn with_no_refresh_seen_yet_a_frame_shows_a_lead_after_it_is_ready() {
        let pacing = Pacing::default();
        assert_eq!(pacing.shows_at(5 * MS), 5 * MS);
        assert_eq!(pacing.render_frame(5 * MS, 0).0, 5 * MS);
    }
}
