// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The garden behind a game: its ground, the hedge round it, and what stands
//! in it. All of it is one kept picture; only the gates, which open, and the
//! decks of bridges, under which a snake passes, are drawn over it again.

use std::f64::consts::TAU;

use dukui::layout::{Circle, Path, Point, Rect, RoundedRect, Size, Vector};
use dukui::render::{Painter, Pose, Shadow, StrokeStyle};
use dukui::style::{Color, Gradient};

use super::field::{Field, right_of, step};
use super::kit::{Dice, Kit, black, ellipse, round, white};
use super::look::Palette;
use super::plan::Plan;
use crate::rules::{Axis, Cell, Direction, Tile};

/// How rounded a pond's shore and a hedge's end are, in the drawing's pixels.
const SHORE: f64 = 16.0;
const TRIMMED: f64 = 5.0;

/// A garden's painter: where it lies, its colors and its kept pictures.
#[derive(Clone, Copy)]
pub(crate) struct Garden<'a> {
    pub(crate) field: &'a Field,
    pub(crate) palette: &'a Palette,
    pub(crate) kit: &'a Kit,
}

impl Garden<'_> {
    /// Draws all that stays as it is. `dusk` darkens its corners, as by
    /// night.
    pub(crate) fn draw(&self, painter: &mut Painter<'_>, plan: &Plan, dusk: bool) {
        let Field { view, place, .. } = *self.field;
        let whole = Rect::new(Point::new(0.0, 0.0), view);
        let mut dice = Dice::new(5);
        painter.fill(&whole, self.palette.beyond);
        if !plan.board.wraps {
            self.hedges_round(painter, &mut dice);
        }
        let ground = if plan.board.wraps { whole } else { place };
        painter.clip(&ground, |painter| {
            painter.fill(&place, self.palette.ground[0]);
            self.ground(painter, &mut dice);
        });
        if plan.board.wraps {
            self.ways_round(painter);
        }
        self.ponds(painter, plan);
        self.hedges(painter, plan, &mut dice);
        for cell in plan.where_is(|tile| matches!(tile, Tile::Stone)) {
            self.stone(painter, self.field.middle(cell), &mut dice);
        }
        for cell in plan.where_is(|tile| matches!(tile, Tile::Bridge(_))) {
            self.deck(painter, plan, cell);
        }
        for cell in plan.board.cells() {
            if let Tile::Turnstile(way) = plan.board.tile(cell) {
                self.turnstile(painter, cell, way);
            }
        }
        self.lamps(painter, plan);
        if dusk {
            let middle = whole.center();
            let night = self.palette.night;
            let far = view.width * 0.68;
            let dark = [
                (0.0, night.with_alpha(0.0)),
                ((view.height * 0.35 / far).min(0.99), night.with_alpha(0.0)),
                (1.0, night.with_alpha(0.42)),
            ];
            painter.fill(&whole, Gradient::radial(middle, far, dark));
        }
    }

    /// The ground's squares, two greens in turn. Beyond the sides of a garden
    /// that leads round they go on, fainter.
    fn ground(&self, painter: &mut Painter<'_>, dice: &mut Dice) {
        let Field { view, place, cell, columns, rows, .. } = *self.field;
        // No more than a few squares fit beside a board.
        let beyond = |room: f64| (room / cell).ceil() as i32;
        let (across, down) = (beyond(place.left()), beyond(place.top()));
        for y in -down..=beyond(view.height - place.top()) {
            for x in -across..=beyond(view.width - place.left()) {
                let kinds = &self.kit.ground[usize::from((x + y).rem_euclid(2) == 0)];
                let on = (0..i32::from(columns)).contains(&x) && (0..i32::from(rows)).contains(&y);
                let by = Vector::new((f64::from(x) + 0.5) * cell, (f64::from(y) + 0.5) * cell);
                let square = &kinds[dice.below(kinds.len())];
                painter
                    .sprite(square, Pose::at(place.origin + by).faded(if on { 1.0 } else { 0.3 }));
            }
        }
    }

    /// The line at which a garden that leads round comes back: dashes, as an
    /// open way has.
    fn ways_round(&self, painter: &mut Painter<'_>) {
        let drawn = self.field.drawn();
        let line = StrokeStyle::new(1.5 * drawn).dashes(&[5.0 * drawn, 8.0 * drawn]);
        painter.stroke(&self.field.place, self.palette.hedge[3].with_alpha(0.8), &line);
    }

    /// The four hedges round a garden.
    fn hedges_round(&self, painter: &mut Painter<'_>, dice: &mut Dice) {
        let Field { view, place, .. } = *self.field;
        let lap = 4.0 * self.field.drawn();
        let strip = |x: f64, y: f64, right: f64, bottom: f64| {
            Rect::new(Point::new(x, y), Size::new((right - x).max(0.0), (bottom - y).max(0.0)))
        };
        let (top, bottom) = (place.top(), place.bottom());
        for hedge in [
            strip(0.0, 0.0, view.width, top),
            strip(0.0, bottom, view.width, view.height),
            strip(0.0, top - lap, place.left(), bottom + lap),
            strip(place.right(), top - lap, view.width, bottom + lap),
        ] {
            self.hedge(painter, hedge, dice);
        }
    }

    /// One straight hedge, lit from above.
    fn hedge(&self, painter: &mut Painter<'_>, place: Rect, dice: &mut Dice) {
        let Field { cell, .. } = *self.field;
        let drawn = self.field.drawn();
        let trimmed = RoundedRect::new(place, TRIMMED * drawn);
        self.hedge_shadow(painter, &trimmed);
        painter.fill(&trimmed, self.palette.hedge[2]);
        let edge = RoundedRect::new(place.outset(drawn), (TRIMMED + 1.0) * drawn);
        painter.clip(&edge, |painter| {
            // Tufts at every cell's distance, which overlap.
            for down in 0..(place.height() / cell).ceil() as u32 {
                for across in 0..(place.width() / cell).ceil() as u32 {
                    let by = Vector::new(
                        (f64::from(across) + 0.5) * cell,
                        (f64::from(down) + 0.5) * cell,
                    );
                    self.tuft(painter, place.origin + by, dice);
                }
            }
            painter.fill(&place, lit_from_above(place));
        });
    }

    fn hedge_shadow(&self, painter: &mut Painter<'_>, shape: &impl dukui::layout::Shape) {
        let drawn = self.field.drawn();
        let falls = Vector::new(0.0, 3.0 * drawn);
        painter.shadow(shape, &Shadow::new(falls, 6.0 * drawn, black(0.5)));
    }

    fn tuft(&self, painter: &mut Painter<'_>, middle: Point, dice: &mut Dice) {
        let tufts = &self.kit.tufts;
        painter.sprite(&tufts[dice.below(tufts.len())], Pose::at(middle));
    }

    /// The hedges inside a maze, one shape where their cells touch.
    fn hedges(&self, painter: &mut Painter<'_>, plan: &Plan, dice: &mut Dice) {
        let (field, drawn) = (self.field, self.field.drawn());
        let is_hedge = |cell: Cell| plan.board.tile(cell) == Tile::Hedge;
        if !plan.board.cells().any(is_hedge) {
            return;
        }
        let trimmed = field.outline(is_hedge, drawn, TRIMMED * drawn);
        self.hedge_shadow(painter, &trimmed);
        painter.fill(&trimmed, self.palette.hedge[2]);
        let edge = field.outline(is_hedge, 0.0, (TRIMMED + 1.0) * drawn);
        painter.clip(&edge, |painter| {
            for cell in plan.where_is(|tile| tile == Tile::Hedge) {
                self.tuft(painter, field.middle(cell), dice);
            }
            for cell in plan.where_is(|tile| tile == Tile::Hedge) {
                // Light on what looks up, shade at the foot.
                let place = field.rect(cell);
                let half = Size::new(place.width(), place.height() / 2.0);
                let open = |way| plan.beside(cell, way) != Some(Tile::Hedge);
                if open(Direction::Up) {
                    let upper = Rect::new(place.origin, half);
                    painter.fill(&upper, fade(upper, white(0.13), white(0.0)));
                }
                if open(Direction::Down) {
                    let lower = Rect::new(place.origin + Vector::new(0.0, half.height), half);
                    painter.fill(&lower, fade(lower, black(0.0), black(0.28)));
                }
            }
        });
    }

    /// The ponds, one shape where their cells touch, with ripples and here
    /// and there a lily.
    fn ponds(&self, painter: &mut Painter<'_>, plan: &Plan) {
        let (field, drawn) = (self.field, self.field.drawn());
        let is_wet = |cell: Cell| plan.is_wet(cell);
        let mut wet: Vec<Cell> = plan.board.cells().filter(|&cell| is_wet(cell)).collect();
        if wet.is_empty() {
            return;
        }
        let shore = field.outline(is_wet, 2.0 * drawn, SHORE * drawn);
        let depth = Gradient::linear(
            field.place.origin,
            Point::new(field.place.left(), field.place.bottom()),
            [(0.0, self.palette.water[0]), (1.0, self.palette.water[1])],
        );
        painter.fill(&shore, depth);
        painter.clip(&shore, |painter| {
            // Each pond is lighter toward its lower shore.
            for &cell in
                wet.iter().filter(|&&cell| plan.beside(cell, Direction::Down) != Some(Tile::Water))
            {
                let place = field.rect(cell);
                painter.fill(
                    &place,
                    fade(
                        place,
                        self.palette.water[1].with_alpha(0.0),
                        self.palette.water[1].with_alpha(0.55),
                    ),
                );
            }
        });
        painter.stroke(&shore, self.palette.shore, &StrokeStyle::new(3.0 * drawn));
        wet.retain(|&cell| plan.board.tile(cell) == Tile::Water);
        let mut dice = Dice::new(12);
        let ripple = StrokeStyle::new(1.2 * drawn);
        for &cell in &wet {
            let (sort, x, y) = (dice.part(), dice.part(), dice.part());
            let by = Vector::new((x - 0.5) * 8.0 * drawn, (y - 0.5) * 12.0 * drawn);
            let at = field.middle(cell) + by;
            if sort < 0.09 {
                painter.fill(&Circle::new(at, 7.0 * drawn), self.palette.hedge[3]);
                let lily = &self.kit.flowers[0];
                painter.sprite(lily, Pose::at(at).turned(x * TAU).sized(0.75));
            } else if sort < 0.45 {
                let ring = ellipse(at, Vector::new(8.0 * drawn, 2.8 * drawn), 0.0);
                painter.stroke(&ring, white(0.28), &ripple);
            }
        }
    }

    /// The deck of the bridge in `cell`: planks across the way over it, with
    /// a rail on both sides. It reaches a little onto the banks.
    pub(crate) fn deck(&self, painter: &mut Painter<'_>, plan: &Plan, cell: Cell) {
        let Tile::Bridge(axis) = plan.board.tile(cell) else { return };
        let (field, drawn) = (self.field, self.field.drawn());
        let ends = match axis {
            Axis::LeftRight => [Direction::Left, Direction::Right],
            Axis::UpDown => [Direction::Up, Direction::Down],
        };
        let reaches = ends.map(|way| {
            if plan.beside(cell, way) == Some(Tile::Bridge(axis)) { 0.0 } else { 4.0 * drawn }
        });
        // Drawn as one that runs down, from its first end on.
        let along = |from_first: f64, from_left: f64| match axis {
            Axis::LeftRight => Vector::new(from_first, from_left),
            Axis::UpDown => Vector::new(from_left, from_first),
        };
        let corner = field.corner(cell);
        let part = |first: f64, left: f64, long: f64, wide: f64| {
            Rect::from_points(
                corner + along(first, left),
                corner + along(first + long, left + wide),
            )
        };
        let long = field.cell + reaches[0] + reaches[1];
        let (side, wide) = (-2.0 * drawn, field.cell + 4.0 * drawn);
        let deck = part(-reaches[0], side, long, wide);
        let [plank, worn, rail, edge] = self.palette.wood;
        let falls = match axis {
            Axis::LeftRight => Vector::new(0.0, 2.0 * drawn),
            Axis::UpDown => Vector::new(0.0, 0.0),
        };
        painter.shadow(&deck, &Shadow::new(falls, 6.0 * drawn, black(0.5)));
        painter.fill(&deck, edge);
        let mut dice = Dice::new(u64::from(cell.x) * 64 + u64::from(cell.y));
        let count = (long / (7.0 * drawn)).round().max(1.0);
        for number in 0..count as u32 {
            let from = f64::from(number) * long / count - reaches[0];
            let board = part(from + 0.6 * drawn, side, long / count - 1.2 * drawn, wide);
            let color = Color::mix(plank, worn, dice.part() as f32);
            painter.fill(&RoundedRect::new(board, 1.5 * drawn), color);
        }
        for left in [side - 2.0 * drawn, side + wide - drawn] {
            painter.fill(&part(-reaches[0], left, long, 3.0 * drawn), rail);
        }
    }

    /// A stone, never twice the same.
    fn stone(&self, painter: &mut Painter<'_>, middle: Point, dice: &mut Dice) {
        let half = self.field.cell * 0.44;
        let corners = 7;
        let mut path = Path::new();
        let points: Vec<Point> = (0..corners)
            .map(|at| {
                let angle = (f64::from(at) + dice.part() * 0.5) * TAU / f64::from(corners);
                let far = half * (0.88 + dice.part() * 0.16);
                middle + Vector::new(angle.cos() * far, angle.sin() * far * 0.92)
            })
            .collect();
        let between = |a: Point, b: Point| Point::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0);
        path.move_to(between(points[points.len() - 1], points[0]));
        for at in 0..points.len() {
            path.quad_to(points[at], between(points[at], points[(at + 1) % points.len()]));
        }
        path.close();
        self.hedge_shadow(painter, &path);
        let lit = middle + Vector::new(-0.3 * half, -0.45 * half);
        painter.fill(&path, round(lit, half * 1.7, self.palette.stone));
        painter.stroke(&path, black(0.45), &StrokeStyle::new(1.2 * self.field.drawn()));
        let light = ellipse(lit, Vector::new(half * 0.42, half * 0.2), -0.35);
        painter.fill(&light, white(0.3));
    }

    /// A turnstile: two posts beside the way, and an arrow that shows the
    /// only way through.
    fn turnstile(&self, painter: &mut Painter<'_>, cell: Cell, way: Direction) {
        let (field, drawn) = (self.field, self.field.drawn());
        let middle = field.middle(cell);
        let [plank, worn, rail, edge] = self.palette.wood;
        let floor = RoundedRect::new(field.rect(cell).inset(1.5 * drawn), 4.0 * drawn);
        painter.fill(&floor, worn);
        painter.stroke(&floor, edge, &StrokeStyle::new(1.5 * drawn));
        for back in [5.0, -2.0] {
            let arrow = arrow(middle, way, back * drawn, 6.5 * drawn);
            painter.stroke(&arrow, self.palette.flame[0], &StrokeStyle::new(2.6 * drawn));
        }
        let side = step(right_of(way));
        for to in [-0.43, 0.43] {
            let post = middle + Vector::new(side.x * to * field.cell, side.y * to * field.cell);
            painter.fill(&Circle::new(post, 4.0 * drawn), edge);
            painter.fill(
                &Circle::new(post, 3.0 * drawn),
                round(post, 4.0 * drawn, [rail, plank, worn]),
            );
        }
    }

    /// The lamps in a garden's corners and those in a maze.
    fn lamps(&self, painter: &mut Painter<'_>, plan: &Plan) {
        let Field { view, place, .. } = *self.field;
        let by = place.left().min(place.top()) / 2.0;
        let (right, bottom) = (view.width - by, view.height - by);
        let corners = [(by, by), (right, by), (by, bottom), (right, bottom)];
        for (x, y) in corners {
            self.kit.lamp(painter, Point::new(x, y));
        }
        for cell in plan.where_is(|tile| tile == Tile::Lamp) {
            self.kit.lamp(painter, self.field.middle(cell));
        }
    }

    /// Draws a gate that still waits for `left` of its `after` berries, and
    /// is `open` of the way, from 0 to 1.
    ///
    /// Its bars have a hollow for each berry it waits for, which fills as
    /// they are eaten.
    pub(crate) fn gate(&self, painter: &mut Painter<'_>, plan: &Plan, gate: Gate) {
        let (field, drawn) = (self.field, self.field.drawn());
        let place = field.rect(gate.cell);
        let [plank, worn, rail, edge] = self.palette.wood;
        // The bars sink into the ground as it opens.
        let bars = (1.0 - gate.open).clamp(0.0, 1.0);
        if bars > 0.0 {
            painter.opacity(bars as f32, |painter| {
                let leaf = place.inset(1.0 * drawn);
                painter.shadow(
                    &leaf,
                    &Shadow::new(Vector::new(0.0, 2.0 * drawn), 5.0 * drawn, black(0.5)),
                );
                painter.fill(&leaf, edge);
                let each = leaf.height() / 3.0;
                for number in 0..3 {
                    let corner =
                        leaf.origin + Vector::new(0.0, f64::from(number) * each + 0.6 * drawn);
                    let bar = Rect::new(corner, Size::new(leaf.width(), each - 1.2 * drawn));
                    let color = if number == 1 { plank } else { worn };
                    painter.fill(&RoundedRect::new(bar, 1.5 * drawn), color);
                }
                self.berries_on(painter, place.center(), gate);
            });
        }
        // A post at each end of a row of gates.
        for way in [Direction::Left, Direction::Right] {
            if matches!(plan.beside(gate.cell, way), Some(Tile::Gate(_))) {
                continue;
            }
            let to = step(way).x * (field.cell / 2.0 - 1.5 * drawn);
            let post = Rect::new(
                place.center() + Vector::new(to - 2.5 * drawn, -field.cell / 2.0 - 1.0 * drawn),
                Size::new(5.0 * drawn, field.cell + 2.0 * drawn),
            );
            painter.fill(&RoundedRect::new(post, 2.0 * drawn), edge);
            painter.fill(&RoundedRect::new(post.inset(0.8 * drawn), 1.5 * drawn), rail);
        }
    }

    /// The hollows of a gate, at most two rows of four.
    fn berries_on(&self, painter: &mut Painter<'_>, middle: Point, gate: Gate) {
        let drawn = self.field.drawn();
        for (at, filled) in gate.hollows(5.6 * drawn, 8.0 * drawn) {
            let at = middle + at;
            painter.fill(&Circle::new(at, 2.7 * drawn), self.palette.wood[3]);
            if filled {
                let [lit, own, shaded] = self.palette.berry;
                let lit = round(at, 3.2 * drawn, [lit, own, shaded]);
                painter.fill(&Circle::new(at, 2.2 * drawn), lit);
            }
        }
    }
}

/// A gate as a frame shows it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Gate {
    pub(crate) cell: Cell,
    /// The berries that open it, and how many it still waits for.
    pub(crate) after: u32,
    pub(crate) left: u32,
    /// How far it is open, from 0 to 1.
    pub(crate) open: f64,
}

impl Gate {
    /// Where its hollows are round its middle, `across` and `down` apart,
    /// and whether each is filled: at most two rows of four.
    pub(super) fn hollows(self, across: f64, down: f64) -> impl Iterator<Item = (Vector, bool)> {
        let count = self.after.min(8);
        let rows = count.div_ceil(4);
        let eaten = self.after.saturating_sub(self.left);
        (0..count).map(move |number| {
            let (x, y) =
                (f64::from(number % 4) - 1.5, f64::from(number / 4) - f64::from(rows - 1) / 2.0);
            (Vector::new(x * across, y * down), number < eaten)
        })
    }
}

/// The head of an arrow that points `way`, `back` behind `middle`.
pub(super) fn arrow(middle: Point, way: Direction, back: f64, size: f64) -> Path {
    let (on, side) = (step(way), step(right_of(way)));
    let at = |along: f64, across: f64| {
        middle
            + Vector::new(
                on.x * (along - back) + side.x * across,
                on.y * (along - back) + side.y * across,
            )
    };
    let mut path = Path::new();
    path.move_to(at(-size * 0.4, -size * 0.75));
    path.line_to(at(size * 0.4, 0.0));
    path.line_to(at(-size * 0.4, size * 0.75));
    path
}

/// A gradient down `place`.
fn fade(place: Rect, top: Color, bottom: Color) -> Gradient {
    let down = Point::new(place.left(), place.bottom());
    Gradient::linear(place.origin, down, [(0.0, top), (1.0, bottom)])
}

/// The light on a hedge that lies as long as it likes.
fn lit_from_above(place: Rect) -> Gradient {
    let down = Point::new(place.left(), place.bottom());
    let stops = [(0.0, white(0.13)), (0.5, black(0.0)), (1.0, black(0.28))];
    Gradient::linear(place.origin, down, stops)
}
