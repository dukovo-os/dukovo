// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The garden in high contrast: the computer's own colors, and a shape of
//! its own for each kind of thing.

use dukui::layout::{Circle, Path, Point, Rect, Size, Vector};
use dukui::render::{Painter, StrokeStyle};

use super::field::{Field, right_of, step};
use super::garden::{Gate, arrow};
use super::look::Contrast;
use super::plan::Plan;
use crate::rules::{Axis, Cell, Direction, Tile};

/// The painter of a garden in high contrast.
#[derive(Clone, Copy)]
pub(crate) struct Outlines<'a> {
    pub(crate) field: &'a Field,
    pub(crate) contrast: Contrast,
}

impl Outlines<'_> {
    /// Draws all that stays as it is.
    pub(crate) fn draw(&self, painter: &mut Painter<'_>, plan: &Plan) {
        let (field, Contrast { ground, ink, .. }) = (self.field, self.contrast);
        let drawn = field.drawn();
        painter.fill(&Rect::new(Point::new(0.0, 0.0), field.view), ground);
        self.grid(painter);
        // Hedges are full, ponds are lines of waves.
        let is_hedge = |cell: Cell| plan.board.tile(cell) == Tile::Hedge;
        painter.fill(&field.outline(is_hedge, drawn, 2.0 * drawn), ink);
        for cell in plan.board.cells() {
            self.thing(painter, plan, cell);
        }
        let side = StrokeStyle::new(3.0 * drawn);
        let edge = field.place.outset(1.5 * drawn);
        if plan.board.wraps {
            painter.stroke(&edge, ink, &side.dashes(&[2.0 * drawn, 9.0 * drawn]));
        } else {
            painter.stroke(&edge, ink, &side);
        }
    }

    /// Faint lines between the cells, by which distances are counted.
    fn grid(&self, painter: &mut Painter<'_>) {
        let Field { place, cell, columns, rows, scale, .. } = *self.field;
        let faint = self.contrast.ink.with_alpha(0.2);
        let thin = 1.0 / scale;
        for column in 1..columns {
            let corner = place.origin + Vector::new(f64::from(column) * cell, 0.0);
            painter.fill(&Rect::new(corner, Size::new(thin, place.height())), faint);
        }
        for row in 1..rows {
            let corner = place.origin + Vector::new(0.0, f64::from(row) * cell);
            painter.fill(&Rect::new(corner, Size::new(place.width(), thin)), faint);
        }
    }

    fn thing(&self, painter: &mut Painter<'_>, plan: &Plan, cell: Cell) {
        let (field, Contrast { ground, ink, .. }) = (self.field, self.contrast);
        let (middle, drawn) = (field.middle(cell), field.drawn());
        let line = StrokeStyle::new(2.0 * drawn);
        match plan.board.tile(cell) {
            Tile::Ground | Tile::Hedge | Tile::Gate(_) => {}
            Tile::Water => {
                for down in [-0.22, 0.22] {
                    let wave = wave(middle + Vector::new(0.0, down * field.cell), field.cell);
                    painter.stroke(&wave, ink, &line);
                }
            }
            Tile::Bridge(_) => self.deck(painter, plan, cell),
            Tile::Stone => {
                painter.fill(&Circle::new(middle, 0.42 * field.cell), ink);
                painter.fill(&Circle::new(middle, 0.2 * field.cell), ground);
            }
            Tile::Lamp => {
                painter.stroke(&Circle::new(middle, 0.34 * field.cell), ink, &line);
                painter.fill(&Circle::new(middle, 0.16 * field.cell), ink);
            }
            Tile::Turnstile(way) => {
                painter.stroke(&field.rect(cell).inset(2.0 * drawn), ink, &line);
                for back in [4.0, -3.0] {
                    painter.stroke(&arrow(middle, way, back * drawn, 6.5 * drawn), ink, &line);
                }
            }
        }
    }

    /// The deck of a bridge: its two rails.
    pub(crate) fn deck(&self, painter: &mut Painter<'_>, plan: &Plan, cell: Cell) {
        let Tile::Bridge(axis) = plan.board.tile(cell) else { return };
        let (field, Contrast { ground, ink, .. }) = (self.field, self.contrast);
        let place = field.rect(cell);
        painter.fill(&place, ground);
        let wide = 3.0 * field.drawn();
        let rails = match axis {
            Axis::LeftRight => {
                let size = Size::new(field.cell, wide);
                [place.top(), place.bottom() - wide]
                    .map(|y| Rect::new(Point::new(place.left(), y), size))
            }
            Axis::UpDown => {
                let size = Size::new(wide, field.cell);
                [place.left(), place.right() - wide]
                    .map(|x| Rect::new(Point::new(x, place.top()), size))
            }
        };
        for rail in rails {
            painter.fill(&rail, ink);
        }
    }

    /// A gate: a crossed box with the hollows its berries fill. An open one
    /// is its two posts.
    pub(crate) fn gate(&self, painter: &mut Painter<'_>, gate: Gate) {
        let (field, Contrast { ground, ink, mark }) = (self.field, self.contrast);
        let (place, drawn) = (field.rect(gate.cell), field.drawn());
        if gate.open >= 1.0 {
            let size = Size::new(3.0 * drawn, field.cell);
            for x in [place.left(), place.right() - size.width] {
                painter.fill(&Rect::new(Point::new(x, place.top()), size), ink);
            }
            return;
        }
        let place = place.inset(1.5 * drawn);
        painter.fill(&place, ground);
        painter.stroke(&place, ink, &StrokeStyle::new(2.5 * drawn));
        for (at, filled) in gate.hollows(5.6 * drawn, 8.0 * drawn) {
            let hollow = Circle::new(place.center() + at, 2.2 * drawn);
            if filled {
                painter.fill(&hollow, mark);
            } else {
                painter.stroke(&hollow, ink, &StrokeStyle::new(1.2 * drawn));
            }
        }
    }

    /// A berry is a diamond; a golden one is in the mark's color, with a
    /// line round it.
    pub(crate) fn berry(&self, painter: &mut Painter<'_>, middle: Point, golden: bool, size: f64) {
        let Contrast { ink, mark, .. } = self.contrast;
        let half = 0.42 * self.field.cell * size;
        painter.fill(&diamond(middle, half), if golden { mark } else { ink });
    }
}

fn diamond(middle: Point, half: f64) -> Path {
    let mut path = Path::new();
    let mut way = Direction::Up;
    path.move_to(middle + Vector::new(0.0, -half));
    for _ in 0..3 {
        way = right_of(way);
        path.line_to(middle + Vector::new(step(way).x * half, step(way).y * half));
    }
    path.close();
    path
}

/// A wave as wide as a cell round `middle`.
fn wave(middle: Point, cell: f64) -> Path {
    let at = |x: f64, y: f64| middle + Vector::new(x * cell, y * cell);
    let mut path = Path::new();
    path.move_to(at(-0.4, 0.05));
    path.quad_to(at(-0.2, -0.22), at(0.0, 0.05));
    path.quad_to(at(0.2, 0.3), at(0.4, 0.05));
    path
}
