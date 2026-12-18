// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! One finger moves the pointer, on libinput's measured curve: the
//! faster the finger, the farther a millimeter of it takes the pointer.
//!
//! The engine gives [`Motion`] the place of the finger that drives the
//! pointer at each frame, and gets back the step to take, in logical
//! pixels and in the millimeters the finger moved. Everything is in
//! millimeters and milliseconds, so that every touchpad feels the same.
//! When the pointer is too slow or too fast for a touchpad, look at
//! [`gain`] first, then at the speed setting ([`crate::Settings::speed`]).

use std::collections::VecDeque;

use crate::{MS, Place};

/// A 1000-counts-an-inch mouse's counts in a millimeter.
pub const COUNTS_PER_MM: f64 = 1000.0 / 25.4;

/// Logical pixels a millimeter of the finger moves the pointer at an
/// ordinary speed, between [`FINE_BELOW`] and [`STEADY_UNTIL`].
const BASE: f64 = 10.0;

/// The speed, in millimeters a second, under which the finger does fine
/// work and the pointer goes slower.
const FINE_BELOW: f64 = 7.0;

/// How much of [`BASE`] a finger that barely moves gets, so that it can
/// place the pointer to the pixel.
const FINE_FLOOR: f64 = 0.3;

/// The speed up to which [`BASE`] holds, in millimeters a second.
const STEADY_UNTIL: f64 = 130.0;

/// The speed from which the pointer goes as far as it will, in
/// millimeters a second: a flick across the pad.
const FASTEST_FROM: f64 = 520.0;

/// How many times [`BASE`] a millimeter of the fastest finger moves the
/// pointer, so that a flick crosses the screen.
const FASTEST_TIMES: f64 = 5.0;

/// The finger rests while it stays this near where it last moved the
/// pointer, in millimeters, along each axis: the tremor of a hand.
const TREMOR_MM: f64 = 0.2;

/// How many frames the speed is measured over.
const SPEED_FRAMES: usize = 3;

/// The shortest time a speed is measured over, so that frames the
/// kernel delivers together are not infinitely fast.
const SHORTEST_TIME_NS: u64 = MS;

/// How far one frame moves the pointer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Step {
    /// In logical pixels, right and down, after the curve.
    pub px: (f64, f64),
    /// In millimeters, before it.
    pub mm: (f64, f64),
}

/// The pointer's curve and the finger's recent places.
#[derive(Debug)]
pub struct Motion {
    /// How many times as far everything moves: 2 to the speed setting.
    times: f64,
    /// The last frames' times and places, oldest first.
    recent: VecDeque<(u64, Place)>,
    /// The last place that moved the pointer, once there is one.
    anchor: Option<Place>,
}

/// The logical pixels a millimeter of a finger that moves at `mm_per_s`
/// moves the pointer, at the speed setting 0.
#[must_use]
pub fn gain(mm_per_s: f64) -> f64 {
    if mm_per_s <= FINE_BELOW {
        BASE * (FINE_FLOOR + (1.0 - FINE_FLOOR) * mm_per_s / FINE_BELOW)
    } else if mm_per_s <= STEADY_UNTIL {
        BASE
    } else if mm_per_s < FASTEST_FROM {
        let along = (mm_per_s - STEADY_UNTIL) / (FASTEST_FROM - STEADY_UNTIL);
        BASE * (1.0 + (FASTEST_TIMES - 1.0) * along)
    } else {
        BASE * FASTEST_TIMES
    }
}

impl Motion {
    /// A pointer that moves 2 to the power `speed` times as far as the
    /// curve says.
    #[must_use]
    pub fn new(speed: f64) -> Motion {
        Motion { times: speed.exp2(), recent: VecDeque::new(), anchor: None }
    }

    /// Moves 2 to the power `speed` times as far from here on.
    pub fn set_speed(&mut self, speed: f64) {
        self.times = speed.exp2();
    }

    /// Forgets the finger's history and where it last moved the
    /// pointer: another finger drives now, and the pointer must not
    /// jump to it.
    pub fn restart(&mut self) {
        self.recent.clear();
        self.anchor = None;
    }

    /// The finger is at `at` at `time_ns`. Returns how far the pointer
    /// moves, unless the finger rests.
    pub fn moved(&mut self, time_ns: u64, at: Place) -> Option<Step> {
        let speed = self.speed(time_ns, at);
        self.recent.push_back((time_ns, at));
        if self.recent.len() > SPEED_FRAMES {
            self.recent.pop_front();
        }
        let Some(anchor) = self.anchor else {
            self.anchor = Some(at);
            return None;
        };
        let delta = at.minus(anchor);
        if delta.x.abs() <= TREMOR_MM && delta.y.abs() <= TREMOR_MM {
            return None;
        }
        self.anchor = Some(at);
        let scale = gain(speed) * self.times;
        Some(Step { px: (delta.x * scale, delta.y * scale), mm: (delta.x, delta.y) })
    }

    /// How fast the finger goes from the oldest frame kept to `at`, in
    /// millimeters a second; 0 with no frame kept.
    fn speed(&self, time_ns: u64, at: Place) -> f64 {
        let Some(&(since_ns, from)) = self.recent.front() else { return 0.0 };
        let elapsed_ns = time_ns.saturating_sub(since_ns).max(SHORTEST_TIME_NS);
        // Nanoseconds of a frame's span are far below f64's exact range.
        #[allow(clippy::cast_precision_loss)]
        let seconds = elapsed_ns as f64 / 1e9;
        at.minus(from).length() / seconds
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: f64, y: f64) -> Place {
        Place { x, y }
    }

    fn near(value: f64, expected: f64) {
        assert!((value - expected).abs() < 1e-9, "{value} is not {expected}");
    }

    #[test]
    fn the_curve_is_pinned_at_four_speeds() {
        near(gain(5.0), 8.0);
        near(gain(50.0), 10.0);
        near(gain(200.0), 10.0 * (1.0 + 4.0 * 70.0 / 390.0));
        near(gain(600.0), 50.0);
    }

    #[test]
    fn the_curve_is_continuous() {
        for edge in [7.0, 130.0, 520.0] {
            let (below, above) = (gain(edge - 1e-9), gain(edge + 1e-9));
            assert!((below - above).abs() < 1e-6, "a jump at {edge}");
        }
    }

    #[test]
    fn a_finger_that_barely_moves_moves_the_pointer_at_a_third() {
        near(gain(0.0), 3.0);
    }

    #[test]
    fn the_first_frame_is_the_anchor_and_moves_nothing() {
        let mut motion = Motion::new(0.0);
        assert_eq!(motion.moved(0, at(5.0, 5.0)), None);
    }

    #[test]
    fn a_finger_within_the_tremor_box_moves_nothing() {
        let mut motion = Motion::new(0.0);
        motion.moved(0, at(0.0, 0.0));
        assert_eq!(motion.moved(10 * MS, at(0.15, -0.15)), None);
    }

    #[test]
    fn a_finger_outside_the_tremor_box_moves_what_it_moved() {
        let mut motion = Motion::new(0.0);
        motion.moved(0, at(0.0, 0.0));
        // 0.25 mm in 10 ms is 25 mm/s: the steady 10 px a millimeter.
        let step = motion.moved(10 * MS, at(0.25, 0.0)).unwrap();
        near(step.mm.0, 0.25);
        near(step.mm.1, 0.0);
        near(step.px.0, 2.5);
    }

    #[test]
    fn a_creeping_finger_moves_the_pointer_every_third_frame() {
        let mut motion = Motion::new(0.0);
        let moved: Vec<bool> = (0..10_u32)
            .map(|frame| {
                let x = f64::from(frame) * 0.1;
                motion.moved(u64::from(frame) * 10 * MS, at(x, 0.0)).is_some()
            })
            .collect();
        let expected = [false, false, false, true, false, false, true, false, false, true];
        assert_eq!(moved, expected);
    }

    #[test]
    fn speed_setting_one_doubles_the_pointer() {
        let mut plain = Motion::new(0.0);
        let mut quick = Motion::new(1.0);
        for motion in [&mut plain, &mut quick] {
            motion.moved(0, at(0.0, 0.0));
        }
        let plain = plain.moved(10 * MS, at(1.0, 0.0)).unwrap();
        let quick = quick.moved(10 * MS, at(1.0, 0.0)).unwrap();
        near(quick.px.0, plain.px.0 * 2.0);
        near(quick.mm.0, plain.mm.0);
    }

    #[test]
    fn set_speed_changes_the_next_step() {
        let mut motion = Motion::new(0.0);
        motion.set_speed(-1.0);
        motion.moved(0, at(0.0, 0.0));
        let step = motion.moved(10 * MS, at(1.0, 0.0)).unwrap();
        near(step.px.0, 5.0);
    }

    #[test]
    fn restart_drops_the_anchor() {
        let mut motion = Motion::new(0.0);
        motion.moved(0, at(0.0, 0.0));
        motion.restart();
        assert_eq!(motion.moved(10 * MS, at(40.0, 30.0)), None);
        assert!(motion.moved(20 * MS, at(41.0, 30.0)).is_some());
    }

    #[test]
    fn frames_read_together_are_not_infinitely_fast() {
        let mut motion = Motion::new(0.0);
        motion.moved(0, at(0.0, 0.0));
        let step = motion.moved(0, at(1.0, 0.0)).unwrap();
        near(step.px.0, 50.0);
    }
}
