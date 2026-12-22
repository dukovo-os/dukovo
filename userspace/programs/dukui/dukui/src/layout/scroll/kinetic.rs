// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Kinetic scrolling and overscroll along one axis (section 11.6).
//!
//! A touchpad's two fingers move the content with them; past an end it
//! stretches less and less the further they go. When they lift, a flick
//! keeps the content coasting at its speed, slowing as by friction, and a
//! stretch springs back to the end. The coast and the spring are
//! `dukui_render` motions, which the render thread runs over the rows drawn
//! around the view, so they go on while the UI thread is busy; this keeps
//! the same motion to know where the content is between frames.
//!
//! Offsets and velocities are logical pixels, and logical pixels a second;
//! times are nanoseconds on the monotonic clock.

use std::collections::VecDeque;

use dukui_render::motion::{Coast, Motion, Moving, Sample};

/// The coast's time constant: its speed falls by e every this many
/// seconds, as a flick on a touchpad slows on the platforms people know.
pub(crate) const TIME_CONSTANT: f64 = 0.325;

/// The slowest lift that starts a coast, in logical pixels a second;
/// slower, the content rests where the fingers left it.
const LEAST_FLICK: f64 = 60.0;

/// How far back the moves that give a lift's speed reach.
const RECENT: u64 = 100_000_000;

/// The most moves kept for a lift's speed.
const KEPT_MOVES: usize = 8;

/// The furthest the content stretches past an end, in logical pixels,
/// however far the fingers go, and how stiff the stretch is.
const STRETCH: f64 = 120.0;
const STIFFNESS: f64 = 0.55;

/// The spring a stretch returns on: its response in seconds, and critical
/// damping, so it comes back without bouncing past the end.
const SPRING_RESPONSE: f64 = 0.4;
const SPRING_DAMPING: f64 = 1.0;

/// Within how far of its stop a motion counts as arrived, in logical
/// pixels.
const SETTLE: f64 = 0.25;

/// A motion the fingers' lift began, as the render thread is told it:
/// how it moves, where it starts and stops, and its speed at the start.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Released {
    pub(crate) motion: Motion,
    pub(crate) from: f64,
    pub(crate) target: f64,
    pub(crate) velocity: f64,
}

/// One axis's kinetic state.
#[derive(Clone, Debug, Default)]
pub(crate) struct Kinetic {
    /// The latest moves of the fingers on the touchpad: when, and how far.
    moves: VecDeque<(u64, f64)>,
    /// Where the fingers would have taken the content with no end to stop
    /// it, while they are down.
    finger: Option<f64>,
    /// The coast or the spring back that runs, begun at its start time.
    motion: Option<Moving>,
}

impl Kinetic {
    /// Moves the content `delta` from `offset` as the fingers move at
    /// `time`, and gives where it shows: within `0..=limit`, or past an end
    /// as a stretch where `stretches`, which reducing motion turns off. A
    /// coast that runs stops where it is.
    pub(crate) fn drag(
        &mut self,
        offset: f64,
        delta: f64,
        limit: f64,
        time: u64,
        stretches: bool,
    ) -> f64 {
        self.motion = None;
        if self.moves.back().is_some_and(|(last, _)| time < *last) {
            self.moves.clear();
        }
        self.moves.push_back((time, delta));
        while self.moves.len() > KEPT_MOVES {
            self.moves.pop_front();
        }
        let finger = self.finger.unwrap_or_else(|| unstretched(offset, limit)) + delta;
        if !stretches {
            let clamped = finger.clamp(0.0, limit.max(0.0));
            self.finger = Some(clamped);
            return clamped;
        }
        self.finger = Some(finger);
        stretched(finger, limit)
    }

    /// The fingers lifted at `time` with the content at `offset`: the
    /// motion that follows, if any, begun at `time`. A stretch springs back
    /// to its end; a flick coasts, coming to rest at the end it would pass
    /// and where `snap` puts its stop.
    pub(crate) fn release(
        &mut self,
        offset: f64,
        limit: f64,
        time: u64,
        snap: impl Fn(f64) -> f64,
    ) -> Option<Released> {
        self.finger = None;
        let velocity = self.velocity(time);
        self.moves.clear();
        let limit = limit.max(0.0);
        let end = offset.clamp(0.0, limit);
        let released = if (offset - end).abs() > SETTLE {
            let spring = Motion::spring(SPRING_RESPONSE, SPRING_DAMPING);
            Released { motion: spring, from: offset, target: end, velocity }
        } else if velocity.abs() >= LEAST_FLICK {
            let coast = Coast::new(TIME_CONSTANT);
            let stop = snap(offset + coast.distance(velocity)).clamp(0.0, limit);
            // The coast's stop is where its speed takes it, so the speed
            // is the one that stops at the end or the snapped place.
            let speed = (stop - offset) / TIME_CONSTANT;
            Released { motion: Motion::Coast(coast), from: offset, target: stop, velocity: speed }
        } else {
            return None;
        };
        let mut started =
            Moving::new(released.motion, offset, released.velocity, released.target, SETTLE);
        started.start_at(time);
        self.motion = Some(started);
        Some(released)
    }

    /// The motion at `time`, while one runs.
    pub(crate) fn sample(&self, time: u64) -> Option<Sample> {
        self.motion.map(|motion| motion.sample(time))
    }

    /// Stops the motion at `time`, as a new touch does, and gives where it
    /// stopped.
    pub(crate) fn stop(&mut self, time: u64) -> Option<f64> {
        let here = self.sample(time)?.value;
        self.motion = None;
        Some(here)
    }

    /// The content moved `by` under the fingers or the motion that runs, as
    /// when the render thread stopped a coast elsewhere than this reckoned:
    /// they go on from there.
    pub(crate) fn shift(&mut self, by: f64) {
        if let Some(finger) = &mut self.finger {
            *finger += by;
        }
        self.motion = self.motion.map(|motion| motion.shifted(by));
    }

    /// The content scrolls to `limit` at most now, as when its rows proved
    /// shorter than they were taken for. A motion that would rest past an
    /// end goes on from where it is at `time` and rests at that end, and
    /// one that is past it already springs back. Gives the motion it goes
    /// on by, if it is another.
    pub(crate) fn hold(&mut self, limit: f64, time: u64) -> Option<Released> {
        let running = self.motion?;
        let limit = limit.max(0.0);
        let target = running.target().clamp(0.0, limit);
        if (running.target() - target).abs() <= SETTLE {
            return None;
        }
        let from = running.sample(time).value;
        let motion = if (0.0..=limit).contains(&from) {
            running.motion()
        } else {
            Motion::spring(SPRING_RESPONSE, SPRING_DAMPING)
        };
        let mut held = running.retarget(time, motion, target);
        let velocity = held.sample(time).velocity;
        held.start_at(time);
        self.motion = Some(held);
        Some(Released { motion, from, target, velocity })
    }

    /// The motion that runs, whatever its place and speed.
    pub(crate) fn motion(&self) -> Option<Motion> {
        self.motion.map(|motion| motion.motion())
    }

    /// Where the motion that runs comes to rest.
    pub(crate) fn target(&self) -> Option<f64> {
        self.motion.map(|motion| motion.target())
    }

    /// The motion came to rest: the render thread said so.
    pub(crate) fn rested(&mut self) {
        self.motion = None;
    }

    /// Whether the content moves on its own.
    pub(crate) fn moving(&self) -> bool {
        self.motion.is_some()
    }

    /// Whether the fingers are on the touchpad.
    pub(crate) fn dragging(&self) -> bool {
        self.finger.is_some()
    }

    /// How fast the fingers moved over the last [`RECENT`] before `time`,
    /// in logical pixels a second.
    fn velocity(&self, time: u64) -> f64 {
        let recent: Vec<(u64, f64)> = self
            .moves
            .iter()
            .copied()
            .filter(|(at, _)| time.saturating_sub(*at) <= RECENT)
            .collect();
        let (Some(first), Some(last)) = (recent.first(), recent.last()) else { return 0.0 };
        // The first move's distance was covered before its time, so the
        // span runs from it and counts the moves after it.
        let span = last.0.saturating_sub(first.0);
        if span == 0 {
            return 0.0;
        }
        let distance: f64 = recent.iter().skip(1).map(|(_, delta)| delta).sum();
        distance / (span as f64 / 1e9)
    }
}

/// Where the fingers' `offset` shows: past an end, a stretch that grows
/// ever slower toward [`STRETCH`].
fn stretched(offset: f64, limit: f64) -> f64 {
    let limit = limit.max(0.0);
    let band = |over: f64| STRETCH * (1.0 - 1.0 / (over * STIFFNESS / STRETCH + 1.0));
    if offset < 0.0 {
        -band(-offset)
    } else if offset > limit {
        limit + band(offset - limit)
    } else {
        offset
    }
}

/// The fingers' offset that shows as `shown`: the inverse of
/// [`stretched`], so a touch on a stretch picks it up where it is.
fn unstretched(shown: f64, limit: f64) -> f64 {
    let limit = limit.max(0.0);
    let unband = |stretch: f64| {
        let part = (stretch / STRETCH).min(0.999);
        STRETCH / STIFFNESS * (1.0 / (1.0 - part) - 1.0)
    };
    if shown < 0.0 {
        -unband(-shown)
    } else if shown > limit {
        limit + unband(shown - limit)
    } else {
        shown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A move every 10 ms, as a touchpad reports them.
    const STEP: u64 = 10_000_000;

    /// Drags `kinetic` from `offset` by `moves` of `delta`, a step apart
    /// from time zero, and gives where the content shows.
    fn drag(kinetic: &mut Kinetic, offset: f64, delta: f64, moves: u64, limit: f64) -> f64 {
        (1..=moves).fold(offset, |at, step| kinetic.drag(at, delta, limit, step * STEP, true))
    }

    #[test]
    fn the_fingers_move_the_content_with_them_within_its_ends() {
        let mut kinetic = Kinetic::default();
        assert_eq!(drag(&mut kinetic, 100.0, 20.0, 5, 1_000.0), 200.0);
        assert!(kinetic.dragging());
        assert!(!kinetic.moving());
    }

    #[test]
    fn past_an_end_the_content_stretches_ever_less() {
        let mut kinetic = Kinetic::default();
        let first = drag(&mut kinetic, 0.0, -50.0, 1, 1_000.0);
        let second = kinetic.drag(first, -50.0, 1_000.0, 2 * STEP, true);
        assert!(first < 0.0 && first > -50.0, "a stretch moves less than the fingers: {first}");
        assert!(first - second < -first, "the second move stretches less than the first");
        let far = drag(&mut Kinetic::default(), 1_000.0, 500.0, 40, 1_000.0);
        assert!(far > 1_000.0 && far < 1_000.0 + STRETCH, "it never passes the furthest: {far}");
    }

    #[test]
    fn with_reduced_motion_the_content_stops_at_its_end() {
        let mut kinetic = Kinetic::default();
        let shown =
            (1..=5).fold(900.0, |at, step| kinetic.drag(at, 50.0, 1_000.0, step * STEP, false));
        assert_eq!(shown, 1_000.0);
    }

    #[test]
    fn a_flick_coasts_on_slowing_and_comes_to_rest_where_its_speed_takes_it() {
        let mut kinetic = Kinetic::default();
        // 20 px each 10 ms: 2,000 px a second.
        let offset = drag(&mut kinetic, 0.0, 20.0, 5, 100_000.0);
        let lifted = 5 * STEP;
        let coast = kinetic.release(offset, 100_000.0, lifted, |stop| stop).expect("a coast");
        let stop = offset + 2_000.0 * TIME_CONSTANT;
        assert!((coast.target - stop).abs() < 1e-9, "{} != {stop}", coast.target);
        let at = |ms: u64| kinetic.sample(lifted + ms * 1_000_000).expect("moving");
        let (early, later) = (at(50), at(100));
        assert!(early.value > offset && later.value > early.value);
        assert!(later.velocity < early.velocity, "a coast slows");
        let rest = at(5_000);
        assert!(rest.settled);
        assert_eq!(rest.value, coast.target);
    }

    #[test]
    fn a_slow_lift_rests_where_the_fingers_left_the_content() {
        let mut kinetic = Kinetic::default();
        let offset = drag(&mut kinetic, 0.0, 0.2, 5, 1_000.0);
        assert!(kinetic.release(offset, 1_000.0, 5 * STEP, |stop| stop).is_none());
        assert!(!kinetic.moving());
    }

    #[test]
    fn a_coast_toward_an_end_comes_to_rest_at_it() {
        let mut kinetic = Kinetic::default();
        let offset = drag(&mut kinetic, 800.0, 40.0, 5, 1_000.0);
        let coast = kinetic.release(offset, 1_000.0, 5 * STEP, |stop| stop).expect("a coast");
        assert_eq!(coast.target, 1_000.0);
        let rest = kinetic.sample(5 * STEP + 5_000_000_000).expect("moving");
        assert_eq!((rest.value, rest.settled), (1_000.0, true));
    }

    #[test]
    fn a_snap_moves_the_coast_s_stop_to_the_place_it_gives() {
        let mut kinetic = Kinetic::default();
        let offset = drag(&mut kinetic, 0.0, 20.0, 5, 100_000.0);
        let rows = |stop: f64| (stop / 24.0).round() * 24.0;
        let coast = kinetic.release(offset, 100_000.0, 5 * STEP, rows).expect("a coast");
        assert_eq!(coast.target % 24.0, 0.0);
    }

    #[test]
    fn a_stretch_springs_back_to_its_end_when_the_fingers_lift() {
        let mut kinetic = Kinetic::default();
        let offset = drag(&mut kinetic, 0.0, -30.0, 3, 1_000.0);
        assert!(offset < 0.0);
        let spring = kinetic.release(offset, 1_000.0, 3 * STEP, |stop| stop).expect("a spring");
        assert_eq!(spring.target, 0.0);
        let back = kinetic.sample(3 * STEP + 2_000_000_000).expect("moving");
        assert_eq!((back.value, back.settled), (0.0, true));
    }

    #[test]
    fn a_touch_stops_a_coast_where_it_is_then() {
        let mut kinetic = Kinetic::default();
        let offset = drag(&mut kinetic, 0.0, 20.0, 5, 100_000.0);
        let lifted = 5 * STEP;
        kinetic.release(offset, 100_000.0, lifted, |stop| stop);
        let then = lifted + 100_000_000;
        let expected = kinetic.sample(then).expect("moving").value;
        assert_eq!(kinetic.stop(then), Some(expected));
        assert!(!kinetic.moving());
        // The next drag picks the content up where the coast stopped.
        assert_eq!(kinetic.drag(expected, 5.0, 100_000.0, then + STEP, true), expected + 5.0);
    }

    #[test]
    fn fingers_held_go_on_from_where_the_content_was_moved_beneath_them() {
        let mut kinetic = Kinetic::default();
        let offset = drag(&mut kinetic, 100.0, 10.0, 2, 1_000.0);
        assert_eq!(offset, 120.0);
        kinetic.shift(-7.0);
        assert_eq!(kinetic.drag(offset - 7.0, 10.0, 1_000.0, 3 * STEP, true), 123.0);
        let mut lifted = Kinetic::default();
        lifted.shift(5.0);
        assert!(!lifted.dragging(), "no fingers to move");
    }

    #[test]
    fn a_touch_on_a_stretch_picks_it_up_where_it_shows() {
        for shown in [-80.0, -10.0, 1_010.0, 1_100.0] {
            let back = stretched(unstretched(shown, 1_000.0), 1_000.0);
            assert!((back - shown).abs() < 1e-6, "{shown} came back as {back}");
        }
    }
}
