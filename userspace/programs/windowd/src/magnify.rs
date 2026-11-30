// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where the magnifier looks (ADRs 0886 and 0894): the arithmetic of
//! its two shapes, with no screen and no drawing in it.
//!
//! As the whole screen, the magnifier shows a part of the screen, its
//! *view*, over all of it. The view is the screen's size divided by
//! the magnification, and moves to keep what the person works with in
//! it: the pointer, and the things a program or the reader point out.
//!
//! As a lens, it is a box around the pointer that shows the screen
//! enlarged about the pointer's tip: the point under the tip stays
//! where it is, and every other point is that many times further from
//! it. So what shows under the tip is what a press reaches.
//!
//! Places and sizes are a screen's own, in logical pixels from its top
//! left corner.

/// The least and the most the magnifier enlarges, in percent.
pub const PERCENT_LEAST: u32 = 100;
pub const PERCENT_MOST: u32 = 1600;

/// A rectangle: its left and top, its width and height.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Area {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Area {
    /// The rectangle of `width` by `height` at `x` and `y`.
    pub const fn new(x: f64, y: f64, width: f64, height: f64) -> Area {
        Area { x, y, width, height }
    }

    /// Whether `inner` lies wholly in this one.
    fn holds(&self, inner: &Area) -> bool {
        inner.x >= self.x
            && inner.y >= self.y
            && inner.x + inner.width <= self.x + self.width
            && inner.y + inner.height <= self.y + self.height
    }
}

/// The magnification one step from `percent`: `step` percent more if
/// `up`, or less, and never outside what the magnifier does.
pub fn stepped(percent: u32, step: u32, up: bool) -> u32 {
    let next = if up { percent.saturating_add(step) } else { percent.saturating_sub(step) };
    next.clamp(PERCENT_LEAST, PERCENT_MOST)
}

/// How the view follows the pointer (`magnifier.pointer`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pointer {
    /// The view moves when the pointer comes within an eighth of the
    /// view of its edge.
    #[default]
    Edge,
    /// The pointer is kept in the view's middle.
    Centered,
}

/// The part of the edge-following view the pointer may move in before
/// the view moves: all but this share of it at each side.
const EDGE_SHARE: f64 = 1.0 / 8.0;

/// The view of the magnifier as the whole screen: which part of a
/// screen shows, enlarged, over all of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// The screen's size.
    screen: (f64, f64),
    /// By how much it enlarges, in percent.
    percent: u32,
    /// The view's left and top.
    at: (f64, f64),
}

impl View {
    /// The view of a screen of `screen`'s size that enlarges nothing:
    /// all of the screen.
    pub fn of(screen: (f64, f64)) -> View {
        View { screen, percent: PERCENT_LEAST, at: (0.0, 0.0) }
    }

    /// The size of the screen the view is of.
    pub fn screen(&self) -> (f64, f64) {
        self.screen
    }

    /// By how much the view enlarges, as a factor.
    pub fn times(&self) -> f64 {
        f64::from(self.percent) / 100.0
    }

    /// The part of the screen that shows.
    pub fn area(&self) -> Area {
        let times = self.times();
        Area::new(self.at.0, self.at.1, self.screen.0 / times, self.screen.1 / times)
    }

    /// Moves the view's left and top to `at`, as near as the screen's
    /// edges let it. Returns whether the view moved.
    fn move_to(&mut self, at: (f64, f64)) -> bool {
        let area = self.area();
        let held = (
            at.0.clamp(0.0, (self.screen.0 - area.width).max(0.0)),
            at.1.clamp(0.0, (self.screen.1 - area.height).max(0.0)),
        );
        core::mem::replace(&mut self.at, held) != held
    }

    /// Enlarges by `percent` from now on, with the place `about` of
    /// the screen kept where it shows: under the pointer, what the
    /// person looks at stays under it. Returns whether the view
    /// changed.
    pub fn enlarge(&mut self, percent: u32, about: (f64, f64)) -> bool {
        let percent = percent.clamp(PERCENT_LEAST, PERCENT_MOST);
        if percent == self.percent {
            return false;
        }
        let shrink = f64::from(self.percent) / f64::from(percent);
        self.percent = percent;
        self.move_to((
            about.0 - (about.0 - self.at.0) * shrink,
            about.1 - (about.1 - self.at.1) * shrink,
        ));
        true
    }

    /// Follows the pointer to `pointer`. Returns whether the view
    /// moved.
    pub fn follow(&mut self, pointer: (f64, f64), how: Pointer) -> bool {
        let area = self.area();
        let at = match how {
            Pointer::Centered => (pointer.0 - area.width / 2.0, pointer.1 - area.height / 2.0),
            Pointer::Edge => {
                // The view moves as little as brings the pointer back
                // into its inner part.
                let along = |pointer: f64, at: f64, length: f64| {
                    let edge = length * EDGE_SHARE;
                    at.min(pointer - edge).max(pointer + edge - length)
                };
                (along(pointer.0, area.x, area.width), along(pointer.1, area.y, area.height))
            }
        };
        self.move_to(at)
    }

    /// Brings `thing` into the view: what has the keyboard, the text
    /// cursor, or what the reader reads. A thing that shows whole
    /// moves nothing; another is put in the view's middle, or with its
    /// left and top in the view when it is larger than the view.
    /// Returns whether the view moved.
    pub fn show(&mut self, thing: &Area) -> bool {
        let area = self.area();
        if area.holds(thing) {
            return false;
        }
        let along = |at: f64, length: f64, room: f64| {
            if length <= room { at - (room - length) / 2.0 } else { at }
        };
        self.move_to((
            along(thing.x, thing.width, area.width),
            along(thing.y, thing.height, area.height),
        ))
    }

    /// Where the place `at` of the screen shows on the magnified
    /// screen.
    #[cfg(test)]
    fn shown(&self, at: (f64, f64)) -> (f64, f64) {
        let times = self.times();
        ((at.0 - self.at.0) * times, (at.1 - self.at.1) * times)
    }
}

/// The least a lens is, and what it is unless set.
pub const LENS_LEAST: (f64, f64) = (160.0, 100.0);
pub const LENS_BUILT: (f64, f64) = (480.0, 300.0);

/// The lens's box on a screen of `screen`'s size with the pointer at
/// `pointer`: of `size`, no smaller than a lens may be and no larger
/// than the screen, around the pointer, and moved as little as keeps
/// it on the screen.
pub fn lens_box(pointer: (f64, f64), size: (f64, f64), screen: (f64, f64)) -> Area {
    let along = |pointer: f64, size: f64, least: f64, screen: f64| {
        let size = size.max(least).min(screen);
        ((pointer - size / 2.0).clamp(0.0, screen - size), size)
    };
    let (x, width) = along(pointer.0, size.0, LENS_LEAST.0, screen.0);
    let (y, height) = along(pointer.1, size.1, LENS_LEAST.1, screen.1);
    Area::new(x.floor(), y.floor(), width.floor(), height.floor())
}

/// How far up and to the left of where it would lie, in pixels, what
/// a screen shows is drawn for the magnifier, when it is drawn at
/// `scale` pixels to a point: for the whole screen's view, whose left
/// and top are `at`, the view's corner is the picture's.
pub fn view_shift(at: (f64, f64), scale: f64) -> (i32, i32) {
    ((at.0 * scale).round() as i32, (at.1 * scale).round() as i32)
}

/// As [`view_shift`], for a lens on a screen of `zoom` pixels to a
/// point with the pointer's tip at `tip`: the place under the tip
/// stays where it is, and every other is as many times further from
/// it as `scale` is of `zoom`.
pub fn lens_shift(tip: (f64, f64), zoom: f64, scale: f64) -> (i32, i32) {
    view_shift(tip, scale - zoom)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: (f64, f64) = (1280.0, 800.0);

    #[test]
    fn a_step_stays_within_what_the_magnifier_does() {
        assert_eq!(stepped(100, 100, true), 200);
        assert_eq!(stepped(200, 50, false), 150);
        assert_eq!(stepped(100, 100, false), 100);
        assert_eq!(stepped(1550, 100, true), 1600);
        assert_eq!(stepped(1600, 25, true), 1600);
    }

    #[test]
    fn a_view_that_enlarges_nothing_is_the_screen() {
        let view = View::of(SCREEN);
        assert_eq!(view.area(), Area::new(0.0, 0.0, 1280.0, 800.0));
        assert_eq!(view.shown((300.0, 200.0)), (300.0, 200.0));
    }

    #[test]
    fn enlarging_keeps_what_is_under_the_pointer_under_it() {
        let mut view = View::of(SCREEN);
        let pointer = (900.0, 300.0);
        assert!(view.enlarge(200, pointer));
        assert_eq!(view.area(), Area::new(450.0, 150.0, 640.0, 400.0));
        assert_eq!(view.shown(pointer), pointer);
        assert!(view.enlarge(400, pointer));
        assert_eq!(view.shown(pointer), pointer);
        // Out again, and the view is the screen.
        assert!(view.enlarge(100, pointer));
        assert_eq!(view.area(), Area::new(0.0, 0.0, 1280.0, 800.0));
        assert!(!view.enlarge(100, pointer));
        // No more than the most.
        assert!(view.enlarge(5000, pointer));
        assert_eq!(view.times(), 16.0);
    }

    #[test]
    fn the_view_never_leaves_the_screen() {
        let mut view = View::of(SCREEN);
        view.enlarge(200, (0.0, 0.0));
        assert_eq!(view.area(), Area::new(0.0, 0.0, 640.0, 400.0));
        view.follow((1279.0, 799.0), Pointer::Centered);
        assert_eq!(view.area(), Area::new(640.0, 400.0, 640.0, 400.0));
    }

    #[test]
    fn the_view_follows_the_pointer_at_its_edges() {
        let mut view = View::of(SCREEN);
        view.enlarge(200, (0.0, 0.0));
        // Within the inner part: the view stays.
        assert!(!view.follow((300.0, 200.0), Pointer::Edge));
        assert!(!view.follow((560.0, 350.0), Pointer::Edge));
        // An eighth of the view from its right edge is 560: a pointer
        // past it takes the view along by as much.
        assert!(view.follow((570.0, 200.0), Pointer::Edge));
        assert_eq!(view.area(), Area::new(10.0, 0.0, 640.0, 400.0));
        // And back at the left, where the screen's edge holds the view.
        assert!(view.follow((20.0, 200.0), Pointer::Edge));
        assert_eq!(view.area(), Area::new(0.0, 0.0, 640.0, 400.0));
        assert!(!view.follow((0.0, 0.0), Pointer::Edge));
    }

    #[test]
    fn the_view_keeps_the_pointer_in_its_middle_when_asked() {
        let mut view = View::of(SCREEN);
        view.enlarge(400, (0.0, 0.0));
        assert!(view.follow((640.0, 400.0), Pointer::Centered));
        assert_eq!(view.area(), Area::new(480.0, 300.0, 320.0, 200.0));
        assert_eq!(view.shown((640.0, 400.0)), (640.0, 400.0));
    }

    #[test]
    fn a_thing_is_brought_into_the_view() {
        let mut view = View::of(SCREEN);
        view.enlarge(200, (0.0, 0.0));
        // One that shows whole moves nothing.
        assert!(!view.show(&Area::new(100.0, 100.0, 200.0, 40.0)));
        // One outside is put in the middle.
        assert!(view.show(&Area::new(900.0, 600.0, 100.0, 40.0)));
        assert_eq!(view.area(), Area::new(630.0, 400.0, 640.0, 400.0));
        // One larger than the view shows from its left and top.
        assert!(view.show(&Area::new(200.0, 50.0, 900.0, 500.0)));
        assert_eq!(view.area(), Area::new(200.0, 50.0, 640.0, 400.0));
    }

    #[test]
    fn the_lens_is_around_the_pointer_and_on_the_screen() {
        assert_eq!(
            lens_box((690.0, 236.0), LENS_BUILT, SCREEN),
            Area::new(450.0, 86.0, 480.0, 300.0)
        );
        // At a corner the box is held on the screen.
        assert_eq!(lens_box((5.0, 790.0), LENS_BUILT, SCREEN), Area::new(0.0, 500.0, 480.0, 300.0));
        // No smaller than a lens may be, no larger than the screen.
        assert_eq!(
            lens_box((640.0, 400.0), (10.0, 10.0), SCREEN),
            Area::new(560.0, 350.0, 160.0, 100.0)
        );
        assert_eq!(
            lens_box((640.0, 400.0), (5000.0, 5000.0), SCREEN),
            Area::new(0.0, 0.0, 1280.0, 800.0)
        );
    }

    #[test]
    fn the_lens_enlarges_about_the_pointers_tip() {
        // At twice the size on a screen of one pixel to a point, the
        // place under the tip is drawn where it was, and a place 10 to
        // its right 20 to its right.
        let tip = (690.0, 236.0);
        let shift = lens_shift(tip, 1.0, 2.0);
        assert_eq!(shift, (690, 236));
        let shown = |place: (i32, i32)| (place.0 * 2 - shift.0, place.1 * 2 - shift.1);
        assert_eq!(shown((690, 236)), (690, 236));
        assert_eq!(shown((700, 230)), (710, 224));
        // On a screen of one and a half pixels to a point, four times
        // the size is six pixels to a point.
        let shift = lens_shift((100.0, 40.0), 1.5, 6.0);
        assert_eq!(shift, (450, 180));
        assert_eq!((100 * 6 - shift.0, 40 * 6 - shift.1), (150, 60));
    }

    #[test]
    fn the_view_s_corner_is_the_picture_s() {
        let mut view = View::of(SCREEN);
        view.enlarge(400, (900.0, 300.0));
        let area = view.area();
        let shift = view_shift((area.x, area.y), 4.0);
        assert_eq!(shift, (2700, 900));
        // The pointer's place, at four pixels to a point, less the
        // shift, is where the view shows it.
        assert_eq!((900 * 4 - shift.0, 300 * 4 - shift.1), (900, 300));
        assert_eq!(view.shown((900.0, 300.0)), (900.0, 300.0));
    }
}
