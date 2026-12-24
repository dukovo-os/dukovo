// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How far something that moves on the desktop is on its way ([`Way`]), and
//! where that has a window ([`Pose`]).
//!
//! What moves goes fast at first and slows down as it gets there. It starts
//! with the first frame that is drawn of it, and not when it was asked for:
//! a busy desktop shows all of the motion, only later. Fingers on a touchpad
//! may have hold of it instead, and then it is as far as they are.
//!
//! Where the person wants no motion (windowd.json(5), `look.motion`),
//! everything is in its new place at once, and the picture of how it was
//! fades out over that within [`CROSS_NS`].

use smithay::utils::{Logical, Point, Rectangle, Size};

/// How long how it was takes to fade out where nothing moves.
pub const CROSS_NS: u64 = 100_000_000;

/// How far along a motion's first frame shows it: what brought it about came
/// before that frame, and one with nothing of the motion in it would show
/// the person a frame late.
const LEAD_NS: u64 = 8_000_000;

/// How far something that moves is on its way.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Way {
    /// How long all of it takes.
    for_ns: u64,
    /// When it began, on the monotonic clock: [`LEAD_NS`] before its first
    /// frame, or not yet.
    since_ns: Option<u64>,
    /// How much of the time is over, or how far fingers have it, of 1.
    gone: f64,
    /// Whether fingers have hold of it.
    held: bool,
    /// Whether nothing moves, and how it was fades out instead.
    still: bool,
}

impl Way {
    /// One that takes `for_ns`, or for `still` as long as a cross-fade does.
    /// One that takes no time is over with its first frame.
    pub fn new(for_ns: u64, still: bool) -> Way {
        let for_ns = if still { for_ns.min(CROSS_NS) } else { for_ns };
        Way { for_ns, since_ns: None, gone: 0.0, held: false, still }
    }

    /// It is `now_ns`. Returns whether the end is reached.
    pub fn step(&mut self, now_ns: u64) -> bool {
        let since = *self.since_ns.get_or_insert(now_ns.saturating_sub(LEAD_NS));
        if self.held {
            return false;
        }
        let gone = now_ns.saturating_sub(since);
        self.gone = if gone < self.for_ns { gone as f64 / self.for_ns as f64 } else { 1.0 };
        self.gone >= 1.0
    }

    /// How much of the way is behind what moves, of 1.
    pub fn share(&self) -> f64 {
        match (self.still, self.held) {
            // Fingers move nothing where nothing moves: what they do counts
            // once they let go.
            (true, held) => {
                if held || self.since_ns.is_none() {
                    0.0
                } else {
                    1.0
                }
            }
            // They are followed as they go.
            (false, true) => self.gone,
            (false, false) => 1.0 - (1.0 - self.gone).powi(3),
        }
    }

    /// Whether the picture of how it was is to be taken: the first frame is
    /// not drawn yet, and shows it fade out.
    pub fn waits_for_picture(&self) -> bool {
        self.still && !self.held && self.since_ns.is_none() && self.for_ns > 0
    }

    /// How much of that picture shows, of 1, while it fades out.
    pub fn left_of_picture(&self) -> Option<f64> {
        (self.still && !self.held && self.since_ns.is_some()).then_some(1.0 - self.gone)
    }

    /// Whether anything is seen to move on it.
    pub fn moves(&self) -> bool {
        !self.still
    }

    /// Whether it goes on by itself: the clock takes it to its end.
    pub fn runs(&self) -> bool {
        !self.held
    }

    /// Fingers have hold of it, and have it at `share`, of 1.
    pub fn follow(&mut self, share: f64) {
        self.held = true;
        self.gone = if share.is_finite() { share.clamp(0.0, 1.0) } else { self.gone };
    }

    /// The way from here once the fingers let go: `on` to the end, or back to
    /// where it began, in what is left of the time.
    #[must_use]
    pub fn let_go(&self, on: bool) -> Way {
        let left = if on { 1.0 - self.gone } else { self.gone };
        Way::new((self.for_ns as f64 * left) as u64, self.still)
    }
}

/// What is `share` of the way from `from` to `to`: exactly `to` at the end.
pub fn between(from: f64, to: f64, share: f64) -> f64 {
    if share >= 1.0 { to } else { from + (to - from) * share }
}

/// Where a window's frame shows on the desktop, and how much of it does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    /// The rectangle that all of the frame fills.
    pub place: Rectangle<f64, Logical>,
    /// How much of it shows, of 1.
    pub strength: f64,
}

impl Pose {
    /// All of the frame `frame` in its own place.
    pub fn whole(frame: Rectangle<i32, Logical>) -> Pose {
        Pose { place: frame.to_f64(), strength: 1.0 }
    }

    /// The same with `strength` of it, of 1.
    #[must_use]
    pub fn at_strength(self, strength: f64) -> Pose {
        Pose { strength, ..self }
    }

    /// The same `by` further to the right and down.
    #[must_use]
    pub fn moved(self, by: impl Into<Point<f64, Logical>>) -> Pose {
        Pose { place: Rectangle::new(self.place.loc + by.into(), self.place.size), ..self }
    }

    /// What is `share` of the way from this to `to`.
    #[must_use]
    pub fn towards(self, to: Pose, share: f64) -> Pose {
        let along = |from: f64, to: f64| between(from, to, share);
        let (from, onto) = (self.place, to.place);
        Pose {
            place: Rectangle::new(
                (along(from.loc.x, onto.loc.x), along(from.loc.y, onto.loc.y)).into(),
                (along(from.size.w, onto.size.w), along(from.size.h, onto.size.h)).into(),
            ),
            strength: along(self.strength, to.strength),
        }
    }
}

/// The rectangle that something `size` large fills when it is made as large
/// as `within` lets it and keeps its shape, in the middle of that.
pub fn fitted(
    size: Size<i32, Logical>,
    within: Rectangle<i32, Logical>,
) -> Rectangle<f64, Logical> {
    let (size, within) = (size.to_f64(), within.to_f64());
    if size.w < 1.0 || size.h < 1.0 {
        return within;
    }
    let by = (within.size.w / size.w).min(within.size.h / size.h);
    let (width, height) = (size.w * by, size.h * by);
    let corner = (
        within.loc.x + (within.size.w - width) / 2.0,
        within.loc.y + (within.size.h - height) / 2.0,
    );
    Rectangle::new(corner.into(), (width, height).into())
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: u64 = 1_000_000;

    fn rect(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Logical> {
        Rectangle::new((x, y).into(), (w, h).into())
    }

    #[test]
    fn a_way_begins_with_its_first_frame_and_slows_down_towards_its_end() {
        let mut way = Way::new(200 * MS, false);
        assert_eq!(way.share(), 0.0);
        assert!(!way.step(1000 * MS));
        let first = way.share();
        assert!((0.0..0.13).contains(&first) && first > 0.0, "{first}");
        assert!(!way.step(1092 * MS));
        assert!((way.share() - 0.875).abs() < 1e-9, "{}", way.share());
        assert!(!way.step(1191 * MS));
        assert!(way.step(1192 * MS));
        assert_eq!(way.share(), 1.0);
    }

    #[test]
    fn a_way_that_takes_no_time_is_over_with_its_first_frame() {
        for still in [false, true] {
            let mut way = Way::new(0, still);
            assert!(!way.waits_for_picture());
            assert!(way.step(5));
            assert_eq!(way.share(), 1.0);
        }
    }

    #[test]
    fn where_nothing_moves_the_end_is_there_at_once_and_how_it_was_fades_for_100_ms() {
        let mut way = Way::new(200 * MS, true);
        assert_eq!((way.share(), way.waits_for_picture()), (0.0, true));
        assert_eq!(way.left_of_picture(), None);
        assert!(!way.step(1000 * MS));
        assert_eq!((way.share(), way.waits_for_picture()), (1.0, false));
        assert!(way.left_of_picture().is_some_and(|left| (0.9..1.0).contains(&left)));
        assert!(!way.step(1091 * MS));
        assert!(way.step(1092 * MS));
        assert_eq!(way.left_of_picture(), Some(0.0));
    }

    #[test]
    fn fingers_have_it_where_they_are_and_no_clock_moves_it() {
        let mut way = Way::new(200 * MS, false);
        way.follow(0.25);
        for now in [10 * MS, 5000 * MS] {
            assert!(!way.step(now));
            assert_eq!((way.share(), way.runs()), (0.25, false));
        }
        way.follow(7.0);
        assert_eq!(way.share(), 1.0);
        way.follow(-1.0);
        assert_eq!(way.share(), 0.0);
        way.follow(f64::NAN);
        assert_eq!(way.share(), 0.0);
    }

    #[test]
    fn what_the_fingers_let_go_of_takes_what_is_left_of_the_time() {
        let mut way = Way::new(200 * MS, false);
        way.follow(0.75);
        assert_eq!(way.let_go(true), Way::new(50 * MS, false));
        assert_eq!(way.let_go(false), Way::new(150 * MS, false));
    }

    #[test]
    fn where_nothing_moves_what_the_fingers_do_counts_once_they_let_go() {
        let mut way = Way::new(200 * MS, true);
        way.follow(0.5);
        assert!(!way.step(MS));
        assert_eq!(
            (way.share(), way.waits_for_picture(), way.left_of_picture()),
            (0.0, false, None)
        );
        let mut way = way.let_go(true);
        assert!(way.waits_for_picture());
        way.step(10 * MS);
        assert_eq!(way.share(), 1.0);
    }

    #[test]
    fn a_pose_goes_straight_to_the_next_and_ends_on_it_exactly() {
        let from = Pose::whole(rect(100, 100, 300, 200));
        let to = Pose { place: rect(0, 40, 30, 20).to_f64(), strength: 0.5 };
        let half = from.towards(to, 0.5);
        assert_eq!(half.place, Rectangle::new((50.0, 70.0).into(), (165.0, 110.0).into()));
        assert_eq!(half.strength, 0.75);
        assert_eq!((from.towards(to, 0.0), from.towards(to, 1.0)), (from, to));
    }

    #[test]
    fn a_frame_keeps_its_shape_in_the_middle_of_what_it_is_fitted_into() {
        let wide = fitted((400, 200).into(), rect(10, 20, 100, 100));
        assert_eq!(wide, rect(10, 45, 100, 50).to_f64());
        let high = fitted((200, 400).into(), rect(10, 20, 100, 100));
        assert_eq!(high, rect(35, 20, 50, 100).to_f64());
        // A smaller one is made larger, and one with no size fills it.
        assert_eq!(fitted((10, 10).into(), rect(0, 0, 40, 60)), rect(0, 10, 40, 40).to_f64());
        assert_eq!(fitted((0, 5).into(), rect(1, 2, 3, 4)), rect(1, 2, 3, 4).to_f64());
    }
}
