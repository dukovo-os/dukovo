// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What stands still on the pages: walls as small pictures, a place with
//! rubble on its ground, and one thing alone.

use dukui::Canvas;
use dukui::layout::{Point, Rect, RoundedRect, Size, Vector};
use dukui::prelude::canvas;
use dukui::render::{Painter, Transform};

use super::heap::Piece;
use super::look::Look;
use super::{bricks, kit, places};
use crate::rules::Brick;
use crate::rules::field::{BRICK_HEIGHT, BRICK_WIDTH, WIDTH};
use crate::walls::{Cell, Material, Place, Wall};

/// The brick that `material` is before anything hit it.
fn whole(material: Material) -> Brick {
    Brick { material, cracked: false }
}

/// Draws `place` over a view of `size`; in high contrast its ground alone.
pub(crate) fn scene(painter: &mut Painter<'_>, look: Look, size: Size, place: Place) {
    match look {
        Look::Colors(palette) => places::place(painter, palette, size, place),
        Look::Contrast(contrast) => {
            painter.fill(&Rect::new(Point::default(), size), contrast.ground);
        }
    }
}

/// Draws the bricks of `wall` with the top left cell's corner at `corner` and
/// cells of `cell`.
pub(crate) fn bricks_of(
    painter: &mut Painter<'_>,
    look: Look,
    wall: &Wall,
    corner: Point,
    cell: Size,
) {
    for (at, material) in wall.bricks() {
        let place = brick_at(at, corner, cell);
        let unit = cell.width / f64::from(BRICK_WIDTH);
        bricks::brick(painter, look, place, unit, whole(material), at.index() as u64 % 4 + 11);
    }
}

/// Where the brick at `cell` is of a wall whose cells are `size`.
pub(crate) fn brick_at(cell: Cell, corner: Point, size: Size) -> Rect {
    let by = Vector::new(f64::from(cell.column) * size.width, f64::from(cell.row) * size.height);
    Rect::new(corner + by, size)
}

/// Draws `wall` in its place, as wide as the view: the small pictures of the
/// levels and of a person's own walls.
pub(crate) fn wall(painter: &mut Painter<'_>, look: Look, size: Size, wall: &Wall) {
    scene(painter, look, size, wall.place());
    let unit = size.width / f64::from(WIDTH);
    let cell = Size::new(f64::from(BRICK_WIDTH) * unit, f64::from(BRICK_HEIGHT) * unit);
    let top = (size.height - cell.height * 14.0).clamp(0.0, 30.0 * unit);
    bricks_of(painter, look, wall, Point::new(0.0, top), cell);
}

/// Draws one brick of `material` over `place`.
pub(crate) fn one(painter: &mut Painter<'_>, look: Look, place: Rect, material: Material) {
    let unit = place.width() / f64::from(BRICK_WIDTH);
    bricks::brick(painter, look, place, unit, whole(material), 11);
}

/// Draws one brick of `material` over the whole view. Glass has a night sky
/// behind it as in the field: on a light ground there is little to see of it.
pub(crate) fn sample(painter: &mut Painter<'_>, look: Look, size: Size, material: Material) {
    let place = Rect::new(Point::default(), size);
    if let Look::Colors(palette) = look
        && material == Material::Glass
    {
        let unit = size.width / f64::from(BRICK_WIDTH);
        let [night, ..] = palette.sky(Place::Summit);
        painter.fill(&RoundedRect::new(place.inset(unit), 3.0 * unit), night);
    }
    one(painter, look, place, material);
}

/// Draws `pieces` on the ground of a view of `size`, whose lengths are
/// `unit` pixels each.
pub(crate) fn rubble(
    painter: &mut Painter<'_>,
    look: Look,
    size: Size,
    unit: f64,
    pieces: &[Piece],
) {
    let Look::Colors(palette) = look else { return };
    for piece in pieces {
        let at = Point::new(piece.at.0 * unit, size.height - piece.at.1 * unit);
        let place =
            Transform::rotate(piece.turn).then(&Transform::translate(Vector::new(at.x, at.y)));
        painter.transform(place, |painter| {
            kit::piece(painter, palette, piece.material, piece.shape, Point::default(), unit);
        });
    }
}

/// An element that shows what `draw` draws in the size and the look it has.
/// It is drawn again when `key` changes, and needs a description for the
/// screen reader.
pub(crate) fn picture<C, K: PartialEq + Clone + 'static>(
    key: &K,
    draw: impl Fn(&mut Painter<'_>, Look, Size) + 'static,
) -> Canvas<C> {
    canvas(move |painter, cx| {
        let look = Look::of(cx.scheme(), |token| cx.color(token));
        draw(painter, look, cx.size());
    })
    .redraw_when(key)
}
