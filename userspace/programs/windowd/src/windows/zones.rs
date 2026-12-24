// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The zones of a screen a window snaps to (ADR 0727).
//!
//! A screen has a left and a right side, and each side an upper and a
//! lower part: a window snaps to a side, a half of the screen, or to
//! a part of one, a quarter. It also has three columns, its thirds.
//! Where the sides meet, where each side's parts do and where the
//! columns do are the screen's splits: in the middle, and a third and
//! two thirds of the way across, until a layout or a drag of an edge
//! two snapped windows share moves them. Which zones make up a layout
//! is [`super::layouts`]'s to say.

use smithay::utils::{Logical, Point, Rectangle};
use window_frame::Edge;

/// A side of a screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// The left.
    Left,
    /// The right.
    Right,
}

/// A part of a side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    /// The upper.
    Upper,
    /// The lower.
    Lower,
}

/// A column of the three a screen divides into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// The left one.
    Left,
    /// The middle one.
    Middle,
    /// The right one.
    Right,
}

/// A place across the screen where two zones meet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Divider {
    /// Where the two sides meet.
    Sides,
    /// Where the left column meets the middle one.
    First,
    /// Where the middle column meets the right one.
    Second,
}

/// A zone of a screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zone {
    /// A side, from the top to the bottom.
    Half(Side),
    /// A part of a side.
    Quarter(Side, Level),
    /// A column from the top to the bottom.
    Third(Place),
}

impl Zone {
    /// The nine zones, the halves first: for a test that looks at each.
    #[cfg(test)]
    pub const ALL: [Zone; 9] = [
        Zone::Half(Side::Left),
        Zone::Half(Side::Right),
        Zone::Quarter(Side::Left, Level::Upper),
        Zone::Quarter(Side::Right, Level::Upper),
        Zone::Quarter(Side::Left, Level::Lower),
        Zone::Quarter(Side::Right, Level::Lower),
        Zone::Third(Place::Left),
        Zone::Third(Place::Middle),
        Zone::Third(Place::Right),
    ];

    /// The side it is on, which a column has none of.
    pub fn side(self) -> Option<Side> {
        match self {
            Zone::Half(side) | Zone::Quarter(side, _) => Some(side),
            Zone::Third(_) => None,
        }
    }

    /// The edges or the corner of a window snapped to it that lie
    /// along the splits: where the zone meets the others. The middle
    /// column meets one at each side.
    pub fn inner(self) -> &'static [Edge] {
        match self {
            Zone::Half(Side::Left) | Zone::Third(Place::Left) => &[Edge::Right],
            Zone::Half(Side::Right) | Zone::Third(Place::Right) => &[Edge::Left],
            Zone::Third(Place::Middle) => &[Edge::Left, Edge::Right],
            Zone::Quarter(Side::Left, Level::Upper) => &[Edge::BottomRight],
            Zone::Quarter(Side::Left, Level::Lower) => &[Edge::TopRight],
            Zone::Quarter(Side::Right, Level::Upper) => &[Edge::BottomLeft],
            Zone::Quarter(Side::Right, Level::Lower) => &[Edge::TopLeft],
        }
    }

    /// Whether every side `edge` names of a window snapped to it lies
    /// along a split.
    pub fn meets_at(self, edge: Edge) -> bool {
        let sides = |edge: Edge| [edge.left(), edge.right(), edge.top(), edge.bottom()];
        let inner = self.inner().iter().fold([false; 4], |found, edge| {
            let lies = sides(*edge);
            core::array::from_fn(|side| found[side] || lies[side])
        });
        sides(edge).into_iter().zip(inner).all(|(named, lies)| lies || !named)
    }

    /// The divider that the left or right side `edge` names of a window
    /// snapped to it lies along.
    pub fn divider(self, edge: Edge) -> Divider {
        match self {
            Zone::Half(_) | Zone::Quarter(..) => Divider::Sides,
            Zone::Third(Place::Left) => Divider::First,
            Zone::Third(Place::Middle) if edge.left() => Divider::First,
            Zone::Third(Place::Middle | Place::Right) => Divider::Second,
        }
    }

    /// Whether one of its sides lies along `divider`.
    pub fn lies_on(self, divider: Divider) -> bool {
        match divider {
            Divider::Sides => self.side().is_some(),
            Divider::First => matches!(self, Zone::Third(Place::Left | Place::Middle)),
            Divider::Second => matches!(self, Zone::Third(Place::Middle | Place::Right)),
        }
    }

    /// The edge or the corner of a window snapped to it that moves when
    /// `divider` does: the one a resize holds while its program lags.
    pub fn moved_edge(self, divider: Divider) -> Edge {
        match (self, divider) {
            (Zone::Third(Place::Middle), Divider::First) => Edge::Left,
            _ => self.inner()[self.inner().len() - 1],
        }
    }

    /// Which edges of the screen it lies against: left, right, top and
    /// bottom.
    pub fn against(self) -> [bool; 4] {
        match self {
            Zone::Half(side) => [side == Side::Left, side == Side::Right, true, true],
            Zone::Quarter(side, level) => [
                side == Side::Left,
                side == Side::Right,
                level == Level::Upper,
                level == Level::Lower,
            ],
            Zone::Third(place) => [place == Place::Left, place == Place::Right, true, true],
        }
    }
}

/// The one part in this many of a screen's side that a split is told
/// in.
pub(super) const WHOLE: i64 = 1 << 16;

/// The least and the most of a screen a split leaves on one side: an
/// eighth and seven.
const LEAST: i64 = WHOLE / 8;

/// A screen whose width and height are the whole a split is told in,
/// on which shares are compared and told.
pub(super) fn unit() -> Rectangle<i32, Logical> {
    Rectangle::from_size((WHOLE as i32, WHOLE as i32).into())
}

/// Where a screen's zones meet, each as a share of the screen's width
/// or height.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Splits {
    /// How far across the sides meet.
    across: i64,
    /// How far down the left side's parts meet.
    left: i64,
    /// How far down the right side's do.
    right: i64,
    /// How far across the three columns meet.
    columns: [i64; 2],
}

impl Default for Splits {
    fn default() -> Splits {
        let columns = [share(1, 3), share(2, 3)];
        Splits { across: WHOLE / 2, left: WHOLE / 2, right: WHOLE / 2, columns }
    }
}

impl Splits {
    /// The shares the splits are: how far across the sides meet, and
    /// how far down the left side's parts and the right side's do, each
    /// in parts of 65536.
    pub fn shares(self) -> [i64; 3] {
        [self.across, self.left, self.right]
    }

    /// The splits of the shares `[across, left, right]`, if each
    /// leaves an eighth on either side of it, as a split does.
    pub fn of_shares([across, left, right]: [i64; 3]) -> Option<Splits> {
        let may = |share: i64| (LEAST..=WHOLE - LEAST).contains(&share);
        (may(across) && may(left) && may(right)).then(|| {
            let columns = Splits::default().columns;
            Splits { across, left, right, columns }
        })
    }

    /// How far across the columns meet, each in parts of 65536.
    pub fn columns(self) -> [i64; 2] {
        self.columns
    }

    /// The splits with the columns meeting at `columns`, if each column
    /// is an eighth wide at least.
    pub fn with_columns(self, columns @ [first, second]: [i64; 2]) -> Option<Splits> {
        let may = first >= LEAST && second - first >= LEAST && WHOLE - second >= LEAST;
        may.then_some(Splits { columns, ..self })
    }

    /// The column of `screen` that `divider` is at.
    fn column(self, screen: Rectangle<i32, Logical>, divider: Divider) -> i32 {
        let across = match divider {
            Divider::Sides => self.across,
            Divider::First => self.columns[0],
            Divider::Second => self.columns[1],
        };
        screen.loc.x + (i64::from(screen.size.w) * across / WHOLE) as i32
    }

    /// The row of `screen` the parts of `side` meet at.
    fn row(self, screen: Rectangle<i32, Logical>, side: Side) -> i32 {
        let down = if side == Side::Left { self.left } else { self.right };
        screen.loc.y + (i64::from(screen.size.h) * down / WHOLE) as i32
    }

    /// The column of `screen` that `divider` is at, and the row the
    /// parts of `side` meet at.
    pub fn meet(
        self,
        screen: Rectangle<i32, Logical>,
        divider: Divider,
        side: Side,
    ) -> Point<i32, Logical> {
        Point::from((self.column(screen, divider), self.row(screen, side)))
    }

    /// The area `zone` has of a screen whose area is `screen`.
    pub fn area(self, screen: Rectangle<i32, Logical>, zone: Zone) -> Rectangle<i32, Logical> {
        let (left, right) = (screen.loc.x, screen.loc.x + screen.size.w);
        let (top, bottom) = (screen.loc.y, screen.loc.y + screen.size.h);
        let column = |divider| self.column(screen, divider);
        let (from, to) = match zone {
            Zone::Half(Side::Left) | Zone::Quarter(Side::Left, _) => (left, column(Divider::Sides)),
            Zone::Half(Side::Right) | Zone::Quarter(Side::Right, _) => {
                (column(Divider::Sides), right)
            }
            Zone::Third(Place::Left) => (left, column(Divider::First)),
            Zone::Third(Place::Middle) => (column(Divider::First), column(Divider::Second)),
            Zone::Third(Place::Right) => (column(Divider::Second), right),
        };
        let (above, below) = match zone {
            Zone::Half(_) | Zone::Third(_) => (top, bottom),
            Zone::Quarter(side, Level::Upper) => (top, self.row(screen, side)),
            Zone::Quarter(side, Level::Lower) => (self.row(screen, side), bottom),
        };
        Rectangle::new(Point::from((from, above)), (to - from, below - above).into())
    }

    /// Whether `one` and `other` have a place in common.
    pub fn overlaps(self, one: Zone, other: Zone) -> bool {
        self.area(unit(), one).overlaps(self.area(unit(), other))
    }

    /// Of the zones of `layout`, those none of `taken` has a place in.
    pub fn free(self, layout: &[Zone], taken: &[Zone]) -> Vec<Zone> {
        let free = |zone: &&Zone| taken.iter().all(|taken| !self.overlaps(*taken, **zone));
        layout.iter().filter(free).copied().collect()
    }

    /// Has `divider` of a screen whose area is `screen` be at the column
    /// `x`, or as near to it as leaves each side of it an eighth.
    pub fn move_divider(&mut self, screen: Rectangle<i32, Logical>, divider: Divider, x: i32) {
        let to = share(x - screen.loc.x, screen.size.w);
        let [first, second] = self.columns;
        match divider {
            Divider::Sides => self.across = to,
            Divider::First => self.columns[0] = to.min(second - LEAST),
            Divider::Second => self.columns[1] = to.max(first + LEAST),
        }
    }

    /// Has the parts of `side` of such a screen meet at the row `y`,
    /// or as near to it as leaves each part an eighth.
    pub fn meet_down(&mut self, screen: Rectangle<i32, Logical>, side: Side, y: i32) {
        let down = share(y - screen.loc.y, screen.size.h);
        match side {
            Side::Left => self.left = down,
            Side::Right => self.right = down,
        }
    }
}

/// `part` of `whole` as a split, held to what a split may be. Rounded
/// up, so that the split is at `part` again for the same `whole`.
fn share(part: i32, whole: i32) -> i64 {
    let whole = i64::from(whole.max(1));
    let share = (i64::from(part) * WHOLE + whole - 1).div_euclid(whole);
    share.clamp(LEAST, WHOLE - LEAST)
}

/// What a window fills of its screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fills {
    /// What its program chose, where the person put it.
    Nothing,
    /// A zone.
    Zone(Zone),
    /// All of it, under a title bar: the window is maximized.
    All,
    /// All of it, with no frame: the window is full screen.
    Screen,
}

/// An arrow key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arrow {
    /// Left.
    Left,
    /// Right.
    Right,
    /// Up.
    Up,
    /// Down.
    Down,
}

/// What Super with an arrow has a window do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Then {
    /// Fill this.
    Fill(Fills),
    /// Go off the screens, into the list.
    Minimize,
    /// Stay as it is.
    Stay,
}

/// What Super with `arrow` has a window that fills `now` do. Left and
/// right snap it to that side, a part of a side to the same part of
/// the other, and a column to the next one. Up and down go through a
/// side's parts: from a half to a quarter, from a quarter back to the
/// half; up from the top is the whole screen, and down from the bottom
/// is the window as it was. Up from a column is the whole screen and
/// down from it the window as it was. A full-screen window is as it
/// was before at the down arrow, and stays at the others.
pub fn after(now: Fills, arrow: Arrow) -> Then {
    let to = match (now, arrow) {
        (Fills::Screen, Arrow::Down) => return Then::Fill(Fills::Nothing),
        (Fills::Screen, _) => return Then::Stay,
        (Fills::Zone(Zone::Third(place)), Arrow::Left) => Zone::Third(before(place)),
        (Fills::Zone(Zone::Third(place)), Arrow::Right) => Zone::Third(behind(place)),
        (Fills::Zone(Zone::Third(_)), Arrow::Up) => return Then::Fill(Fills::All),
        (Fills::Zone(Zone::Third(_)), Arrow::Down) => return Then::Fill(Fills::Nothing),
        (Fills::Zone(Zone::Quarter(_, level)), Arrow::Left) => Zone::Quarter(Side::Left, level),
        (Fills::Zone(Zone::Quarter(_, level)), Arrow::Right) => Zone::Quarter(Side::Right, level),
        (_, Arrow::Left) => Zone::Half(Side::Left),
        (_, Arrow::Right) => Zone::Half(Side::Right),
        (Fills::Nothing, Arrow::Up) => return Then::Fill(Fills::All),
        (Fills::Nothing, Arrow::Down) => return Then::Minimize,
        (Fills::All, Arrow::Up) => return Then::Stay,
        (Fills::All, Arrow::Down) => return Then::Fill(Fills::Nothing),
        (Fills::Zone(Zone::Half(side)), Arrow::Up) => Zone::Quarter(side, Level::Upper),
        (Fills::Zone(Zone::Half(side)), Arrow::Down) => Zone::Quarter(side, Level::Lower),
        (Fills::Zone(Zone::Quarter(_, Level::Upper)), Arrow::Up) => {
            return Then::Fill(Fills::All);
        }
        (Fills::Zone(Zone::Quarter(_, Level::Lower)), Arrow::Down) => {
            return Then::Fill(Fills::Nothing);
        }
        (Fills::Zone(Zone::Quarter(side, _)), Arrow::Up | Arrow::Down) => Zone::Half(side),
    };
    if now == Fills::Zone(to) { Then::Stay } else { Then::Fill(Fills::Zone(to)) }
}

/// The column left of `place`, or `place` for the first.
fn before(place: Place) -> Place {
    match place {
        Place::Right => Place::Middle,
        Place::Left | Place::Middle => Place::Left,
    }
}

/// The column right of `place`, or `place` for the last.
fn behind(place: Place) -> Place {
    match place {
        Place::Left => Place::Middle,
        Place::Middle | Place::Right => Place::Right,
    }
}

/// How near an edge of a screen, in points, the pointer is at it.
const AT_EDGE: f64 = 2.0;

/// How near a corner along an edge the pointer means the quarter.
const AT_CORNER: f64 = 32.0;

/// Which edges of a screen are the desktop's: no other screen lies
/// beyond them, and the pointer stops there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Outer {
    /// The left edge.
    pub left: bool,
    /// The right edge.
    pub right: bool,
    /// The top edge.
    pub top: bool,
    /// The bottom edge.
    pub bottom: bool,
}

/// `first` for a place that is `low` from one edge and less than `near`
/// from it, `second` for one that is `high` from the edge across and
/// as near to that.
fn nearer<T>(low: f64, high: f64, near: f64, first: T, second: T) -> Option<T> {
    if low < near {
        Some(first)
    } else if high < near {
        Some(second)
    } else {
        None
    }
}

/// What a window dragged by its title bar fills if it is let go with
/// the pointer at `at` on a screen whose area is `screen`: the whole
/// screen at the top edge, a side at the left or the right edge, and a
/// quarter near a corner. Only an edge that is the desktop's counts:
/// across one another screen lies beyond, a window is carried there.
pub fn dragged_to(screen: Rectangle<i32, Logical>, at: Point<f64, Logical>, outer: Outer) -> Fills {
    let screen = screen.to_f64();
    let (from_left, from_top) = (at.x - screen.loc.x, at.y - screen.loc.y);
    let (from_right, from_bottom) =
        (screen.size.w - 1.0 - from_left, screen.size.h - 1.0 - from_top);
    let at_side = nearer(from_left, from_right, AT_EDGE, Side::Left, Side::Right)
        .filter(|side| if *side == Side::Left { outer.left } else { outer.right });
    let at_level = nearer(from_top, from_bottom, AT_EDGE, Level::Upper, Level::Lower)
        .filter(|level| if *level == Level::Upper { outer.top } else { outer.bottom });
    let near_side = nearer(from_left, from_right, AT_CORNER, Side::Left, Side::Right);
    let near_level = nearer(from_top, from_bottom, AT_CORNER, Level::Upper, Level::Lower);
    match (at_side, at_level) {
        (Some(side), _) => match near_level {
            Some(level) => Fills::Zone(Zone::Quarter(side, level)),
            None => Fills::Zone(Zone::Half(side)),
        },
        (None, Some(level)) => match near_side {
            Some(side) => Fills::Zone(Zone::Quarter(side, level)),
            None if level == Level::Upper => Fills::All,
            None => Fills::Nothing,
        },
        (None, None) => Fills::Nothing,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Logical> {
        Rectangle::new(Point::from((x, y)), (w, h).into())
    }

    const LEFT: Zone = Zone::Half(Side::Left);
    const RIGHT: Zone = Zone::Half(Side::Right);
    const fn quarter(side: Side, level: Level) -> Zone {
        Zone::Quarter(side, level)
    }

    #[test]
    fn the_zones_meet_in_the_middle_until_a_split_is_moved() {
        let (splits, screen) = (Splits::default(), rect(100, 50, 1025, 768));
        assert_eq!(splits.area(screen, LEFT), rect(100, 50, 512, 768));
        assert_eq!(splits.area(screen, RIGHT), rect(612, 50, 513, 768));
        let upper = splits.area(screen, quarter(Side::Right, Level::Upper));
        let lower = splits.area(screen, quarter(Side::Right, Level::Lower));
        assert_eq!((upper, lower), (rect(612, 50, 513, 384), rect(612, 434, 513, 384)));
    }

    #[test]
    fn a_split_is_where_it_was_put_and_each_side_s_parts_meet_on_their_own() {
        let (mut splits, screen) = (Splits::default(), rect(0, 0, 1024, 768));
        splits.move_divider(screen, Divider::Sides, 700);
        splits.meet_down(screen, Side::Left, 301);
        assert_eq!(splits.area(screen, LEFT), rect(0, 0, 700, 768));
        assert_eq!(splits.area(screen, RIGHT), rect(700, 0, 324, 768));
        assert_eq!(splits.area(screen, quarter(Side::Left, Level::Upper)), rect(0, 0, 700, 301));
        assert_eq!(splits.area(screen, quarter(Side::Left, Level::Lower)), rect(0, 301, 700, 467));
        assert_eq!(splits.area(screen, quarter(Side::Right, Level::Upper)), rect(700, 0, 324, 384));
        // On a screen of another size it is as far across in share.
        assert_eq!(splits.area(rect(0, 0, 2048, 768), LEFT).size.w, 1400);
    }

    #[test]
    fn a_split_leaves_each_side_an_eighth() {
        let (mut splits, screen) = (Splits::default(), rect(0, 0, 1024, 768));
        splits.move_divider(screen, Divider::Sides, 10);
        assert_eq!(splits.area(screen, LEFT).size.w, 128);
        splits.move_divider(screen, Divider::Sides, 5000);
        assert_eq!(splits.area(screen, RIGHT).size.w, 128);
        splits.meet_down(screen, Side::Right, -3);
        assert_eq!(splits.area(screen, quarter(Side::Right, Level::Upper)).size.h, 96);
    }

    #[test]
    fn the_arrows_go_through_the_sides_and_their_parts() {
        let zone = |zone| Then::Fill(Fills::Zone(zone));
        let (upper, lower) = (quarter(Side::Left, Level::Upper), quarter(Side::Left, Level::Lower));
        assert_eq!(after(Fills::Nothing, Arrow::Left), zone(LEFT));
        assert_eq!(after(Fills::All, Arrow::Right), zone(RIGHT));
        assert_eq!(after(Fills::Zone(LEFT), Arrow::Left), Then::Stay);
        assert_eq!(after(Fills::Zone(LEFT), Arrow::Right), zone(RIGHT));
        assert_eq!(after(Fills::Zone(LEFT), Arrow::Up), zone(upper));
        assert_eq!(after(Fills::Zone(LEFT), Arrow::Down), zone(lower));
        assert_eq!(after(Fills::Zone(upper), Arrow::Down), zone(LEFT));
        assert_eq!(after(Fills::Zone(lower), Arrow::Up), zone(LEFT));
        assert_eq!(after(Fills::Zone(upper), Arrow::Up), Then::Fill(Fills::All));
        assert_eq!(after(Fills::Zone(lower), Arrow::Down), Then::Fill(Fills::Nothing));
        assert_eq!(
            after(Fills::Zone(upper), Arrow::Right),
            zone(quarter(Side::Right, Level::Upper))
        );
        assert_eq!(after(Fills::Zone(lower), Arrow::Left), Then::Stay);
    }

    #[test]
    fn the_arrows_maximize_minimize_and_restore_a_window_that_is_not_snapped() {
        assert_eq!(after(Fills::Nothing, Arrow::Up), Then::Fill(Fills::All));
        assert_eq!(after(Fills::Nothing, Arrow::Down), Then::Minimize);
        assert_eq!(after(Fills::All, Arrow::Up), Then::Stay);
        assert_eq!(after(Fills::All, Arrow::Down), Then::Fill(Fills::Nothing));
        assert_eq!(after(Fills::Screen, Arrow::Down), Then::Fill(Fills::Nothing));
        for arrow in [Arrow::Left, Arrow::Right, Arrow::Up] {
            assert_eq!(after(Fills::Screen, arrow), Then::Stay);
        }
    }

    #[test]
    fn a_drag_to_an_edge_or_a_corner_names_what_the_window_fills() {
        let screen = rect(1024, 0, 800, 600);
        let all = Outer { left: true, right: true, top: true, bottom: true };
        let at = |x: f64, y: f64| dragged_to(screen, Point::from((1024.0 + x, y)), all);
        assert_eq!(at(400.0, 300.0), Fills::Nothing);
        assert_eq!(at(400.0, 0.5), Fills::All);
        assert_eq!(at(400.0, 599.5), Fills::Nothing);
        assert_eq!(at(0.5, 300.0), Fills::Zone(LEFT));
        assert_eq!(at(799.5, 300.0), Fills::Zone(RIGHT));
        assert_eq!(at(0.5, 20.0), Fills::Zone(quarter(Side::Left, Level::Upper)));
        assert_eq!(at(20.0, 0.5), Fills::Zone(quarter(Side::Left, Level::Upper)));
        assert_eq!(at(799.5, 580.0), Fills::Zone(quarter(Side::Right, Level::Lower)));
        assert_eq!(at(780.0, 599.5), Fills::Zone(quarter(Side::Right, Level::Lower)));
        assert_eq!(at(3.0, 300.0), Fills::Nothing);
    }

    #[test]
    fn an_edge_another_screen_lies_beyond_snaps_nothing() {
        let screen = rect(1024, 0, 800, 600);
        let outer = Outer { left: false, right: true, top: true, bottom: true };
        let at = |x: f64, y: f64| dragged_to(screen, Point::from((1024.0 + x, y)), outer);
        assert_eq!(at(0.5, 300.0), Fills::Nothing);
        assert_eq!(at(0.5, 20.0), Fills::Nothing);
        // The corner is reached along the edge that is the desktop's.
        assert_eq!(at(20.0, 0.5), Fills::Zone(quarter(Side::Left, Level::Upper)));
        assert_eq!(at(0.5, 0.5), Fills::Zone(quarter(Side::Left, Level::Upper)));
        assert_eq!(at(799.5, 300.0), Fills::Zone(RIGHT));
        let outer = Outer { top: false, ..outer };
        let at = |x: f64, y: f64| dragged_to(screen, Point::from((1024.0 + x, y)), outer);
        assert_eq!(at(400.0, 0.5), Fills::Nothing);
        assert_eq!(at(799.5, 20.0), Fills::Zone(quarter(Side::Right, Level::Upper)));
    }

    #[test]
    fn the_edges_of_a_snapped_window_that_lie_along_a_split_are_the_inner_ones() {
        let upper = quarter(Side::Left, Level::Upper);
        assert_eq!((LEFT.inner(), RIGHT.inner()), (&[Edge::Right][..], &[Edge::Left][..]));
        assert_eq!(upper.inner(), [Edge::BottomRight]);
        assert_eq!(quarter(Side::Right, Level::Lower).inner(), [Edge::TopLeft]);
        assert!(LEFT.meets_at(Edge::Right));
        assert!(!LEFT.meets_at(Edge::Left) && !LEFT.meets_at(Edge::BottomRight));
        assert!(upper.meets_at(Edge::Right) && upper.meets_at(Edge::Bottom));
        assert!(upper.meets_at(Edge::BottomRight) && !upper.meets_at(Edge::TopRight));
    }

    #[test]
    fn a_split_s_lines_are_where_the_zones_meet() {
        let (mut splits, screen) = (Splits::default(), rect(100, 50, 1024, 768));
        let meet = |splits: Splits, side| splits.meet(screen, Divider::Sides, side);
        assert_eq!(meet(splits, Side::Left), Point::from((612, 434)));
        splits.meet_down(screen, Side::Right, 250);
        splits.move_divider(screen, Divider::Sides, 400);
        assert_eq!(meet(splits, Side::Right), Point::from((400, 250)));
        assert_eq!(meet(splits, Side::Left), Point::from((400, 434)));
    }

    const fn third(place: Place) -> Zone {
        Zone::Third(place)
    }

    const COLUMNS: [Zone; 3] = [third(Place::Left), third(Place::Middle), third(Place::Right)];

    #[test]
    fn the_columns_are_a_third_wide_until_they_are_moved() {
        let (splits, screen) = (Splits::default(), rect(0, 0, 1920, 1080));
        let areas = COLUMNS.map(|zone| splits.area(screen, zone));
        assert_eq!(areas[0], rect(0, 0, 640, 1080));
        assert_eq!(areas[1], rect(640, 0, 640, 1080));
        assert_eq!(areas[2], rect(1280, 0, 640, 1080));
    }

    #[test]
    fn each_column_stays_an_eighth_wide_at_least() {
        let (mut splits, screen) = (Splits::default(), rect(0, 0, 1024, 768));
        let widths = |splits: Splits| COLUMNS.map(|zone| splits.area(screen, zone).size.w);
        splits.move_divider(screen, Divider::First, 0);
        assert_eq!(widths(splits)[0], 128);
        splits.move_divider(screen, Divider::First, 5000);
        assert_eq!(widths(splits)[1], 128);
        splits.move_divider(screen, Divider::Second, 0);
        assert_eq!(widths(splits)[1], 128);
        splits.move_divider(screen, Divider::Second, 5000);
        assert_eq!(widths(splits)[2], 128);
        let eighth = 8192;
        assert!(splits.with_columns([eighth, 2 * eighth]).is_some());
        for wrong in [[eighth - 1, 3 * eighth], [eighth, 2 * eighth - 1], [eighth, 7 * eighth + 1]]
        {
            assert_eq!(splits.with_columns(wrong), None, "{wrong:?}");
        }
    }

    #[test]
    fn zones_overlap_where_the_splits_put_them() {
        let mut splits = Splits::default();
        assert!(!splits.overlaps(LEFT, RIGHT));
        assert!(splits.overlaps(LEFT, quarter(Side::Left, Level::Lower)));
        assert!(
            !splits.overlaps(quarter(Side::Left, Level::Upper), quarter(Side::Right, Level::Lower))
        );
        assert!(!splits.overlaps(third(Place::Left), third(Place::Middle)));
        assert!(splits.overlaps(LEFT, third(Place::Middle)));
        assert!(!splits.overlaps(LEFT, third(Place::Right)));
        splits.move_divider(unit(), Divider::Sides, unit().size.w / 4);
        assert!(!splits.overlaps(LEFT, third(Place::Middle)));
    }

    #[test]
    fn the_zones_of_a_layout_that_nothing_lies_in_are_free() {
        let splits = Splits::default();
        let halves = [LEFT, RIGHT];
        assert_eq!(splits.free(&halves, &[LEFT]), [RIGHT]);
        assert_eq!(splits.free(&halves, &[RIGHT]), [LEFT]);
        let upper = quarter(Side::Left, Level::Upper);
        assert_eq!(splits.free(&halves, &[upper]), [RIGHT]);
        assert_eq!(splits.free(&halves, &[LEFT, RIGHT]), []);
        assert_eq!(splits.free(&halves, &[]), halves);
        assert_eq!(splits.free(&COLUMNS, &[COLUMNS[1]]), [COLUMNS[0], COLUMNS[2]]);
    }

    #[test]
    fn the_arrows_go_from_column_to_column_and_stay_at_the_outer_ones() {
        let [left, middle, right] = COLUMNS.map(Fills::Zone);
        let to = |fills| Then::Fill(fills);
        assert_eq!(after(left, Arrow::Left), Then::Stay);
        assert_eq!(after(left, Arrow::Right), to(middle));
        assert_eq!(after(middle, Arrow::Left), to(left));
        assert_eq!(after(middle, Arrow::Right), to(right));
        assert_eq!(after(right, Arrow::Right), Then::Stay);
        assert_eq!(after(middle, Arrow::Up), to(Fills::All));
        assert_eq!(after(middle, Arrow::Down), to(Fills::Nothing));
    }

    #[test]
    fn the_middle_column_is_dragged_at_both_sides() {
        let middle = third(Place::Middle);
        assert_eq!(middle.inner(), [Edge::Left, Edge::Right]);
        assert!(middle.meets_at(Edge::Left) && middle.meets_at(Edge::Right));
        assert!(!middle.meets_at(Edge::Top) && !middle.meets_at(Edge::BottomLeft));
        let dividers = [Edge::Left, Edge::Right].map(|edge| middle.divider(edge));
        assert_eq!(dividers, [Divider::First, Divider::Second]);
        let moved = dividers.map(|divider| middle.moved_edge(divider));
        assert_eq!(moved, [Edge::Left, Edge::Right]);
        assert_eq!(third(Place::Left).moved_edge(Divider::First), Edge::Right);
        assert_eq!(third(Place::Right).moved_edge(Divider::Second), Edge::Left);
    }
}
