// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where a panel lies, from the size, the edges and the margins desktopd
//! gave it, and what it reserves.

use smithay::utils::{Logical, Point, Rectangle, Size};
use window_protocols::shell::{BLUR_WHOLE, Backdrop, Keyboard, LENGTH_MOST, edge};

use crate::windows::work::{self, Reserved};

/// The edges of a screen that a panel lies at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Edges {
    top: bool,
    bottom: bool,
    left: bool,
    right: bool,
}

/// One edge of a screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    /// The top.
    Top,
    /// The bottom.
    Bottom,
    /// The left.
    Left,
    /// The right.
    Right,
}

impl Edges {
    /// The edges of `bits`, or `None` if a bit names no edge.
    pub fn of(bits: u32) -> Option<Edges> {
        let has = |bit: u32| bits & bit != 0;
        let all = edge::TOP | edge::BOTTOM | edge::LEFT | edge::RIGHT;
        (bits & !all == 0).then_some(Edges {
            top: has(edge::TOP),
            bottom: has(edge::BOTTOM),
            left: has(edge::LEFT),
            right: has(edge::RIGHT),
        })
    }

    /// The one edge a surface at them lies along: the edge it is at
    /// alone, or together with both of those beside it.
    fn along(self) -> Option<Edge> {
        let Edges { top, bottom, left, right } = self;
        match (top, bottom, left, right) {
            (true, false, l, r) if l == r => Some(Edge::Top),
            (false, true, l, r) if l == r => Some(Edge::Bottom),
            (t, b, true, false) if t == b => Some(Edge::Left),
            (t, b, false, true) if t == b => Some(Edge::Right),
            _ => None,
        }
    }
}

/// What desktopd set of a panel: what is asked is `pending` until the
/// surface's next commit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wanted {
    /// Its size, where a length of 0 is from edge to edge.
    pub size: (u32, u32),
    /// The edges it lies at.
    pub edges: Edges,
    /// How far it keeps from the top, the right, the bottom and the left
    /// edge.
    pub margin: [i32; 4],
    /// How many rows or columns it reserves.
    pub reserve: u32,
    /// Whether it can have the keyboard.
    pub keyboard: Keyboard,
    /// How what lies behind it shows.
    pub backdrop: Backdrop,
    /// Whether it is told that the person is done with it.
    pub dismiss: bool,
    /// How much of the blur there is behind it, up to [`BLUR_WHOLE`].
    pub blur: u32,
    /// Whether it slides away while nobody needs it.
    pub hides: bool,
}

impl Default for Wanted {
    fn default() -> Wanted {
        Wanted {
            size: (0, 0),
            edges: Edges::default(),
            margin: [0; 4],
            reserve: 0,
            keyboard: Keyboard::None,
            backdrop: Backdrop::None,
            dismiss: false,
            blur: BLUR_WHOLE,
            hides: false,
        }
    }
}

/// One way across a room that begins at `from` and is `room` long: where
/// a panel of `length` lies that is at the `near` edge, the `far` one,
/// both or none and keeps `margins` from them, and how long it is there.
/// It is never longer than the room, nor shorter than a point.
fn along(
    (from, room): (i32, i32),
    length: u32,
    (near, far): (bool, bool),
    margins: (i32, i32),
) -> (i32, i32) {
    let room = room.max(0);
    let kept = |at: bool, margin: i32| if at { margin.clamp(0, room) } else { 0 };
    let (before, after) = (kept(near, margins.0), kept(far, margins.1));
    let free = (room - before - after).max(1);
    let length = match i32::try_from(length) {
        Ok(0) => free,
        Ok(length) => length.min(free),
        Err(_) => free,
    };
    let start = match (near, far) {
        (true, false) => before,
        (false, true) => room - after - length,
        _ => before + (free - length) / 2,
    };
    (from.saturating_add(start), length)
}

impl Wanted {
    /// Whether every length of 0 has both of its edges, and no length is
    /// more than a surface has.
    pub fn has_a_size(&self) -> bool {
        let fits = |length: u32, both: bool| length <= LENGTH_MOST && (length > 0 || both);
        let Edges { top, bottom, left, right } = self.edges;
        fits(self.size.0, left && right) && fits(self.size.1, top && bottom)
    }

    /// Where the panel lies in `room`.
    pub fn place_in(&self, room: Rectangle<i32, Logical>) -> Rectangle<i32, Logical> {
        let Edges { top, bottom, left, right } = self.edges;
        let [above, after, below, before] = self.margin;
        let (x, w) = along((room.loc.x, room.size.w), self.size.0, (left, right), (before, after));
        let (y, h) = along((room.loc.y, room.size.h), self.size.1, (top, bottom), (above, below));
        Rectangle::new((x, y).into(), (w, h).into())
    }

    /// Where the corner of the surface goes that is `drawn` as large as
    /// desktopd last drew it, for a panel that is to lie at `place`:
    /// against the edges it is at, and in the middle between two. While
    /// desktopd has yet to draw a new size the two differ.
    pub fn corner(
        &self,
        place: Rectangle<i32, Logical>,
        drawn: Size<i32, Logical>,
    ) -> Point<i32, Logical> {
        let Edges { top, bottom, left, right } = self.edges;
        let from = |(near, far): (bool, bool), spare: i32| match (near, far) {
            (true, false) => 0,
            (false, true) => spare,
            _ => spare / 2,
        };
        // A surface has no more rows and columns than a buffer.
        place.loc
            + Point::from((
                from((left, right), place.size.w.saturating_sub(drawn.w)),
                from((top, bottom), place.size.h.saturating_sub(drawn.h)),
            ))
    }

    /// The one edge the panel lies along, if it does.
    pub fn lies_along(&self) -> Option<Edge> {
        self.edges.along()
    }

    /// The edge the panel reserves rows or columns at, and how many, if
    /// it reserves any: one that slides away does not.
    pub fn reserves(&self) -> Option<(Edge, i32)> {
        let length = i32::try_from(self.reserve).unwrap_or(i32::MAX);
        self.lies_along().filter(|_| length > 0 && !self.hides).map(|edge| (edge, length))
    }
}

/// `reserved` and `length` more at `edge`, or as much of that as the
/// screen, whose area is `screen`, has room for: what was reserved before
/// keeps its place.
pub fn reserve(
    reserved: Reserved,
    (edge, length): (Edge, i32),
    screen: Rectangle<i32, Logical>,
) -> Reserved {
    let mut more = reserved.on(screen);
    let Reserved { top, bottom, left, right } = &mut more;
    let (at, across, room) = match edge {
        Edge::Top => (top, *bottom, screen.size.h),
        Edge::Bottom => (bottom, *top, screen.size.h),
        Edge::Left => (left, *right, screen.size.w),
        Edge::Right => (right, *left, screen.size.w),
    };
    let free = work::most_of(room) - *at - across;
    *at += length.clamp(0, free.max(0));
    more
}

#[cfg(test)]
mod tests {
    use super::*;

    fn room() -> Rectangle<i32, Logical> {
        place(100, 50, 1000, 600)
    }

    fn wanted(size: (u32, u32), edges: u32, margin: [i32; 4]) -> Wanted {
        Wanted { size, edges: Edges::of(edges).unwrap(), margin, ..Wanted::default() }
    }

    fn place(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Logical> {
        Rectangle::new((x, y).into(), (w, h).into())
    }

    #[test]
    fn a_panel_lies_at_its_edges_less_its_margins() {
        let bar = wanted((0, 48), edge::BOTTOM | edge::LEFT | edge::RIGHT, [0; 4]);
        assert_eq!(bar.place_in(room()), place(100, 602, 1000, 48));
        let corner = wanted((300, 200), edge::BOTTOM | edge::RIGHT, [9, 12, 8, 9]);
        assert_eq!(corner.place_in(room()), place(788, 442, 300, 200));
        let side = wanted((60, 0), edge::TOP | edge::BOTTOM | edge::LEFT, [10, 0, 20, 5]);
        assert_eq!(side.place_in(room()), place(105, 60, 60, 570));
    }

    #[test]
    fn a_panel_at_no_edge_or_at_two_across_is_in_the_middle() {
        assert_eq!(wanted((300, 200), 0, [7; 4]).place_in(room()), place(450, 250, 300, 200));
        let both = wanted((300, 20), edge::LEFT | edge::RIGHT | edge::TOP, [0; 4]);
        assert_eq!(both.place_in(room()), place(450, 50, 300, 20));
    }

    #[test]
    fn a_panel_is_never_larger_than_its_room_nor_smaller_than_a_point() {
        let large = wanted((16384, 16384), edge::TOP | edge::LEFT, [10; 4]);
        assert_eq!(large.place_in(room()), place(110, 60, 990, 590));
        let squeezed = wanted((0, 0), 15, [i32::MAX; 4]);
        let at = squeezed.place_in(room());
        assert_eq!((at.size.w, at.size.h), (1, 1));
        let nowhere = squeezed.place_in(Rectangle::default());
        assert_eq!((nowhere.size.w, nowhere.size.h), (1, 1));
        wanted((u32::MAX, 5), 15, [i32::MIN; 4]).place_in(room());
    }

    #[test]
    fn a_length_of_nothing_needs_both_of_its_edges() {
        assert!(wanted((0, 48), edge::LEFT | edge::RIGHT, [0; 4]).has_a_size());
        assert!(!wanted((0, 48), edge::LEFT, [0; 4]).has_a_size());
        assert!(!wanted((48, 0), edge::LEFT | edge::RIGHT, [0; 4]).has_a_size());
        assert!(wanted((16384, 1), 0, [0; 4]).has_a_size());
        assert!(!wanted((16385, 1), 0, [0; 4]).has_a_size());
    }

    #[test]
    fn an_old_size_stays_against_the_edges_of_the_new_place() {
        let menu = wanted((300, 400), edge::BOTTOM | edge::LEFT, [0; 4]);
        let at = menu.place_in(room());
        assert_eq!(menu.corner(at, (300, 100).into()), Point::from((100, 550)));
        assert_eq!(menu.corner(at, (300, 500).into()), Point::from((100, 150)));
        let middle = wanted((300, 400), 0, [0; 4]);
        assert_eq!(middle.corner(place(0, 0, 300, 400), (100, 100).into()), (100, 150).into());
    }

    #[test]
    fn only_a_panel_along_one_edge_reserves() {
        let reserves =
            |edges: u32| Wanted { reserve: 40, ..wanted((10, 10), edges, [0; 4]) }.reserves();
        assert_eq!(reserves(edge::TOP), Some((Edge::Top, 40)));
        assert_eq!(reserves(edge::BOTTOM | edge::LEFT | edge::RIGHT), Some((Edge::Bottom, 40)));
        assert_eq!(reserves(edge::LEFT | edge::TOP | edge::BOTTOM), Some((Edge::Left, 40)));
        assert_eq!(reserves(edge::RIGHT), Some((Edge::Right, 40)));
        for none in [0, edge::TOP | edge::LEFT, edge::TOP | edge::BOTTOM, 15] {
            assert_eq!(reserves(none), None, "{none}");
        }
        assert_eq!(wanted((10, 10), edge::TOP, [0; 4]).reserves(), None);
        let hides = Wanted { reserve: 40, hides: true, ..wanted((10, 10), edge::TOP, [0; 4]) };
        assert_eq!((hides.reserves(), hides.lies_along()), (None, Some(Edge::Top)));
        assert_eq!(Edges::of(16), None);
    }

    #[test]
    fn what_was_reserved_first_keeps_its_place_in_the_third_of_the_screen() {
        // A third of 600 rows is 200, and of 1000 columns 333.
        let first = reserve(Reserved::default(), (Edge::Bottom, 150), room());
        assert_eq!(first, Reserved { bottom: 150, ..Reserved::default() });
        let both = reserve(first, (Edge::Top, 100), room());
        assert_eq!(both, Reserved { top: 50, bottom: 150, ..Reserved::default() });
        assert_eq!(reserve(both, (Edge::Bottom, 1), room()), both);
        let side = reserve(both, (Edge::Right, i32::MAX), room());
        assert_eq!(side.right, 333);
        assert_eq!(side.within(room()), place(100, 100, 667, 400));
    }
}
