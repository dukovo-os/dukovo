// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The corner of a screen that does something for the pointer that is pushed
//! into it: the top left one, or the top right one where the desktop's
//! language is written from the right (windowd.json(5), `windows.corner`).
//!
//! It is the outermost point of the corner alone, which the pointer stops at
//! when it is pushed there, and it has to stay for [`RESTS_NS`]: a pointer
//! that passes on its way to a menu, or to a screen that begins there, does
//! nothing. What is done is done once for each time the pointer comes. It has
//! to go [`AWAY`] points off before it can come again, or the hand that lies
//! on the mouse would do it over and over.
//!
//! A [`HotCorner`] knows none of the screens or of what stands in the way: it
//! is told both. A pointer that something stood in the way of at any time of
//! its stay, as a window that it drags, has to come again too: what the
//! person came for was something else.
//!
//! What the corner does is the desktop's (`desktop/corner.rs`).

use smithay::utils::{Logical, Point, Rectangle};

/// How long the pointer stays before the corner does anything, in
/// nanoseconds.
const RESTS_NS: u64 = 150_000_000;

/// How far from the corner the pointer goes before it can come again, in
/// points.
const AWAY: f64 = 40.0;

/// Where the pointer is to such a corner.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum HotCorner {
    /// In none, and what it did in one before is over.
    #[default]
    Away,
    /// In the one at `corner` since `since_ns`, on the monotonic clock.
    In { corner: Point<f64, Logical>, since_ns: u64 },
    /// It was in the one here, which did what it does or was not to, and did
    /// not go away since.
    Spent(Point<f64, Logical>),
}

/// The outermost point of the corner of the screen whose area is `screen`:
/// the top left one, or if `mirrored` the top right one.
fn corner_of(screen: Rectangle<i32, Logical>, mirrored: bool) -> Point<f64, Logical> {
    let along = if mirrored { screen.size.w - 1 } else { 0 };
    (screen.loc + Point::from((along, 0))).to_f64()
}

/// The corner of the first of `screens` that the pointer at `at` is in the
/// outermost point of, and that screen's place among them.
pub fn corner_at(
    screens: impl IntoIterator<Item = Rectangle<i32, Logical>>,
    mirrored: bool,
    at: Point<f64, Logical>,
) -> Option<(usize, Point<f64, Logical>)> {
    let corners = screens.into_iter().map(|screen| corner_of(screen, mirrored)).enumerate();
    let within = |along: f64| (0.0..1.0).contains(&along);
    corners.into_iter().find(|(_, corner)| within(at.x - corner.x) && within(at.y - corner.y))
}

impl HotCorner {
    /// The pointer is at `at` at `now_ns`, in the outermost point of
    /// `corner`, if of any. `free` says that nothing stands in the way of
    /// what the corner does.
    pub fn moved(
        &mut self,
        at: Point<f64, Logical>,
        corner: Option<Point<f64, Logical>>,
        free: bool,
        now_ns: u64,
    ) {
        let near = |to: Point<f64, Logical>| (at.x - to.x).hypot(at.y - to.y) < AWAY;
        *self = match (*self, corner) {
            (HotCorner::Spent(was), _) if near(was) => HotCorner::Spent(was),
            (_, None) => HotCorner::Away,
            (_, Some(corner)) if !free => HotCorner::Spent(corner),
            (HotCorner::In { corner: was, since_ns }, Some(corner)) if was == corner => {
                HotCorner::In { corner, since_ns }
            }
            (_, Some(corner)) => HotCorner::In { corner, since_ns: now_ns },
        };
    }

    /// When the pointer has stayed long enough, on the monotonic clock, if it
    /// is in a corner.
    pub fn due(&self) -> Option<u64> {
        let HotCorner::In { since_ns, .. } = self else { return None };
        Some(since_ns.saturating_add(RESTS_NS))
    }

    /// Whether the pointer has stayed long enough at `now_ns`: it is said
    /// once.
    pub fn rested(&mut self, now_ns: u64) -> bool {
        let rested = self.due().is_some_and(|due| due <= now_ns);
        if let (HotCorner::In { corner, .. }, true) = (*self, rested) {
            *self = HotCorner::Spent(corner);
        }
        rested
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: u64 = 7;
    const AT: Point<f64, Logical> = Point::new(0.0, 0.0);

    /// The pointer is at (`x`, `y`) at `now_ns`, with the corner at [`AT`].
    fn goes(corner: &mut HotCorner, (x, y): (f64, f64), free: bool, now_ns: u64) {
        let at = Point::from((x, y));
        corner.moved(at, (at == AT).then_some(AT), free, now_ns);
    }

    #[test]
    fn the_pointer_has_to_stay_for_150_ms_and_go_40_points_away_to_come_again() {
        let mut corner = HotCorner::default();
        goes(&mut corner, (0.0, 0.0), true, START);
        // Pushed further, it stays where it is.
        goes(&mut corner, (0.0, 0.0), true, START + 90);
        assert_eq!(corner.due(), Some(START + RESTS_NS));
        assert!(!corner.rested(START + RESTS_NS - 1));
        assert!(corner.rested(START + RESTS_NS) && !corner.rested(START + RESTS_NS));
        for near in [(0.0, 0.0), (28.0, 28.0), (0.0, 0.0), (39.0, 0.0), (0.0, 0.0)] {
            goes(&mut corner, near, true, 2 * RESTS_NS);
            assert_eq!(corner.due(), None, "{near:?}");
        }
        goes(&mut corner, (0.0, 40.0), true, 3 * RESTS_NS);
        goes(&mut corner, (0.0, 0.0), true, 3 * RESTS_NS);
        assert_eq!(corner.due(), Some(4 * RESTS_NS));
    }

    #[test]
    fn a_pointer_that_passes_starts_from_the_beginning() {
        let mut corner = HotCorner::default();
        goes(&mut corner, (0.0, 0.0), true, START);
        goes(&mut corner, (1.0, 0.0), true, START + 100);
        assert_eq!((corner, corner.due()), (HotCorner::Away, None));
        goes(&mut corner, (0.0, 0.0), true, START + 200);
        assert_eq!(corner.due(), Some(START + 200 + RESTS_NS));
    }

    #[test]
    fn a_pointer_that_something_stood_in_the_way_of_has_to_come_again() {
        let mut corner = HotCorner::default();
        goes(&mut corner, (0.0, 0.0), true, START);
        goes(&mut corner, (0.0, 0.0), false, START + 1);
        goes(&mut corner, (0.0, 0.0), true, START + 2);
        assert_eq!(corner.due(), None);
        goes(&mut corner, (60.0, 0.0), false, START + 3);
        goes(&mut corner, (0.0, 0.0), true, START + 4);
        assert_eq!(corner.due(), Some(START + 4 + RESTS_NS));
    }

    #[test]
    fn the_corner_is_the_top_left_one_of_each_screen_or_the_top_right_one() {
        let screen = |x: i32, w: i32| Rectangle::new((x, 0).into(), (w, 600).into());
        let screens = [screen(0, 800), screen(800, 1000)];
        let at = |mirrored: bool, x: f64, y: f64| {
            corner_at(screens, mirrored, (x, y).into()).map(|(screen, _)| screen)
        };
        assert_eq!([at(false, 0.0, 0.0), at(false, 0.5, 0.9)], [Some(0); 2]);
        assert_eq!([at(false, 1.0, 0.0), at(false, 0.0, 1.0)], [None; 2]);
        assert_eq!((at(false, 800.0, 0.0), at(false, 799.0, 0.0)), (Some(1), None));
        assert_eq!((at(true, 799.0, 0.0), at(true, 1799.0, 0.0)), (Some(0), Some(1)));
        assert_eq!((at(true, 0.0, 0.0), at(true, 798.9, 0.0)), (None, None));
    }
}
