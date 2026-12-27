// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where the board's cells lie in a view, and the outlines of what covers
//! several of them, as a hedge or a pond does.

use dukui::FieldFit;
use dukui::layout::{Path, Point, Rect, Size, Vector};

use crate::rules::{Board, Cell, Direction};

/// The hedge round a board, in cells, at its thinnest.
const ROUND: f64 = 0.6;

/// How large what is drawn in pixels of its own is in a cell of 26, the
/// size the garden was drawn for.
const DRAWN_FOR: f64 = 26.0;

/// The board in a view: its cells as large as they go with a hedge round
/// them, each a whole number of device pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Field {
    pub(crate) view: Size,
    /// The rectangle all cells fill together.
    pub(crate) place: Rect,
    /// The length of a cell's side.
    pub(crate) cell: f64,
    pub(crate) columns: u8,
    pub(crate) rows: u8,
    /// Whether the sides lead round.
    pub(crate) wraps: bool,
    pub(crate) scale: f64,
}

impl Field {
    /// The board in a `view` whose topmost `above` something else has.
    pub(crate) fn new(board: &Board, view: Size, above: f64, scale: f64) -> Field {
        let Board { columns, rows, wraps, .. } = *board;
        let height = view.height - above;
        let across = view.width / (f64::from(columns) + 2.0 * ROUND);
        let down = height / (f64::from(rows) + 2.0 * ROUND);
        let round = across.min(down).max(0.0) * ROUND;
        let inner = Size::new(view.width - 2.0 * round, height - 2.0 * round);
        let fit = FieldFit::whole_cells(columns.into(), rows.into(), inner, scale);
        let whole = |length: f64| (length * scale).round() / scale;
        let mut place = fit.place();
        place.origin += Vector::new(whole(round), whole(round + above));
        Field { view, place, cell: fit.unit(), columns, rows, wraps, scale }
    }

    /// The board in the middle of the view with cells of `side`, which goes
    /// beyond the view when it is larger.
    pub(crate) fn of_cells(board: &Board, view: Size, side: f64, scale: f64) -> Field {
        let Board { columns, rows, wraps, .. } = *board;
        let whole = |length: f64| (length * scale).round() / scale;
        let cell = whole(side);
        let size = Size::new(f64::from(columns) * cell, f64::from(rows) * cell);
        let corner = Point::new(
            whole((view.width - size.width) / 2.0),
            whole((view.height - size.height) / 2.0),
        );
        Field { view, place: Rect::new(corner, size), cell, columns, rows, wraps, scale }
    }

    /// What tells its size from another in a key.
    pub(crate) fn key(&self) -> [u64; 4] {
        [self.view.width, self.view.height, self.place.origin.y, self.scale].map(f64::to_bits)
    }

    /// The factor for lengths that were drawn for a cell of 26.
    pub(crate) fn drawn(&self) -> f64 {
        self.cell / DRAWN_FOR
    }

    /// A cell's top left corner.
    pub(crate) fn corner(&self, cell: Cell) -> Point {
        let by = Vector::new(f64::from(cell.x) * self.cell, f64::from(cell.y) * self.cell);
        self.place.origin + by
    }

    pub(crate) fn middle(&self, cell: Cell) -> Point {
        self.corner(cell) + Vector::new(self.cell / 2.0, self.cell / 2.0)
    }

    pub(crate) fn rect(&self, cell: Cell) -> Rect {
        Rect::new(self.corner(cell), Size::new(self.cell, self.cell))
    }

    /// Where a point beyond a side comes back in, on a board that leads
    /// round.
    pub(crate) fn within(&self, at: Point) -> Point {
        if !self.wraps {
            return at;
        }
        let Rect { origin, size } = self.place;
        let x = (at.x - origin.x).rem_euclid(size.width.max(f64::MIN_POSITIVE));
        let y = (at.y - origin.y).rem_euclid(size.height.max(f64::MIN_POSITIVE));
        origin + Vector::new(x, y)
    }

    /// How far to move what is round `cell` to draw it everywhere it shows:
    /// on a board that leads round, what is over a side shows at the other
    /// one too.
    pub(crate) fn copies(&self, cell: Cell) -> impl Iterator<Item = Vector> + use<> {
        let beyond = |at: u8, count: u8, whole: f64| match at {
            _ if !self.wraps => None,
            0 | 1 => Some(whole),
            at if at + 2 >= count => Some(-whole),
            _ => None,
        };
        let x = beyond(cell.x, self.columns, self.place.width());
        let y = beyond(cell.y, self.rows, self.place.height());
        let across = [Some(0.0), x].into_iter().flatten();
        across
            .flat_map(move |x| [Some(0.0), y].into_iter().flatten().map(move |y| Vector::new(x, y)))
    }

    /// The outline round all cells `holds` names, `inset` inside their
    /// sides, with corners rounded by `radius`. Cells that touch by a corner
    /// alone are two shapes.
    pub(crate) fn outline(&self, holds: impl Fn(Cell) -> bool, inset: f64, radius: f64) -> Path {
        let mut path = Path::new();
        for corners in self.loops(&holds) {
            let count = corners.len();
            let points: Vec<Point> = (0..count)
                .map(|at| {
                    let (corner, going) = corners[at];
                    let came = corners[(at + count - 1) % count].1;
                    let at = self.place.origin
                        + Vector::new(
                            f64::from(corner.0) * self.cell,
                            f64::from(corner.1) * self.cell,
                        );
                    // The cells lie on the right of the way round, so inside
                    // is a quarter turn to the right of both sides here.
                    let (a, b) = (step(right_of(came)), step(right_of(going)));
                    at + Vector::new((a.x + b.x) * inset, (a.y + b.y) * inset)
                })
                .collect();
            for at in 0..count {
                let [before, here, after] =
                    [(at + count - 1) % count, at, (at + 1) % count].map(|at| points[at]);
                let toward = |to: Point| {
                    let (x, y) = (to.x - here.x, to.y - here.y);
                    let far = x.hypot(y).max(f64::MIN_POSITIVE);
                    let by = radius.min(far / 2.0) / far;
                    here + Vector::new(x * by, y * by)
                };
                if at == 0 {
                    path.move_to(toward(before));
                } else {
                    path.line_to(toward(before));
                }
                path.quad_to(here, toward(after));
            }
            path.close();
        }
        path
    }

    /// The corners of the outlines round the cells `holds` names, each with
    /// the way the outline goes on from it, clockwise round what is held.
    fn loops(&self, holds: &impl Fn(Cell) -> bool) -> Vec<Vec<((i16, i16), Direction)>> {
        let held = |x: i16, y: i16| {
            let cell = u8::try_from(x).ok().zip(u8::try_from(y).ok()).map(|(x, y)| Cell { x, y });
            cell.is_some_and(|cell| cell.x < self.columns && cell.y < self.rows && holds(cell))
        };
        // The side of a held cell that starts at a corner going a way: the
        // cell on its right is held and the one on its left is not.
        let side = |(x, y): (i16, i16), way: Direction| {
            let (right, left) = match way {
                Direction::Right => ((x, y), (x, y - 1)),
                Direction::Down => ((x - 1, y), (x, y)),
                Direction::Left => ((x - 1, y - 1), (x - 1, y)),
                Direction::Up => ((x, y - 1), (x - 1, y - 1)),
            };
            held(right.0, right.1) && !held(left.0, left.1)
        };
        // A row's cells are looked at from the left, so each outline is found
        // at a corner of its own.
        let mut found = Vec::new();
        let mut walked = std::collections::HashSet::new();
        for y in 0..i16::from(self.rows) {
            for x in 0..i16::from(self.columns) {
                if !side((x, y), Direction::Right) || walked.contains(&(x, y)) {
                    continue;
                }
                let (mut at, mut way) = ((x, y), Direction::Right);
                let mut corners = vec![(at, way)];
                loop {
                    if way == Direction::Right {
                        walked.insert(at);
                    }
                    let by = step(way);
                    at = (at.0 + by.x as i16, at.1 + by.y as i16);
                    // To the right first, which keeps cells that touch by a
                    // corner apart.
                    let turns = [right_of(way), way, right_of(way).back()];
                    let Some(next) = turns.into_iter().find(|&way| side(at, way)) else { break };
                    if at == (x, y) && next == Direction::Right {
                        break;
                    }
                    if next != way {
                        corners.push((at, next));
                        way = next;
                    }
                }
                found.push(corners);
            }
        }
        found
    }
}

/// A cell's length in `way`, on a view whose y goes down.
pub(crate) fn step(way: Direction) -> Vector {
    match way {
        Direction::Up => Vector::new(0.0, -1.0),
        Direction::Down => Vector::new(0.0, 1.0),
        Direction::Left => Vector::new(-1.0, 0.0),
        Direction::Right => Vector::new(1.0, 0.0),
    }
}

/// The way a quarter turn to the right of `way`.
pub(crate) fn right_of(way: Direction) -> Direction {
    match way {
        Direction::Up => Direction::Right,
        Direction::Right => Direction::Down,
        Direction::Down => Direction::Left,
        Direction::Left => Direction::Up,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field() -> Field {
        Field::new(&Board::open(6, 5, true), Size::new(400.0, 300.0), 0.0, 1.0)
    }

    #[test]
    fn cells_are_whole_pixels_with_room_for_a_hedge_all_round() {
        for scale in [1.0, 1.25, 2.0] {
            let field =
                Field::new(&Board::open(28, 20, false), Size::new(760.0, 590.0), 0.0, scale);
            let pixels = field.cell * scale;
            assert!((pixels - pixels.round()).abs() < 1e-9, "{pixels}");
            let corner = field.place.origin.x * scale;
            assert!((corner - corner.round()).abs() < 1e-6, "{corner}");
            assert!(field.place.left() >= 0.5 * field.cell);
            assert!(field.place.right() <= 760.0 - 0.5 * field.cell);
        }
        // The size of the drawing.
        let drawn = Field::new(&Board::open(28, 20, false), Size::new(760.0, 590.0), 0.0, 1.0);
        assert!((drawn.cell - 26.0).abs() < 1e-9);
    }

    #[test]
    fn what_is_over_a_side_shows_at_the_other_too() {
        let field = field();
        let copies = |x, y| field.copies(Cell { x, y }).count();
        assert_eq!([copies(3, 2), copies(0, 2), copies(5, 4)], [1, 2, 4]);
        let beyond = field.place.origin + Vector::new(-1.0, 1.0);
        let back = field.within(beyond);
        assert!((back.x - (field.place.right() - 1.0)).abs() < 1e-9, "{back:?}");
    }

    #[test]
    fn an_outline_goes_round_what_hangs_together_and_its_holes() {
        let rows = ["##....", "#..##.", "...##.", ".#....", "#....."];
        let holds = |cell: Cell| rows[usize::from(cell.y)].as_bytes()[usize::from(cell.x)] == b'#';
        let loops = field().loops(&holds);
        // The L has six corners; the square four; the two that touch by a
        // corner are one square each.
        let mut corners: Vec<usize> = loops.iter().map(Vec::len).collect();
        corners.sort_unstable();
        assert_eq!(corners, [4, 4, 4, 6]);

        let ring = |cell: Cell| {
            (1..4).contains(&cell.x) && (1..4).contains(&cell.y) && (cell.x, cell.y) != (2, 2)
        };
        assert_eq!(field().loops(&ring).iter().map(Vec::len).collect::<Vec<_>>(), [4, 4]);
    }
}
