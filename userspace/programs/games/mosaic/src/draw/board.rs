// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A board as it is seen: open and closed tiles, flags, the mines after a
//! loss with what "Why?" points at, and the picture that spreads over it
//! after a win.

use std::rc::Rc;

use dukui::CanvasCx;
use dukui::layout::{Point, Rect, RoundedRect, Size};
use dukui::render::{Mask, Painter, Pose, Sprite, StrokeStyle};
use dukui::style::{Color, Gradient};

use super::field::Field;
use super::kit::{Kept, Kit};
use super::look::Look;
use super::small::spread;
use crate::rules::Cell;
use crate::rules::seen::{Seen, Tile};
use crate::say::RINGS;

/// The colors of the first rings, which a reason names its numbers by, and
/// what is drawn round each so that it shows on every ground.
const RING_COLORS: [Color; RINGS] =
    [Color::rgb8(255, 184, 102), Color::rgb8(141, 189, 245), Color::rgb8(246, 158, 208)];
const RING_EDGE: Color = Color::rgb8(26, 14, 0);
/// How wide the edge of the picture is as it spreads, in tiles.
const SOFT: f64 = 1.6;

/// What "Why?" points at.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Marks {
    /// The numbers of the reason, in the order of their rings.
    pub(crate) rings: Vec<Cell>,
    /// The tiles that were safe.
    pub(crate) safe: Vec<Cell>,
}

/// A board and how it is to show.
#[derive(Clone, Debug)]
pub(crate) struct Shown<'a> {
    pub(crate) seen: &'a Seen,
    /// Whether the picture shows through the open tiles.
    pub(crate) picture: bool,
    pub(crate) marks: &'a Marks,
    /// The tiles that are held down.
    pub(crate) held: &'a [Cell],
    /// Where the picture spreads from after a win, and how much of its time
    /// is over, from 0 to 1.
    pub(crate) won: Option<(Cell, f64)>,
}

/// What draws a board.
pub(crate) struct Easel<'a> {
    pub(crate) kept: &'a Kept,
    pub(crate) field: Field,
    pub(crate) look: Look,
}

impl Easel<'_> {
    /// Draws `shown`.
    pub(crate) fn draw(&self, painter: &mut Painter<'_>, cx: &CanvasCx<'_, '_>, shown: &Shown<'_>) {
        let kit = self.kept.kit(shown.seen, &self.field, self.look, shown.picture, cx);
        let done = shown.won.map_or(0.0, |(_, part)| part);
        if done >= 1.0 {
            painter.sprite(&kit.picture, self.field.rect().center());
            return;
        }
        self.tiles(painter, &kit, shown);
        if let Some((last, part)) = shown.won {
            self.spread(painter, &kit, last, part);
        }
        self.point_at(painter, shown);
    }

    /// The picture of the board `shown`, in its own colors.
    pub(crate) fn picture(&self, shown: &Shown<'_>, cx: &CanvasCx<'_, '_>) -> Sprite {
        self.kept.kit(shown.seen, &self.field, self.look, shown.picture, cx).picture.clone()
    }

    /// The tiles, each of which lies on the open board.
    fn tiles(&self, painter: &mut Painter<'_>, kit: &Rc<Kit>, shown: &Shown<'_>) {
        painter.sprite(&kit.open, self.field.rect().center());
        let grid = self.field.grid;
        let mut blown = None;
        for (at, &tile) in shown.seen.tiles.iter().enumerate() {
            let cell = grid.cell(at);
            let middle = self.field.place(cell).center();
            let held = shown.held.contains(&cell);
            let mut closed = |mark| {
                painter.sprite(kit.glaze(cell, grid), middle);
                if let Some(mark) = mark {
                    painter.sprite(mark, middle);
                }
            };
            match tile {
                // A tile that is held down looks as it will once it is open.
                Tile::Closed if held => self.hollow(painter, cell),
                Tile::Closed => closed(None),
                Tile::Flagged | Tile::Marked => closed(Some(&kit.flag)),
                Tile::Wrong => {
                    closed(Some(&kit.flag));
                    self.cross(painter, cell);
                }
                Tile::Open(number) => {
                    if let Some(number) = kit.number(number) {
                        painter.sprite(number, middle);
                    }
                }
                Tile::Mine => painter.sprite(&kit.mine, middle),
                Tile::Blown => blown = Some(middle),
            }
        }
        if let Some(middle) = blown {
            // Its light reaches its neighbors and lies under the mine, which
            // stays dark.
            if let Some(glow) = &kit.glow {
                painter.sprite(glow, Pose::at(middle).as_light());
            }
            painter.sprite(&kit.blown, middle);
        }
    }

    /// A tile that is held down.
    fn hollow(&self, painter: &mut Painter<'_>, cell: Cell) {
        let place = self.field.place(cell).outset(-1.0);
        let shade = match self.look {
            Look::Dark => Color::rgb8(150, 200, 220).with_alpha(0.12),
            Look::Light => Color::rgb8(20, 60, 90).with_alpha(0.14),
            Look::Contrast(contrast) => contrast.line,
        };
        painter.fill(&RoundedRect::new(place, self.field.cell * 0.12), shade);
    }

    /// The cross over a flag where no mine was.
    fn cross(&self, painter: &mut Painter<'_>, cell: Cell) {
        let place = self.field.place(cell).outset(-self.field.cell * 0.2);
        let color = match self.look {
            Look::Contrast(contrast) => contrast.ink,
            Look::Dark | Look::Light => Color::rgb8(20, 10, 10),
        };
        let style = StrokeStyle::new((self.field.cell * 0.09).max(1.5));
        for (from, to) in [
            (Point::new(place.left(), place.top()), Point::new(place.right(), place.bottom())),
            (Point::new(place.right(), place.top()), Point::new(place.left(), place.bottom())),
        ] {
            let mut path = dukui::layout::Path::new();
            path.move_to(from);
            path.line_to(to);
            painter.stroke(&path, color, &style);
        }
    }

    /// The picture in its colors, as far as it has spread from `last`.
    fn spread(&self, painter: &mut Painter<'_>, kit: &Rc<Kit>, last: Cell, part: f64) {
        let from = self.field.place(last).center();
        let rect = self.field.rect();
        let far = |x: f64, y: f64| ((x - from.x).powi(2) + (y - from.y).powi(2)).sqrt();
        let farthest = [rect.left(), rect.right()]
            .into_iter()
            .flat_map(|x| [far(x, rect.top()), far(x, rect.bottom())])
            .fold(0.0, f64::max);
        let soft = SOFT * self.field.cell;
        let radius = ((farthest + soft) * spread(part)).max(1.0);
        let whole = (1.0 - soft / radius).clamp(0.0, 1.0);
        let opaque = Color::rgb8(255, 255, 255);
        let stops = [(0.0, opaque), (whole, opaque), (1.0, opaque.with_alpha(0.0))];
        let mask = Mask::gradient(Gradient::radial(from, radius, stops));
        painter.layer(1.0, Some(mask), |painter| painter.sprite(&kit.picture, rect.center()));
    }

    /// The rings and the safe tiles of a reason.
    fn point_at(&self, painter: &mut Painter<'_>, shown: &Shown<'_>) {
        for &cell in &shown.marks.safe {
            let tile = RoundedRect::new(self.field.place(cell).outset(-2.0), 4.0);
            match (self.look, self.look.palette()) {
                (Look::Contrast(contrast), _) => {
                    painter.fill(&tile, contrast.ground);
                    painter.stroke(&tile, contrast.mark, &StrokeStyle::new(3.0));
                }
                (_, Some(palette)) => {
                    painter.fill(&tile, palette.safe);
                    painter.stroke(&tile, palette.safe_edge, &StrokeStyle::new(2.2));
                }
                (_, None) => {}
            }
        }
        for (at, &cell) in shown.marks.rings.iter().enumerate() {
            // More numbers than there are colors are named together.
            let color = RING_COLORS.get(at).unwrap_or(&RING_COLORS[0]);
            let color = match self.look {
                Look::Contrast(contrast) => contrast.mark,
                Look::Dark | Look::Light => *color,
            };
            ring(painter, self.field.place(cell), color);
        }
    }
}

/// A ring round a tile that shows on every ground.
pub(crate) fn ring(painter: &mut Painter<'_>, place: Rect, color: Color) {
    let ring = RoundedRect::new(
        Rect::new(
            Point::new(place.left() + 1.0, place.top() + 1.0),
            Size::new(place.size.width - 2.0, place.size.height - 2.0),
        ),
        4.0,
    );
    painter.stroke(&ring, RING_EDGE, &StrokeStyle::new(5.0));
    painter.stroke(&ring, color, &StrokeStyle::new(2.6));
}

/// The color of the ring the keyboard moves.
pub(crate) const KEYBOARD: Color = RING_COLORS[0];
