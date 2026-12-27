// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A picture laid in small tiles, each a little out of true as if set by
//! hand: under a board, behind a page and in the list of pictures.

use std::f64::consts::PI;

use dukui::Random;
use dukui::layout::{Path, Point, Rect, Size};
use dukui::render::{Painter, Sprite};
use dukui::style::Color;

use crate::pictures::{self, Rgb};
use crate::rules::Grid;

/// The small tiles along a side of a board's tile.
pub(crate) const TO_A_TILE: u16 = 3;
/// The room round a small tile, and how far a corner is out of true, as
/// parts of its side.
const JOINT: f64 = 0.07;
const TRUE: f64 = 0.05;
/// The part of a small tile that its light covers, and how strong it is.
const SHINE: (f64, f32) = (0.22, 0.16);

/// The most pixels a kept picture is drawn with: 4 megapixels, 16 MiB. One
/// that would be larger is drawn less sharp and stretched.
const MOST_PIXELS: f64 = 4_000_000.0;

/// The colors of small tiles, row by row.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Laid {
    /// How many there are in a row.
    pub(crate) across: usize,
    pub(crate) colors: Vec<Color>,
}

impl Laid {
    /// The picture of `number`, cut as `cut` says, for a board of `grid`.
    /// Without a picture of that number, nothing.
    pub(crate) fn picture(number: u8, cut: u32, grid: Grid) -> Laid {
        let colors = pictures::picture(number)
            .map_or_else(|_| Vec::new(), |picture| pictures::render(&picture, cut, grid));
        Laid::of(grid, colors.into_iter())
    }

    /// Dusk with nothing in it, for a page before the first picture is found.
    pub(crate) fn dusk(grid: Grid) -> Laid {
        const DUSK: &str = "name: Dusk\nsky 0 #0f4a5c 30 #1c6a7c 62 #2f8ba0 96 #154a60\n";
        let colors = pictures::read(DUSK)
            .map_or_else(|_| Vec::new(), |picture| pictures::render(&picture, 5, grid));
        Laid::of(grid, colors.into_iter())
    }

    /// Plain tiles, which show that a picture was not found yet.
    pub(crate) fn plain(grid: Grid, color: Rgb) -> Laid {
        let mut random = Random::from_seed(3);
        let count = grid.len() * usize::from(TO_A_TILE * TO_A_TILE);
        let shades = (0..count).map(|_| {
            // Below 15, so a small number.
            let shade = random.below(15) as i16 - 7;
            color.map(|part| (i16::from(part) + shade).clamp(0, 255) as u8)
        });
        Laid::of(grid, shades)
    }

    fn of(grid: Grid, colors: impl Iterator<Item = Rgb>) -> Laid {
        let colors = colors.map(|[red, green, blue]| Color::rgb8(red, green, blue)).collect();
        Laid { across: usize::from(u16::from(grid.columns) * TO_A_TILE), colors }
    }

    /// The same, each color `part` of the way to `into`.
    pub(crate) fn dimmed(mut self, into: Color, part: f32) -> Laid {
        for color in &mut self.colors {
            *color = Color::mix(*color, into, part);
        }
        self
    }

    /// Lays the tiles over `rect`, with `joint` between them, and a light on
    /// each where they `shine`.
    pub(crate) fn draw(&self, painter: &mut Painter<'_>, rect: Rect, joint: Color, shine: bool) {
        painter.fill(&rect, joint);
        let across = self.across.max(1);
        let down = self.colors.len().div_ceil(across).max(1);
        let (wide, high) = (rect.size.width / across as f64, rect.size.height / down as f64);
        let mut random = Random::from_seed(4);
        // Within the joint, so that a small tile never covers another.
        let mut off = || (f64::from(random.below(1 << 12)) / f64::from(1 << 11) - 1.0) * TRUE;
        for (at, &color) in self.colors.iter().enumerate() {
            let (column, row) = ((at % across) as f64, (at / across) as f64);
            let (left, top) = (rect.left() + column * wide, rect.top() + row * high);
            let corners = [
                (JOINT, JOINT),
                (1.0 - JOINT, JOINT),
                (1.0 - JOINT, 1.0 - JOINT),
                (JOINT, 1.0 - JOINT),
            ]
            .map(|(x, y)| Point::new(left + (x + off()) * wide, top + (y + off()) * high));
            painter.fill(&quad(corners), color);
            if shine {
                let from = Point::new(left + wide * 1.5 * JOINT, top + high * 1.5 * JOINT);
                let size = Size::new(wide * (1.0 - 3.0 * JOINT), high * SHINE.0);
                painter
                    .fill(&Rect::new(from, size), Color::rgb8(255, 255, 255).with_alpha(SHINE.1));
            }
        }
    }

    /// The tiles as a kept picture of `size`, for a display of `scale`.
    pub(crate) fn sprite(&self, size: Size, scale: f64, joint: Color, shine: bool) -> Sprite {
        Sprite::draw(size, sharpness(size, scale), |painter| {
            self.draw(painter, Rect::new(Point::default(), size), joint, shine);
        })
    }
}

/// The scale a kept picture of `size` is drawn at for a display of `scale`.
pub(crate) fn sharpness(size: Size, scale: f64) -> f64 {
    let pixels = (size.width * size.height).max(1.0);
    scale.min((MOST_PIXELS / pixels).sqrt())
}

/// What lies between four corners.
fn quad([first, second, third, fourth]: [Point; 4]) -> Path {
    let mut path = Path::new();
    path.move_to(first);
    path.line_to(second);
    path.line_to(third);
    path.line_to(fourth);
    path.close();
    path
}

/// How far a picture has spread, from 0 to 1, after `part` of its time: fast
/// at first and slower at the end.
pub(crate) fn spread(part: f64) -> f64 {
    (part.clamp(0.0, 1.0) * PI / 2.0).sin()
}
