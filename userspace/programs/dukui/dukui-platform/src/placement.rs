// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where a popup goes: what an app asks of a popup's place, and the rule
//! a window server places it by (xdg-shell's `xdg_positioner`).
//!
//! A popup is placed against a rectangle of its parent, its anchor. The
//! popup hangs from a point of the anchor, [`Placement::anchor_edge`],
//! and lies from that point toward its [`Placement::gravity`]. Where the
//! popup would cross the screen's edge, the rule flips it to the anchor's
//! other side if it fits there whole, and then slides it back onto the
//! screen. The platform with no screen places popups by this rule, so a
//! test sees a popup where windowd would put it; windowd's own rule is
//! Smithay's `PositionerState::get_unconstrained_geometry`, which is where
//! to compare when the two disagree.

use crate::Size;

/// A rectangle in a window's points, which may reach outside the window:
/// a popup may lie above or left of its parent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Area {
    /// The left edge, from the window's left.
    pub x: i32,
    /// The top edge, from the window's top.
    pub y: i32,
    /// How wide.
    pub width: u32,
    /// How tall.
    pub height: u32,
}

impl Area {
    /// The right edge, from the window's left.
    fn right(self) -> i64 {
        i64::from(self.x) + i64::from(self.width)
    }

    /// The bottom edge, from the window's top.
    fn bottom(self) -> i64 {
        i64::from(self.y) + i64::from(self.height)
    }
}

/// Names a side or a corner of a rectangle, or its middle: the point of the anchor a popup hangs
/// from, or the way the popup lies from that point.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Edge {
    /// The middle: centered on the point, as a gravity.
    #[default]
    Middle,
    /// The top side's middle; upward, as a gravity.
    Top,
    /// The bottom side's middle; downward.
    Bottom,
    /// The left side's middle; leftward.
    Left,
    /// The right side's middle; rightward.
    Right,
    /// The top left corner; up and leftward.
    TopLeft,
    /// The bottom left corner; down and leftward.
    BottomLeft,
    /// The top right corner; up and rightward.
    TopRight,
    /// The bottom right corner; down and rightward.
    BottomRight,
}

impl Edge {
    /// The edge from its leaning on each axis: -1 for left or top, 1 for
    /// right or bottom, 0 for the middle.
    fn of(x: i8, y: i8) -> Edge {
        match (x.signum(), y.signum()) {
            (0, 0) => Edge::Middle,
            (0, -1) => Edge::Top,
            (0, _) => Edge::Bottom,
            (-1, 0) => Edge::Left,
            (_, 0) => Edge::Right,
            (-1, -1) => Edge::TopLeft,
            (-1, _) => Edge::BottomLeft,
            (_, -1) => Edge::TopRight,
            _ => Edge::BottomRight,
        }
    }

    /// Its leaning on the x axis: -1 left, 0 the middle, 1 right.
    pub fn x(self) -> i8 {
        match self {
            Edge::Left | Edge::TopLeft | Edge::BottomLeft => -1,
            Edge::Right | Edge::TopRight | Edge::BottomRight => 1,
            Edge::Middle | Edge::Top | Edge::Bottom => 0,
        }
    }

    /// Its leaning on the y axis: -1 up, 0 the middle, 1 down.
    pub fn y(self) -> i8 {
        match self {
            Edge::Top | Edge::TopLeft | Edge::TopRight => -1,
            Edge::Bottom | Edge::BottomLeft | Edge::BottomRight => 1,
            Edge::Middle | Edge::Left | Edge::Right => 0,
        }
    }

    /// The edge mirrored across the y axis: left for right.
    #[must_use]
    pub fn flipped_x(self) -> Edge {
        Edge::of(-self.x(), self.y())
    }

    /// The edge mirrored across the x axis: top for bottom.
    #[must_use]
    pub fn flipped_y(self) -> Edge {
        Edge::of(self.x(), -self.y())
    }
}

/// How far a popup's pixels reach past its size on each side, in points:
/// the room its shadow falls in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Around {
    /// Past its left edge.
    pub left: u32,
    /// Past its top edge.
    pub top: u32,
    /// Past its right edge.
    pub right: u32,
    /// Past its bottom edge.
    pub bottom: u32,
}

impl Around {
    /// `size` with this room around it: the size of the popup's frames, in
    /// points.
    #[must_use]
    pub fn of(self, size: Size) -> Size {
        Size {
            width: size.width.saturating_add(self.left).saturating_add(self.right),
            height: size.height.saturating_add(self.top).saturating_add(self.bottom),
        }
    }
}

/// Where a popup is to go against its parent, as `xdg_positioner` says
/// it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Placement {
    /// The rectangle of the parent it is placed against, in the parent's
    /// points: the control that opened it, or the point pressed for a
    /// context menu.
    pub anchor: Area,
    /// The popup's size in points.
    pub size: Size,
    /// The point of the anchor the popup hangs from.
    pub anchor_edge: Edge,
    /// The way the popup lies from that point: [`Edge::BottomRight`]
    /// puts its top left corner on the point.
    pub gravity: Edge,
    /// How far from that place it goes, in points, before the screen is
    /// thought of: a submenu's offset lines its first item up with the
    /// item that opened it.
    pub offset: (i32, i32),
    /// Whether it may flip to the anchor's other side where it would
    /// cross the screen's edge.
    pub flip: bool,
    /// Whether it may slide along the screen's edge to stay on it.
    pub slide: bool,
    /// How far its frames are larger than `size`. The window server places
    /// the popup by `size` alone, so what is around it may leave the screen,
    /// and gives the pointer there to what is behind. Every point of the
    /// popup's, such as the pointer's, is told from the corner of `size`.
    pub around: Around,
}

impl Placement {
    /// Where the popup goes with no screen's edge to keep within, in the
    /// parent's points.
    pub fn unconstrained(&self) -> Area {
        let Area { x, y, width, height } = self.anchor;
        let point = |start: i32, length: u32, leaning: i8| {
            i64::from(start) + i64::from(length) * i64::from(leaning + 1) / 2
        };
        let along = |point: i64, length: u32, leaning: i8| match leaning {
            -1 => point - i64::from(length),
            0 => point - i64::from(length) / 2,
            _ => point,
        };
        let left = along(point(x, width, self.anchor_edge.x()), self.size.width, self.gravity.x());
        let top = along(point(y, height, self.anchor_edge.y()), self.size.height, self.gravity.y());
        Area {
            x: clamped(left + i64::from(self.offset.0)),
            y: clamped(top + i64::from(self.offset.1)),
            width: self.size.width,
            height: self.size.height,
        }
    }

    /// Where the popup goes on a screen whose area, in the parent's
    /// points, is `screen`: flipped where it fits whole flipped, then
    /// slid back onto the screen, each where the placement lets it.
    pub fn place(&self, screen: Area) -> Area {
        let mut placement = *self;
        let mut place = placement.unconstrained();
        if self.flip && !fits_x(place, screen) {
            let flipped = Placement {
                anchor_edge: placement.anchor_edge.flipped_x(),
                gravity: placement.gravity.flipped_x(),
                ..placement
            };
            if fits_x(flipped.unconstrained(), screen) {
                placement = flipped;
                place = flipped.unconstrained();
            }
        }
        if self.flip && !fits_y(place, screen) {
            let flipped = Placement {
                anchor_edge: placement.anchor_edge.flipped_y(),
                gravity: placement.gravity.flipped_y(),
                ..placement
            };
            if fits_y(flipped.unconstrained(), screen) {
                place = flipped.unconstrained();
            }
        }
        if self.slide {
            place.x = slid(
                place.x,
                i64::from(screen.x) - i64::from(place.x),
                place.right() - screen.right(),
            );
            place.y = slid(
                place.y,
                i64::from(screen.y) - i64::from(place.y),
                place.bottom() - screen.bottom(),
            );
        }
        place
    }
}

/// Whether `place` is within `screen` across.
fn fits_x(place: Area, screen: Area) -> bool {
    place.x >= screen.x && place.right() <= screen.right()
}

/// Whether `place` is within `screen` down.
fn fits_y(place: Area, screen: Area) -> bool {
    place.y >= screen.y && place.bottom() <= screen.bottom()
}

/// A start slid back onto the screen: by what crosses its start edge
/// (`before`), or else by what crosses its end edge (`after`), but never
/// so far that its start crosses the start edge. A popup larger than the
/// screen keeps its start on it.
fn slid(start: i32, before: i64, after: i64) -> i32 {
    if before > 0 {
        clamped(i64::from(start) + before)
    } else if after > 0 {
        clamped(i64::from(start) - after.min(-before))
    } else {
        start
    }
}

/// A coordinate as the protocol's signed integer.
fn clamped(value: i64) -> i32 {
    i32::try_from(value).unwrap_or(if value < 0 { i32::MIN } else { i32::MAX })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Area = Area { x: 0, y: 0, width: 1000, height: 800 };

    fn below(x: i32, y: i32) -> Placement {
        Placement {
            anchor: Area { x, y, width: 100, height: 20 },
            size: Size { width: 200, height: 300 },
            anchor_edge: Edge::BottomLeft,
            gravity: Edge::BottomRight,
            offset: (0, 0),
            flip: true,
            slide: true,
            around: Around::default(),
        }
    }

    #[test]
    fn a_popup_hangs_from_its_anchor_s_point_toward_its_gravity() {
        let place = below(50, 40).unconstrained();
        assert_eq!(place, Area { x: 50, y: 60, width: 200, height: 300 });
        let above =
            Placement { anchor_edge: Edge::TopRight, gravity: Edge::TopLeft, ..below(50, 40) };
        assert_eq!(above.unconstrained(), Area { x: -50, y: -260, width: 200, height: 300 });
        let centered =
            Placement { anchor_edge: Edge::Middle, gravity: Edge::Middle, ..below(50, 40) };
        assert_eq!(centered.unconstrained(), Area { x: 0, y: -100, width: 200, height: 300 });
        let offset = Placement { offset: (5, -3), ..below(50, 40) };
        assert_eq!(offset.unconstrained(), Area { x: 55, y: 57, width: 200, height: 300 });
    }

    #[test]
    fn a_popup_that_fits_stays_where_it_was_asked_to_be() {
        assert_eq!(below(50, 40).place(SCREEN), below(50, 40).unconstrained());
    }

    #[test]
    fn a_popup_past_the_screen_s_bottom_flips_above_its_anchor() {
        let place = below(50, 600).place(SCREEN);
        assert_eq!(place, Area { x: 50, y: 300, width: 200, height: 300 });
    }

    #[test]
    fn a_popup_past_the_screen_s_right_flips_leftward_from_the_anchor_s_other_corner() {
        let place = below(850, 40).place(SCREEN);
        assert_eq!(place, Area { x: 750, y: 60, width: 200, height: 300 });
    }

    #[test]
    fn a_popup_that_fits_on_neither_side_slides_onto_the_screen() {
        // Too tall to fit above or below a mid-screen anchor.
        let tall = Placement { size: Size { width: 200, height: 500 }, ..below(50, 390) };
        let place = tall.place(SCREEN);
        assert_eq!(place, Area { x: 50, y: 300, width: 200, height: 500 });
        let stuck = Placement { slide: false, ..tall };
        assert_eq!(stuck.place(SCREEN), stuck.unconstrained());
    }

    #[test]
    fn a_popup_larger_than_the_screen_keeps_its_start_on_it() {
        let huge = Placement { size: Size { width: 200, height: 2000 }, ..below(50, 40) };
        assert_eq!(huge.place(SCREEN).y, 0);
    }

    #[test]
    fn a_popup_that_may_not_flip_slides_instead() {
        let place = Placement { flip: false, ..below(50, 600) }.place(SCREEN);
        assert_eq!(place, Area { x: 50, y: 500, width: 200, height: 300 });
    }

    #[test]
    fn edges_flip_on_one_axis_and_keep_the_other() {
        assert_eq!(Edge::TopLeft.flipped_x(), Edge::TopRight);
        assert_eq!(Edge::TopLeft.flipped_y(), Edge::BottomLeft);
        assert_eq!(Edge::Top.flipped_x(), Edge::Top);
        assert_eq!(Edge::Middle.flipped_y(), Edge::Middle);
        assert_eq!(Edge::Right.flipped_x(), Edge::Left);
    }
}
