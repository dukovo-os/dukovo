// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How a picture is looked at in the window of a preview: how large, which
//! part of it and turned how far.
//!
//! All of it is in points, and a picture at 100 percent has a point for each
//! of the file's pixels. What stays while the window changes is the point of
//! the picture that is in the middle of the window.

use dukui::layout::{Point, Rect, Size, Vector};

/// The largest a pixel of the file is drawn, in points.
const MOST: f64 = 16.0;
/// How far a picture grows by one step of the keys.
pub(super) const STEP: f64 = 1.25;

/// How large a picture is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Scale {
    /// Whole, and never larger than 100 percent.
    #[default]
    Fits,
    /// This many points for a pixel, and never whole.
    Of(f64),
}

/// How a picture is looked at.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sight {
    scale: Scale,
    /// Where the middle of the window is on the picture as it is turned, in
    /// its pixels from its middle.
    middle: (f64, f64),
    /// How many quarters it is turned to the right.
    turns: u8,
}

impl Sight {
    /// How many quarters the picture is turned to the right, from 0 to 3.
    #[must_use]
    pub fn turns(self) -> u8 {
        self.turns
    }

    /// Whether the picture is larger than the window lets it be seen whole.
    #[must_use]
    pub fn is_large(self) -> bool {
        self.scale != Scale::Fits
    }

    /// How many points a pixel of a picture of the size `full` has in
    /// `room`.
    #[must_use]
    pub fn scale(self, full: Size, room: Size) -> f64 {
        match self.scale {
            Scale::Fits => fits(self.turned(full), room),
            Scale::Of(scale) => scale,
        }
    }

    /// Where a picture of the size `full`, as it is turned, is drawn in
    /// `room`.
    #[must_use]
    pub fn place(self, full: Size, room: Size) -> Rect {
        let scale = self.scale(full, room);
        let full = self.turned(full);
        let along = |full: f64, room: f64, middle: f64| {
            let size = full * scale;
            let start = if size <= room {
                (room - size) / 2.0
            } else {
                // Its edge is no further in than that of the window.
                (room / 2.0 - (full / 2.0 + middle) * scale).clamp(room - size, 0.0)
            };
            (start, size)
        };
        let (left, width) = along(full.width, room.width, self.middle.0);
        let (top, height) = along(full.height, room.height, self.middle.1);
        Rect::new(Point::new(left, top), Size::new(width, height))
    }

    /// Grows by `factor`, or shrinks, around the point `at` of the window,
    /// or its middle: what is there stays there.
    #[must_use]
    pub fn zoomed(self, factor: f64, at: Option<Point>, full: Size, room: Size) -> Sight {
        let scale = self.scale(full, room) * factor;
        self.scaled(scale, at, full, room)
    }

    /// At 100 percent, or whole again where it is that already or larger.
    #[must_use]
    pub fn toggled(self, at: Point, full: Size, room: Size) -> Sight {
        if self.is_large() { self.whole() } else { self.full(Some(at), full, room) }
    }

    /// At 100 percent, with what is at the point `at` where it is.
    #[must_use]
    pub fn full(self, at: Option<Point>, full: Size, room: Size) -> Sight {
        self.scaled(1.0, at, full, room)
    }

    /// Whole, turned as it is.
    #[must_use]
    pub fn whole(self) -> Sight {
        Sight { turns: self.turns, ..Sight::default() }
    }

    /// Moved by `by` with the pointer.
    #[must_use]
    pub fn moved(self, by: Vector, full: Size, room: Size) -> Sight {
        let place = self.place(full, room);
        let corner = Point::new(place.left() + by.x, place.top() + by.y);
        self.with_corner(corner, self.scale(full, room), full, room)
    }

    /// Turned by `quarters` to the right, and whole.
    #[must_use]
    pub fn turned_by(self, quarters: i8) -> Sight {
        let turns = (i16::from(self.turns) + i16::from(quarters)).rem_euclid(4);
        Sight { turns: u8::try_from(turns).unwrap_or(0), ..Sight::default() }
    }

    fn scaled(self, scale: f64, at: Option<Point>, full: Size, room: Size) -> Sight {
        let least = fits(self.turned(full), room);
        // A small picture is whole at 100 percent and can still grow.
        if scale <= least * 1.001 {
            return self.whole();
        }
        let scale = scale.min(MOST);
        let at = at.unwrap_or(Point::new(room.width / 2.0, room.height / 2.0));
        let (before, was) = (self.place(full, room), self.scale(full, room));
        let share = scale / was;
        let corner =
            Point::new(at.x - (at.x - before.left()) * share, at.y - (at.y - before.top()) * share);
        Sight { scale: Scale::Of(scale), ..self }.with_corner(corner, scale, full, room)
    }

    /// With the corner of the picture at `corner`, or as near as it may be.
    fn with_corner(self, corner: Point, scale: f64, full: Size, room: Size) -> Sight {
        let turned = self.turned(full);
        let middle = |corner: f64, full: f64, room: f64| {
            let most = ((full * scale - room) / 2.0 / scale).max(0.0);
            ((room / 2.0 - corner) / scale - full / 2.0).clamp(-most, most)
        };
        let middle = (
            middle(corner.x, turned.width, room.width),
            middle(corner.y, turned.height, room.height),
        );
        Sight { middle, ..self }
    }

    /// The size of a picture of the size `full` as it is turned.
    #[must_use]
    pub fn turned(self, full: Size) -> Size {
        if self.turns % 2 == 1 { Size::new(full.height, full.width) } else { full }
    }
}

/// How many points a pixel has of a picture that is seen whole.
fn fits(full: Size, room: Size) -> f64 {
    let along = |room: f64, full: f64| room.max(1.0) / full.max(1.0);
    along(room.width, full.width).min(along(room.height, full.height)).min(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULL: Size = Size::new(4000.0, 3000.0);
    const ROOM: Size = Size::new(800.0, 500.0);

    /// The point of the picture that is drawn at `at`, in its pixels.
    fn under(sight: Sight, at: Point) -> (f64, f64) {
        let (place, scale) = (sight.place(FULL, ROOM), sight.scale(FULL, ROOM));
        ((at.x - place.left()) / scale, (at.y - place.top()) / scale)
    }

    fn near(one: (f64, f64), other: (f64, f64)) -> bool {
        (one.0 - other.0).abs() < 0.01 && (one.1 - other.1).abs() < 0.01
    }

    #[test]
    fn a_picture_is_whole_at_first_in_the_middle_and_never_blown_up() {
        let place = Sight::default().place(FULL, ROOM);
        assert_eq!((place.width(), place.height()), (ROOM.height * 4.0 / 3.0, ROOM.height));
        assert!((place.left() - (800.0 - place.width()) / 2.0).abs() < 0.01);
        let small = Sight::default().place(Size::new(40.0, 20.0), ROOM);
        assert_eq!(small, Rect::new(Point::new(380.0, 240.0), Size::new(40.0, 20.0)));
    }

    #[test]
    fn what_is_under_the_pointer_stays_there_as_it_grows_and_shrinks() {
        let at = Point::new(300.0, 200.0);
        let there = under(Sight::default(), at);
        let mut sight = Sight::default().full(Some(at), FULL, ROOM);
        for _ in 0..12 {
            sight = sight.zoomed(STEP, Some(at), FULL, ROOM);
            assert!(near(under(sight, at), there), "{:?} is not {there:?}", under(sight, at));
        }
        let near_the_end = sight.zoomed(1.0 / STEP, Some(at), FULL, ROOM);
        assert!(near(under(near_the_end, at), there));
        for _ in 0..21 {
            sight = sight.zoomed(1.0 / STEP, Some(at), FULL, ROOM);
        }
        assert_eq!(sight, Sight::default());
    }

    #[test]
    fn it_grows_no_further_than_its_pixels_can_be_told_apart() {
        let mut sight = Sight::default();
        for _ in 0..100 {
            sight = sight.zoomed(STEP, None, FULL, ROOM);
        }
        assert_eq!(sight.scale(FULL, ROOM), MOST);
    }

    #[test]
    fn a_large_one_follows_the_pointer_to_its_edges_and_no_further() {
        let sight = Sight::default().full(None, FULL, ROOM);
        assert_eq!(sight.scale(FULL, ROOM), 1.0);
        let moved = sight.moved(Vector::new(-30.0, 40.0), FULL, ROOM);
        let (before, after) = (sight.place(FULL, ROOM), moved.place(FULL, ROOM));
        assert_eq!((after.left() - before.left(), after.top() - before.top()), (-30.0, 40.0));
        let far = moved.moved(Vector::new(9_000.0, 9_000.0), FULL, ROOM);
        assert_eq!(far.place(FULL, ROOM).origin, Point::new(0.0, 0.0));
        let back = far.moved(Vector::new(-10.0, 0.0), FULL, ROOM);
        assert_eq!(back.place(FULL, ROOM).left(), -10.0, "it begins to move at once");
    }

    #[test]
    fn a_turned_one_is_whole_the_other_way() {
        let sight = Sight::default().turned_by(1);
        let place = sight.place(FULL, ROOM);
        assert_eq!((place.width(), place.height()), (375.0, 500.0));
        assert_eq!(sight.turned_by(-2).turns(), 3);
        assert_eq!(sight.turned_by(3).turns(), 0);
    }

    #[test]
    fn a_double_press_goes_to_full_size_there_and_back() {
        let at = Point::new(500.0, 100.0);
        let there = under(Sight::default(), at);
        let full = Sight::default().toggled(at, FULL, ROOM);
        assert_eq!(full.scale(FULL, ROOM), 1.0);
        assert!(near(under(full, at), there));
        assert_eq!(full.toggled(at, FULL, ROOM), Sight::default());
    }
}
