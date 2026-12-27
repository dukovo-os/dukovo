// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A snake on its way from cell to cell.
//!
//! The rules move a snake a whole cell at a time. Here its head and tail are
//! drawn on their way to where the rules have them already, so it glides.
//! What lies between them stands still: a kept picture a cell (straight or
//! bent), which costs nothing to draw where nothing changed. Only the head,
//! the bend it leaves, the pointed tail and the marks on its back, which
//! travel with it, are drawn in each frame.

mod way;

use std::f64::consts::FRAC_PI_2;
use std::hash::Hash;

use dukui::layout::{Circle, Path, Point, Size, Vector};
use dukui::render::{Painter, Pose, Sprite, StrokeStyle, Transform};
use dukui::style::{Color, Gradient};

use self::way::{Spot, Stretch, spot, thick, turn, way, with_taper};
use super::field::{Field, step};
use super::kit::{black, ellipse, white};
use super::look::{Contrast, Palette, Skin};
use crate::rules::seen::Part;
use crate::rules::{Cell, Direction, Player};

/// Half a body's width, in cells.
const HALF: f64 = 0.39;
/// How far apart the marks on a back are, in cells, and how far the first
/// is behind the middle of the head.
const MARKS: f64 = 0.5;
const FIRST_MARK: f64 = 0.62;
/// How far a stretch goes on over the next one, in cells: its upper layers
/// are drawn a little higher than its edge, which must not leave a gap where
/// a snake goes up.
const OVER: f64 = 0.1;
/// The parts at the tail that are drawn anew: no fewer reach past where it
/// is as thick as the body.
const TAIL: usize = 3;

/// A snake as a frame shows it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Gliding<'a> {
    pub(crate) player: Player,
    /// From the head to the tail, where the rules have them.
    pub(crate) parts: &'a [Part],
    /// The place the tail left with this move; none if the snake grew.
    pub(crate) left: Option<Part>,
    /// How much of the move is done, from 0 to 1.
    pub(crate) done: f64,
    /// Where the eyes look: the turn that waits, or none for straight on.
    pub(crate) looks: Option<Direction>,
    /// How far the tongue is out, from 0 to 1.
    pub(crate) tongue: f64,
}

impl<'a> Gliding<'a> {
    /// A snake that lies still.
    pub(crate) fn still(player: Player, parts: &'a [Part]) -> Gliding<'a> {
        Gliding { player, parts, left: None, done: 1.0, looks: None, tongue: 1.0 }
    }

    /// Where the middle of its head is.
    pub(super) fn head(&self, field: &Field) -> Option<Point> {
        head_of(field, self).map(|(at, _)| at)
    }

    /// The bridges it is under, or just comes out from.
    pub(super) fn under(&self) -> impl Iterator<Item = Cell> + use<'a> {
        let parts = self.parts.iter().copied().chain(self.left);
        parts.filter(|part| part.under).map(|part| part.cell)
    }
}

/// How a snake is painted. The two differ by the marks on their backs, so
/// that neither is known by its color alone.
#[derive(Clone, Copy, Debug)]
enum Coat {
    /// In a garden's colors, with its tongue's.
    Colors(Skin, Color),
    /// In high contrast.
    Plain(Contrast),
}

/// The kept pictures of one snake's body.
pub(super) struct Skinned {
    coat: Coat,
    player: Player,
    /// A cell of the body from each side to each other one, by [`piece`].
    pieces: Vec<Sprite>,
    /// The shadow each throws, which lies under all of them.
    shadows: Vec<Sprite>,
    mark: Sprite,
}

/// The number of the piece that comes in going `heading` and leaves going
/// `on`.
fn piece(heading: Direction, on: Direction) -> usize {
    heading as usize * 4 + on as usize
}

impl Skinned {
    /// The body of `player` in a garden's colors.
    pub(super) fn in_colors(field: &Field, palette: &Palette, player: Player) -> Skinned {
        let skin = match player {
            Player::Leaf => palette.leaf,
            Player::River => palette.river,
        };
        Skinned::new(field, Coat::Colors(skin, palette.tongue), player)
    }

    /// The body of `player` in high contrast: Leaf's is full, River's an
    /// outline with bands.
    pub(super) fn plain(field: &Field, contrast: Contrast, player: Player) -> Skinned {
        Skinned::new(field, Coat::Plain(contrast), player)
    }

    fn new(field: &Field, coat: Coat, player: Player) -> Skinned {
        let mut body = Skinned {
            coat,
            player,
            pieces: Vec::new(),
            shadows: Vec::new(),
            mark: mark(field, coat, player),
        };
        // A shadow falls out of its cell. Its picture's sides are on whole
        // pixels as the cell's are, so the shadows of two cells meet with no
        // seam.
        let cell = field.cell;
        let around = cell + 2.0 * (cell / 2.0 * field.scale).ceil() / field.scale;
        let sprites = |side: f64, over: f64, draw: &dyn Fn(&mut Painter<'_>, Stretch<'_>)| {
            let ways =
                Direction::ALL.into_iter().flat_map(|from| Direction::ALL.map(|on| (from, on)));
            ways.map(|(from, on)| {
                let through = through(Point::new(side / 2.0, side / 2.0), (cell, over), from, on);
                Sprite::draw(Size::new(side, side), field.scale, |painter| {
                    draw(painter, Stretch { way: &through, tip: false, cell });
                })
            })
            .collect()
        };
        body.pieces =
            sprites(cell, OVER, &|painter, stretch| body.stretch(painter, field, stretch));
        body.shadows = sprites(around, 0.0, &|painter, stretch| shadow_of(painter, field, stretch));
        body
    }

    /// Draws a stretch of the body, its edge first and its light last.
    fn stretch(&self, painter: &mut Painter<'_>, field: &Field, stretch: Stretch<'_>) {
        let (cell, half, drawn) = (field.cell, HALF * field.cell, field.drawn());
        match self.coat {
            Coat::Colors([edge, back, light, shade, _], _) => {
                painter.fill(&stretch.outline(half, 1.6 * drawn), edge);
                painter.fill(&stretch.outline(half, 0.0), shade);
                let mut raised = |width: f64, up: f64, color: Color| {
                    let up = Transform::translate(Vector::new(0.0, -up));
                    painter.transform(up, |painter| {
                        painter.fill(&stretch.outline(half * width, 0.0), color);
                    });
                };
                raised(0.86, 0.02 * cell, Color::mix(shade, back, 0.8));
                raised(0.60, 0.055 * cell, Color::mix(back, light, 0.75));
                raised(0.17, 0.5 * half, white(0.16));
            }
            Coat::Plain(Contrast { ground, ink, .. }) => {
                painter.fill(&stretch.outline(half, 1.0 * drawn), ink);
                if self.player == Player::River {
                    painter.fill(&stretch.outline(half * 0.72, 0.0), ground);
                }
            }
        }
    }

    /// Draws the shadow of `snake`, which lies under everything of it.
    pub(super) fn shadow(&self, painter: &mut Painter<'_>, field: &Field, snake: &Gliding<'_>) {
        if matches!(self.coat, Coat::Plain(_)) {
            return;
        }
        for (_, cell, piece) in resting(snake) {
            painter.sprite(&self.shadows[piece], Pose::at(field.middle(cell)));
        }
        let (front, rear) = (front(field, snake, 0.0), rear(field, snake, 0.0));
        let stretch = |way, tip| Stretch { way, tip, cell: field.cell };
        let id = self.player as u8;
        Skinned::end(painter, field, ("shadow of head", id), snake.parts.first(), |painter| {
            shadow_of(painter, field, stretch(&front, false));
            if let Some((head, _)) = head_of(field, snake) {
                let round = Circle::new(head + falls(field), field.cell * 0.42);
                painter.fill(&round, black(0.24));
            }
        });
        Skinned::end(painter, field, ("shadow of tail", id), tail_of(snake), |painter| {
            shadow_of(painter, field, stretch(&rear, true));
        });
    }

    /// Draws `snake`; all of it, or with `deck` only what goes over the
    /// bridge in that cell.
    pub(super) fn body(
        &self,
        painter: &mut Painter<'_>,
        field: &Field,
        snake: &Gliding<'_>,
        deck: Option<Cell>,
    ) {
        let parts = snake.parts;
        let drawn = |at: usize| {
            deck.is_none_or(|deck| {
                parts.get(at).is_some_and(|part| part.cell == deck && !part.under)
            })
        };
        for (_, cell, piece) in resting(snake).filter(|(at, ..)| drawn(*at)) {
            painter.sprite(&self.pieces[piece], Pose::at(field.middle(cell)));
        }
        let rears = (parts.len().saturating_sub(TAIL)..parts.len()).any(drawn);
        let fronts = (0..2).any(drawn);
        let id = (self.player as u8, deck.map(|cell| (cell.x, cell.y)));
        if rears {
            let rear = rear(field, snake, OVER);
            let stretch = Stretch { way: &rear, tip: true, cell: field.cell };
            Skinned::end(painter, field, ("rear", id), tail_of(snake), |painter| {
                self.stretch(painter, field, stretch);
            });
        }
        if fronts {
            let front = front(field, snake, OVER);
            let stretch = Stretch { way: &front, tip: false, cell: field.cell };
            Skinned::end(painter, field, ("front", id), parts.first(), |painter| {
                self.stretch(painter, field, stretch);
            });
        }
        self.marks(painter, field, snake, deck);
        if fronts {
            Skinned::end(painter, field, ("head", id), parts.first(), |painter| {
                self.head(painter, field, snake);
            });
        }
    }

    /// Draws one end of a snake, round `part`, everywhere it shows.
    fn end(
        painter: &mut Painter<'_>,
        field: &Field,
        id: impl Hash,
        part: Option<&Part>,
        mut draw: impl FnMut(&mut Painter<'_>),
    ) {
        let Some(part) = part else { return };
        for (copy, by) in field.copies(part.cell).enumerate() {
            painter.part((&id, copy), |painter| {
                painter.transform(Transform::translate(by), &mut draw);
            });
        }
    }

    /// The marks along the back, which keep their distance to the head.
    fn marks(
        &self,
        painter: &mut Painter<'_>,
        field: &Field,
        snake: &Gliding<'_>,
        deck: Option<Cell>,
    ) {
        let whole = whole(field, snake);
        let Some(end) = whole.last().map(|spot| spot.along) else { return };
        let cell = field.cell;
        // What goes over a bridge goes along it, and what goes under it
        // across.
        let over = |spot: &Spot| {
            deck.is_none_or(|deck| {
                let along = snake.parts.iter().any(|part| {
                    let way = step(part.heading);
                    let same = (way.x * spot.angle.cos() + way.y * spot.angle.sin()).abs() > 0.7;
                    part.cell == deck && !part.under && same
                });
                along && field.rect(deck).outset(0.2 * cell).contains(field.within(spot.at))
            })
        };
        let mut along = end - FIRST_MARK * cell;
        while along > 0.45 * cell {
            if let Some(spot) = spot(&whole, along).filter(over) {
                let pose = Pose::at(field.within(spot.at));
                painter.sprite(&self.mark, pose.turned(spot.angle).sized(thick(along, cell)));
            }
            along -= MARKS * cell;
        }
    }

    fn head(&self, painter: &mut Painter<'_>, field: &Field, snake: &Gliding<'_>) {
        let Some((at, angle)) = head_of(field, snake) else { return };
        let size = field.cell / 2.0;
        let placed = Transform::rotate(angle).then(&Transform::translate(Vector::new(at.x, at.y)));
        // The eyes turn a little toward where it will go.
        let looks = snake.looks.map_or(0.0, |to| {
            let to = step(to);
            (to.y.atan2(to.x) - angle).sin()
        });
        painter.transform(placed, |painter| match self.coat {
            Coat::Colors(skin, tongue) => face(painter, size, skin, looks, (tongue, snake.tongue)),
            Coat::Plain(contrast) => plain_face(painter, size, contrast),
        });
    }
}

/// The way through a cell with `middle`, from the side it is entered by, and
/// `over` of a cell beyond both sides.
fn through(middle: Point, (cell, over): (f64, f64), from: Direction, on: Direction) -> Vec<Spot> {
    let (from, on, half) = (step(from), step(on), cell * (0.5 + over));
    let before = middle + Vector::new(-from.x * half, -from.y * half);
    let after = middle + Vector::new(on.x * half, on.y * half);
    way(&[before, middle, after], &[cell / 2.0])
}

/// How far beside a body its shadow is, in whole pixels.
fn falls(field: &Field) -> Vector {
    let whole = |length: f64| (length * field.drawn() * field.scale).round() / field.scale;
    Vector::new(whole(2.0), whole(6.0))
}

/// The soft shadow of a stretch, as two hard ones.
fn shadow_of(painter: &mut Painter<'_>, field: &Field, stretch: Stretch<'_>) {
    painter.transform(Transform::translate(falls(field)), |painter| {
        for (width, alpha) in [(1.12, 0.2), (0.92, 0.24)] {
            painter.fill(&stretch.outline(HALF * field.cell * width, 0.0), black(alpha));
        }
    });
}

/// A mark on a back that goes right: Leaf's is a diamond and River's a band.
fn mark(field: &Field, coat: Coat, player: Player) -> Sprite {
    let half = HALF * field.cell;
    let middle = Point::new(half, half);
    let (dark, bright) = match coat {
        Coat::Colors([_, _, _, shade, pattern], _) => {
            (shade.with_alpha(0.82), pattern.with_alpha(0.55))
        }
        Coat::Plain(Contrast { ground, ink, .. }) if player == Player::Leaf => (ground, ink),
        Coat::Plain(Contrast { ink, .. }) => (ink, ink),
    };
    let diamond = |across: f64, along: f64| {
        let mut path = Path::new();
        path.move_to(middle + Vector::new(-along * half, 0.0));
        path.line_to(middle + Vector::new(0.0, -across * half));
        path.line_to(middle + Vector::new(along * half, 0.0));
        path.line_to(middle + Vector::new(0.0, across * half));
        path.close();
        path
    };
    Sprite::draw(Size::new(half * 2.0, half * 2.0), field.scale, |painter| match player {
        Player::Leaf => {
            painter.fill(&diamond(0.62, 0.52), dark);
            painter.fill(&diamond(0.32, 0.26), bright);
        }
        Player::River => {
            // Bent back a little, as scales lie.
            let mut band = Path::new();
            band.move_to(middle + Vector::new(-0.22 * half, -0.66 * half));
            band.quad_to(
                middle + Vector::new(0.42 * half, 0.0),
                middle + Vector::new(-0.22 * half, 0.66 * half),
            );
            painter.stroke(&band, dark, &StrokeStyle::new(0.40 * half));
            painter.stroke(&band, bright, &StrokeStyle::new(0.13 * half));
        }
    })
}

/// A head at the origin that goes right, half a cell of `s` large. The eyes
/// look `looks` to its right, and the tongue has its color and how far it is
/// out.
fn face(
    painter: &mut Painter<'_>,
    s: f64,
    [edge, back, light, shade, _]: Skin,
    looks: f64,
    (tongue, out): (Color, f64),
) {
    let at = |x: f64, y: f64| Point::new(x * s, y * s);
    if out > 0.0 {
        let mut path = Path::new();
        let tip = 1.0 + 0.5 * out;
        path.move_to(at(0.9, 0.0));
        path.line_to(at(tip, 0.0));
        path.line_to(at(tip + 0.22, -0.16));
        path.move_to(at(tip, 0.0));
        path.line_to(at(tip + 0.22, 0.16));
        painter.stroke(&path, tongue, &StrokeStyle::new(0.14 * s));
    }
    let oval = |x: f64, y: f64| ellipse(at(0.12, 0.0), Vector::new(x * s, y * s), 0.0);
    painter.fill(&oval(1.05, 0.92), edge);
    let stops = [(0.0, light), (0.5, back), (1.0, shade)];
    painter.fill(&oval(0.95, 0.82), Gradient::radial(at(-0.1, -0.25), 1.3 * s, stops));
    for side in [-1.0, 1.0] {
        let dot = |x: f64, y: f64, radius: f64| Circle::new(at(x, y), radius * s);
        let to = side * 0.40 + looks * 0.09;
        painter.fill(&dot(0.38, side * 0.42, 0.30), edge);
        painter.fill(&dot(0.40, side * 0.42, 0.26), white(1.0));
        painter.fill(&dot(0.49, to, 0.14), Color::rgb8(16, 21, 28));
        painter.fill(&dot(0.53, to - 0.05, 0.05), white(1.0));
    }
}

/// A head in high contrast.
fn plain_face(painter: &mut Painter<'_>, s: f64, contrast: Contrast) {
    painter.fill(&Circle::new(Point::new(0.0, 0.0), 0.96 * s), contrast.ground);
    painter.fill(&Circle::new(Point::new(0.0, 0.0), 0.88 * s), contrast.mark);
    for side in [-0.31, 0.31] {
        painter.fill(&Circle::new(Point::new(0.23 * s, side * s), 0.19 * s), contrast.ground);
    }
}

/// The parts that stand still: the number of each, its cell and its piece.
/// The first is the third of the snake.
fn resting<'a>(snake: &Gliding<'a>) -> impl Iterator<Item = (usize, Cell, usize)> + use<'a> {
    let parts = snake.parts;
    let end = parts.len().saturating_sub(TAIL).max(2).min(parts.len());
    parts[..end]
        .windows(2)
        .enumerate()
        .skip(1)
        .map(|(at, pair)| (at + 1, pair[1].cell, piece(pair[1].heading, pair[0].heading)))
}

/// The middles of the cells `parts` lie on, from the first on, as one way: a
/// snake that goes round a side of the garden goes on beyond it here. `from`
/// is where the first is.
fn unwrapped(parts: &[Part], from: Point, cell: f64) -> Vec<Point> {
    let mut at = from;
    let mut points = vec![at];
    for part in &parts[..parts.len().saturating_sub(1)] {
        let back = step(part.heading.back());
        at += Vector::new(back.x * cell, back.y * cell);
        points.push(at);
    }
    points
}

fn toward(from: Point, to: Point, part: f64) -> Point {
    Point::new(from.x + (to.x - from.x) * part, from.y + (to.y - from.y) * part)
}

/// How far the bend behind the head is rounded. It opens as the head moves
/// on, so that the head is in the middle of a cell when it turns.
fn bend(field: &Field, done: f64) -> f64 {
    field.cell * 0.5 * done.clamp(0.0, 1.0)
}

/// The part round which the tail's end is drawn.
fn tail_of<'a>(snake: &Gliding<'a>) -> Option<&'a Part> {
    snake.parts.get(snake.parts.len().saturating_sub(2))
}

/// Whether a snake has parts between those at its two ends.
fn has_middle(snake: &Gliding<'_>) -> bool {
    snake.parts.len() >= TAIL + 2
}

/// The way from the end of what stands still to the middle of the head: the
/// second part, and as much of the first as the move has done. It begins
/// `over` of a cell early.
fn front(field: &Field, snake: &Gliding<'_>, over: f64) -> Vec<Spot> {
    let parts = snake.parts;
    if !has_middle(snake) {
        return Vec::new();
    }
    let (cell, half) = (field.cell, field.cell * (0.5 + over));
    let points = unwrapped(&parts[..2], field.middle(parts[0].cell), cell);
    let back = step(parts[1].heading.back());
    let from = points[1] + Vector::new(back.x * half, back.y * half);
    let to = toward(points[1], points[0], snake.done);
    way(&[from, points[1], to], &[bend(field, snake.done)])
}

/// The tail's end, from its tip to what stands still; all of a snake too
/// short to have anything between. It goes `over` of a cell too far.
fn rear(field: &Field, snake: &Gliding<'_>, over: f64) -> Vec<Spot> {
    if !has_middle(snake) {
        return with_taper(whole(field, snake), field.cell);
    }
    let (before, tail) = snake.parts.split_at(snake.parts.len() - TAIL);
    let half = field.cell * (0.5 + over);
    let mut points = unwrapped(tail, field.middle(tail[0].cell), field.cell);
    let on = before.last().map_or(Vector::new(0.0, 0.0), |part| step(part.heading));
    points.insert(0, points[0] + Vector::new(on.x * half, on.y * half));
    points.reverse();
    with_taper(from_tip(points, field, snake, None), field.cell)
}

/// The way of a whole snake, from the tip of its tail to its head.
fn whole(field: &Field, snake: &Gliding<'_>) -> Vec<Spot> {
    let Some(head) = snake.parts.first() else { return Vec::new() };
    let mut points = unwrapped(snake.parts, field.middle(head.cell), field.cell);
    if points.len() > 1 {
        points[0] = toward(points[1], points[0], snake.done);
    }
    points.reverse();
    from_tip(points, field, snake, Some(snake.done))
}

/// The way through `points`, which begin with the middle of the last part's
/// cell: the tip is still on its way there. `head` is how much of the move is
/// done if the last point is the head's.
fn from_tip(
    mut points: Vec<Point>,
    field: &Field,
    snake: &Gliding<'_>,
    head: Option<f64>,
) -> Vec<Spot> {
    let round = field.cell / 2.0;
    let mut radii = vec![round; points.len()];
    if let (Some(last), true) = (snake.parts.last(), snake.left.is_some()) {
        // The corner it leaves straightens behind it.
        let (back, by) = (step(last.heading.back()), (1.0 - snake.done) * field.cell);
        points.insert(0, points[0] + Vector::new(back.x * by, back.y * by));
        radii.insert(0, round * (1.0 - snake.done));
    }
    let corners = points.len().saturating_sub(2);
    if let (Some(done), true) = (head, corners > 0) {
        radii[corners - 1] = radii[corners - 1].min(bend(field, done));
    }
    way(&points, &radii)
}

/// Where the head is and the way it faces: it turns quickly, and has turned
/// before it is half way.
fn head_of(field: &Field, snake: &Gliding<'_>) -> Option<(Point, f64)> {
    let head = snake.parts.first()?;
    let heading = step(head.heading);
    let by = (snake.done - 1.0) * field.cell;
    let at = field.middle(head.cell) + Vector::new(heading.x * by, heading.y * by);
    let to = heading.y.atan2(heading.x);
    let from = snake.parts.get(1).map_or(to, |neck| {
        let way = step(neck.heading);
        way.y.atan2(way.x)
    });
    let turned = ((snake.done * 2.5).clamp(0.0, 1.0) * FRAC_PI_2).sin();
    Some((at, from + turn(from, to) * turned))
}
