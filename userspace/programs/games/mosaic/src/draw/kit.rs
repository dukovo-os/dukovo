// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a board is put together from: closed tiles in all their glazes,
//! numbers, the flag, the mines, and the picture under it all. Each is drawn
//! once for a size of tile, a look and a picture, and kept.

use std::cell::RefCell;
use std::f64::consts::TAU;
use std::rc::Rc;

use dukui::layout::{Circle, Path, Point, Rect, RoundedRect, Size};
use dukui::render::{Painter, Sprite, StrokeStyle};
use dukui::style::{Color, Gradient};
use dukui::{CanvasCx, TextStyle, Weight};

use super::field::Field;
use super::look::{Contrast, Look, Palette};
use super::small::{Laid, sharpness};
use crate::rules::seen::Seen;
use crate::rules::{Cell, Grid};

/// The steps of the glaze from one corner of the board to the other, and the
/// shades of each: enough that no eye finds the pattern.
const HUES: usize = 12;
const SHADES: usize = 6;
/// How much of white or of the dark a tile's own shade is at most.
const SHADE: f32 = 0.14;
/// Room round a closed tile, and the radius of its corners, as parts of its
/// side.
const GAP: f64 = 0.045;
const ROUND: f64 = 0.14;

const WHITE: Color = Color::rgb8(255, 255, 255);
/// The black under a number and round a mine.
const NIGHT: Color = Color::rgb8(4, 9, 14);

/// The kept pictures of a board.
pub(crate) struct Kit {
    /// The open board: the ground, the picture through it and the lines.
    pub(super) open: Sprite,
    /// The picture in its own colors.
    pub(super) picture: Sprite,
    glazes: Vec<Sprite>,
    numbers: Vec<Sprite>,
    pub(super) flag: Sprite,
    /// A mine's tile, that of the one pressed, and the light that throws.
    pub(super) mine: Sprite,
    pub(super) blown: Sprite,
    pub(super) glow: Option<Sprite>,
}

/// What a kit was drawn for.
#[derive(Clone, Debug, PartialEq)]
struct Wanted {
    grid: Grid,
    cell: f64,
    scale: f64,
    look: Look,
    /// The picture and its cut.
    picture: (u8, u32),
    /// Whether it shows through the open tiles.
    shows: bool,
}

/// The kit of the last board drawn, which the window keeps.
#[derive(Clone, Default)]
pub(crate) struct Kept(Rc<RefCell<Option<Made>>>);

/// A kit and what it was made for.
type Made = (Wanted, Rc<Kit>);

impl Kept {
    /// The scale of the display the board was drawn for last. A view has no
    /// way to ask for it, and where a press lands hangs on it.
    pub(crate) fn scale(&self) -> f64 {
        self.0.borrow().as_ref().map_or(1.0, |(wanted, _)| wanted.scale)
    }

    /// The kit for the board `seen` in `field`, drawn anew only when
    /// something about it is other than before.
    pub(super) fn kit(
        &self,
        seen: &Seen,
        field: &Field,
        look: Look,
        shows: bool,
        cx: &CanvasCx<'_, '_>,
    ) -> Rc<Kit> {
        let wanted = Wanted {
            grid: field.grid,
            cell: field.cell,
            scale: field.scale,
            look,
            picture: (seen.picture, seen.cut),
            shows,
        };
        let mut kept = self.0.borrow_mut();
        if let Some((had, kit)) = &*kept
            && *had == wanted
        {
            return Rc::clone(kit);
        }
        let kit = Rc::new(Kit::new(&wanted, field, cx));
        *kept = Some((wanted, Rc::clone(&kit)));
        kit
    }
}

impl Kit {
    fn new(wanted: &Wanted, field: &Field, cx: &CanvasCx<'_, '_>) -> Kit {
        let (side, scale) = (field.cell, field.scale);
        let square = Size::new(side, side);
        let draw = |f: &dyn Fn(&mut Painter<'_>)| Sprite::draw(square, scale, f);
        let picture = Laid::picture(wanted.picture.0, wanted.picture.1, field.grid);
        let numbers = (1..=8).map(|number| self::number(number, field, wanted.look, cx)).collect();
        let glow = wanted.look.palette().map(|palette| glow(side, scale, palette.glow));
        let (glazes, joint) = match wanted.look.palette() {
            Some(palette) => {
                let tile = |at| draw(&|painter| closed(painter, side, palette, at));
                ((0..HUES * SHADES).map(tile).collect(), palette.joint)
            }
            None => (Vec::new(), NIGHT),
        };
        let look = wanted.look;
        let hatch = |painter: &mut Painter<'_>| {
            if let Look::Contrast(contrast) = look {
                hatched(painter, side, contrast);
            }
        };
        let glazes = if glazes.is_empty() { vec![draw(&hatch)] } else { glazes };
        Kit {
            open: open(&picture, field, look, wanted.shows),
            picture: picture.sprite(field.size(), scale, joint, true),
            glazes,
            numbers,
            flag: draw(&|painter| flag(painter, side, look)),
            mine: draw(&|painter| mine_tile(painter, side, look, false)),
            blown: draw(&|painter| mine_tile(painter, side, look, true)),
            glow,
        }
    }

    /// The closed tile for `cell` of a board of `grid`.
    pub(super) fn glaze(&self, cell: Cell, grid: Grid) -> &Sprite {
        let along = f64::from(cell.x) / f64::from(grid.columns) * 0.6
            + f64::from(cell.y) / f64::from(grid.rows) * 0.4;
        let hue = ((along * HUES as f64) as usize).min(HUES - 1);
        // A number that looks like chance and is the same at every drawing.
        let mixed = (u32::from(cell.x) * 40 + u32::from(cell.y)).wrapping_mul(2_654_435_761);
        let shade = (mixed >> 16) as usize % SHADES;
        &self.glazes[(hue * SHADES + shade) % self.glazes.len()]
    }

    /// The picture of `number`, from 1 to 8.
    pub(super) fn number(&self, number: u8) -> Option<&Sprite> {
        self.numbers.get(usize::from(number).checked_sub(1)?)
    }
}

/// The whole board as if every tile were open and touched no mine.
fn open(picture: &Laid, field: &Field, look: Look, shows: bool) -> Sprite {
    let size = field.size();
    let whole = Rect::new(Point::default(), size);
    let (Some(palette), Some(shade)) = (look.palette(), look.shade()) else {
        return Sprite::draw(size, sharpness(size, field.scale), |painter| {
            if let Look::Contrast(contrast) = look {
                painter.fill(&whole, contrast.ground);
                lines(painter, field, contrast.line);
            }
        });
    };
    let [red, green, blue] = shade.ground;
    let ground = Color::rgb8(red, green, blue);
    Sprite::draw(size, sharpness(size, field.scale), |painter| {
        if shows {
            // A fifth of the picture through the ground, as
            // `pictures::Shade::under` has it: its tests hold the numbers to
            // 7 to 1 on just these colors.
            let colors = picture.colors.iter().map(|color| {
                let [red, green, blue] = color.srgb_channels().map(|part| (part * 255.0).round());
                let [red, green, blue] = shade.under([red as u8, green as u8, blue as u8]);
                Color::rgb8(red, green, blue)
            });
            let under = Laid { across: picture.across, colors: colors.collect() };
            under.draw(painter, whole, Color::mix(palette.joint, ground, 0.6), false);
        } else {
            painter.fill(&whole, ground);
        }
        lines(painter, field, palette.line);
    })
}

/// The lines between open tiles.
fn lines(painter: &mut Painter<'_>, field: &Field, color: Color) {
    let size = field.size();
    let line = 1.0 / field.scale.round().max(1.0);
    for column in 0..field.grid.columns {
        for edge in [0.0, field.cell - line] {
            let left = f64::from(column) * field.cell + edge;
            painter.fill(&Rect::new(Point::new(left, 0.0), Size::new(line, size.height)), color);
        }
    }
    for row in 0..field.grid.rows {
        for edge in [0.0, field.cell - line] {
            let top = f64::from(row) * field.cell + edge;
            painter.fill(&Rect::new(Point::new(0.0, top), Size::new(size.width, line)), color);
        }
    }
}

/// The number `number` in the middle of a tile.
fn number(number: usize, field: &Field, look: Look, cx: &CanvasCx<'_, '_>) -> Sprite {
    let side = field.cell;
    let color = match (look, look.shade()) {
        (Look::Contrast(contrast), _) => contrast.ink,
        (_, Some(shade)) => {
            let [red, green, blue] = shade.numbers[number - 1];
            Color::rgb8(red, green, blue)
        }
        (_, None) => WHITE,
    };
    // A tile is at most 72 pixels wide.
    let style = TextStyle::body().size((side * 0.64) as f32).weight(Weight::Bold);
    let layout = cx.layout_text(&number.to_string(), &style, None);
    let corner = Point::new((side - layout.width()) / 2.0, (side - layout.height()) / 2.0);
    Sprite::draw(Size::new(side, side), field.scale, |painter| {
        if look == Look::Dark {
            painter.blur(1.5, |painter| cx.draw_text(painter, &layout, corner, NIGHT));
        }
        cx.draw_text(painter, &layout, corner, color);
    })
}

/// The glaze of the tile at `at` among them all.
fn glaze_of(palette: &Palette, at: usize) -> Color {
    let (hue, shade) = (at / SHADES, at % SHADES);
    let base = Color::mix(palette.glaze[0], palette.glaze[1], (hue as f32 + 0.5) / HUES as f32);
    let toward = if shade % 2 == 0 { palette.lighter } else { palette.darker };
    Color::mix(base, toward, SHADE * (shade as f32 + 0.5) / SHADES as f32)
}

/// A closed tile, which covers all that is under it.
fn closed(painter: &mut Painter<'_>, side: f64, palette: &Palette, at: usize) {
    let base = glaze_of(palette, at);
    painter.fill(&square(side), palette.joint);
    let inner = Rect::new(
        Point::new(side * GAP, side * GAP),
        Size::new(side * (1.0 - 2.0 * GAP), side * (1.0 - 2.0 * GAP)),
    );
    let tile = RoundedRect::new(inner, side * ROUND);
    let stops = [
        (0.0, Color::mix(base, WHITE, 0.42)),
        (0.5, base),
        (1.0, Color::mix(base, Color::rgb8(6, 32, 48), 0.34)),
    ];
    let slant = Gradient::linear(Point::default(), Point::new(side * 0.3, side), stops);
    painter.fill(&tile, slant);
    painter.stroke(&tile, Color::mix(base, palette.edge, 0.62), &StrokeStyle::new(1.0));
    let gloss =
        Rect::new(Point::new(side * 0.12, side * 0.10), Size::new(side * 0.76, side * 0.30));
    let stops = [(0.0, WHITE.with_alpha(0.50)), (1.0, WHITE.with_alpha(0.05))];
    let down = Gradient::linear(Point::default(), Point::new(0.0, side * 0.4), stops);
    painter.fill(&RoundedRect::new(gloss, side * 0.12), down);
}

/// A closed tile in high contrast: an outline with slanting lines in it.
fn hatched(painter: &mut Painter<'_>, side: f64, contrast: Contrast) {
    painter.fill(&square(side), contrast.ground);
    let inner = Rect::new(Point::new(1.5, 1.5), Size::new(side - 3.0, side - 3.0));
    let tile = RoundedRect::new(inner, 3.0);
    painter.clip(&tile, |painter| {
        let mut from = -side;
        while from < side {
            let line = [Point::new(from, side), Point::new(from + side, 0.0)];
            painter.stroke(&way(&line), contrast.ink, &StrokeStyle::new(1.0));
            from += (side / 5.0).max(5.0);
        }
    });
    painter.stroke(&tile, contrast.ink, &StrokeStyle::new(2.0));
}

fn square(side: f64) -> Rect {
    Rect::new(Point::default(), Size::new(side, side))
}

/// A line through `points`.
fn way(points: &[Point]) -> Path {
    let mut path = Path::new();
    for (at, &point) in points.iter().enumerate() {
        if at == 0 { path.move_to(point) } else { path.line_to(point) }
    }
    path
}

/// The flag on a closed tile.
fn flag(painter: &mut Painter<'_>, side: f64, look: Look) {
    let middle = side / 2.0;
    if let Look::Contrast(contrast) = look {
        let at = |x: f64, y: f64| Point::new(middle + side * x, middle + side * y);
        painter.fill(&Circle::new(at(0.0, 0.0), side * 0.36), contrast.ground);
        let corners = [(-0.15, 0.27), (-0.15, -0.28), (0.24, -0.08), (-0.08, 0.06), (-0.08, 0.27)];
        let mut path = way(&corners.map(|(x, y)| at(x, y)));
        path.close();
        painter.fill(&path, contrast.mark);
        return;
    }
    let size = side * 0.92;
    let at = |x: f64, y: f64| Point::new(middle + size * x, middle + size * y);
    let pole = way(&[at(-0.16, 0.30), at(-0.16, -0.32)]);
    let round = |width: f64| StrokeStyle::new(size * width);
    painter.stroke(&pole, Color::rgb8(27, 18, 6), &round(0.13));
    painter.stroke(&pole, Color::rgb8(255, 227, 168), &round(0.065));
    let mut cloth = way(&[at(-0.13, -0.34), at(0.30, -0.17), at(-0.13, 0.02)]);
    cloth.close();
    let stops = [(0.0, Color::rgb8(255, 154, 124)), (1.0, Color::rgb8(229, 69, 46))];
    painter.fill(&cloth, Gradient::linear(at(0.0, -0.34), at(0.0, 0.02), stops));
    painter.stroke(&cloth, Color::rgb8(107, 26, 14), &StrokeStyle::new(size * 0.045));
}

/// A tile that shows its mine after a loss, `blown` for the one pressed.
fn mine_tile(painter: &mut Painter<'_>, side: f64, look: Look, blown: bool) {
    let inner = Rect::new(Point::new(1.5, 1.5), Size::new(side - 3.0, side - 3.0));
    let tile = RoundedRect::new(inner, 4.0_f64.min(side * 0.2));
    match look {
        Look::Contrast(contrast) => {
            painter.fill(&square(side), contrast.ground);
            let (face, ink) = if blown {
                (contrast.mark, contrast.ground)
            } else {
                (contrast.ground, contrast.ink)
            };
            painter.fill(&tile, face);
            painter.stroke(&tile, contrast.ink, &StrokeStyle::new(1.0));
            mine(painter, side, ink, None);
        }
        Look::Dark | Look::Light => {
            let Some(palette) = look.palette() else { return };
            painter.fill(&square(side), palette.joint);
            painter.fill(&tile, if blown { palette.blown } else { palette.mine });
            let spikes = Color::rgb8(11, 15, 20);
            mine(painter, side, spikes, Some(spikes));
        }
    }
}

/// A mine: eight spikes and a ball, which is lit where it has a `shadow`.
fn mine(painter: &mut Painter<'_>, side: f64, ink: Color, shadow: Option<Color>) {
    let middle = Point::new(side / 2.0, side / 2.0);
    let off = |x: f64, y: f64| Point::new(middle.x + side * x, middle.y + side * y);
    for at in 0..8 {
        let (sin, cos) = (f64::from(at) * TAU / 8.0).sin_cos();
        let spike = way(&[middle, off(cos * 0.36, sin * 0.36)]);
        painter.stroke(&spike, ink, &StrokeStyle::new(side * 0.10));
    }
    let ball = Circle::new(middle, side * 0.25);
    match shadow {
        Some(shadow) => {
            let stops =
                [(0.0, Color::rgb8(159, 176, 194)), (0.5, Color::rgb8(53, 65, 78)), (1.0, shadow)];
            painter.fill(&ball, Gradient::radial(off(-0.08, -0.08), side * 0.34, stops));
            painter.fill(&Circle::new(off(-0.07, -0.08), side * 0.05), WHITE);
        }
        None => painter.fill(&ball, ink),
    }
}

/// The light round the mine that was pressed.
fn glow(side: f64, scale: f64, color: Color) -> Sprite {
    let radius = side * 1.3;
    let middle = Point::new(radius, radius);
    Sprite::draw(Size::new(radius * 2.0, radius * 2.0), scale, |painter| {
        let stops = [
            (0.0, color.with_alpha(0.55)),
            (0.45, color.with_alpha(0.30)),
            (1.0, color.with_alpha(0.0)),
        ];
        painter.fill(&Circle::new(middle, radius), Gradient::radial(middle, radius, stops));
    })
}
