// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Drawing the window: the menu, the table with its strip, the cards over
//! it, and the changed rectangles the window needs.
//!
//! The [`Painter`] draws the whole picture each time into a buffer of its
//! own, from sprites that are drawn once for each size ([`cards`]), and
//! compares it with the picture before in tiles. Only the tiles that
//! differ are copied to the window's canvas and told as rectangles, so a
//! drag costs the window the cards it passes over and nothing more. High
//! contrast gets whole colors only: every pixel of the finished picture is
//! the nearest of a short list.

pub mod cards;
mod menu;
mod table;

use std::time::Duration;

use window_frame::letters::{Face, Letters, fitted};
use window_frame::{Canvas, Colour, Rect};

use crate::Scheme;
use crate::layout::Frame;
use crate::look::{Look, look};
use crate::play::{Play, Screen};

use cards::Sprite;

/// The bytes of a pixel.
pub const PIXEL: usize = 4;
/// The tiles the picture is compared in, in pixels.
const TILE: i32 = 32;

/// The colors high contrast is drawn in.
const WHOLE: [u32; 9] = [
    0x00_0000, 0xFF_FFFF, 0xFF_D166, 0x00_E5FF, 0x7C_FF9B, 0xB0_0020, 0x00_39A6, 0x00_6B2E,
    0x1A_1400,
];

/// Where words stand in a frame.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Align {
    /// At the left edge.
    Left,
    /// In the middle.
    Middle,
    /// At the right edge.
    Right,
}

/// How a button looks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Style {
    /// An ordinary button.
    Plain,
    /// The default button.
    Primary,
    /// A choice that is chosen.
    Chosen,
}

/// The picture being drawn.
pub struct Scene<'a> {
    /// The pixels: blue, green, red, cover.
    pub bytes: &'a mut Vec<u8>,
    /// Their width.
    pub w: i32,
    /// Their height.
    pub h: i32,
    /// How many pixels a window unit is.
    pub scale: f32,
    /// The colors.
    pub look: Look,
    /// The letters.
    pub letters: &'a dyn Letters,
}

impl Scene<'_> {
    /// `value` units in pixels.
    #[must_use]
    pub fn px(&self, value: f32) -> i32 {
        (value * self.scale).round() as i32
    }

    /// A canvas over the whole picture.
    pub fn canvas(&mut self) -> Canvas<'_> {
        Canvas::over(Rect::new(0, 0, self.w, self.h), self.bytes)
    }

    /// Draws a ring of `width` units, at least 2 pixels, round the pixels of
    /// `rect`, whose corners have the radius `radius`.
    pub fn outline(&mut self, rect: Rect, radius: i32, width: f32, colour: Colour) {
        let width = self.px(width).max(2);
        self.canvas().ring(rect, radius, width, colour);
    }

    /// `frame` in pixels.
    #[must_use]
    pub fn rect(&self, frame: &Frame) -> Rect {
        let (left, top) = (self.px(frame.x), self.px(frame.y));
        Rect::new(left, top, self.px(frame.right()) - left, self.px(frame.bottom()) - top)
    }

    /// The face of letters `size` units tall and `weight` heavy.
    #[must_use]
    pub fn face(&self, size: f32, weight: u16) -> Face {
        Face::of((size * self.scale * 10.0).round() as i32, weight)
    }

    /// Writes `words` in `frame`, cut to fit, at a place along it and in
    /// the middle of its height.
    pub fn write_in(
        &mut self,
        frame: &Frame,
        align: Align,
        face: Face,
        words: &str,
        colour: Colour,
    ) {
        let rect = self.rect(frame);
        let Some(shown) = fitted(self.letters, face, rect.w, words) else { return };
        let width = self.letters.width(face, &shown);
        let x = match align {
            Align::Left => rect.x,
            Align::Middle => rect.x + (rect.w - width) / 2,
            Align::Right => rect.right() - width,
        };
        let y = window_frame::letters::middle(self.letters, face, rect.y, rect.h);
        let letters = self.letters;
        letters.write(&mut self.canvas(), (x, y), face, &shown, colour);
    }

    /// The width of `words` in `face`, in units.
    #[must_use]
    pub fn width(&self, face: Face, words: &str) -> f32 {
        self.letters.width(face, words) as f32 / self.scale
    }

    /// Puts `sprite` over the picture with its top left corner at (`x`,
    /// `y`) pixels.
    pub fn blit(&mut self, sprite: &Sprite, x: i32, y: i32) {
        let from = x.max(0)..(x + sprite.w).min(self.w);
        if from.is_empty() {
            return;
        }
        for row in y.max(0)..(y + sprite.h).min(self.h) {
            let source = ((row - y) * sprite.w + (from.start - x)) as usize * PIXEL;
            let target = (row * self.w + from.start) as usize * PIXEL;
            let count = (from.end - from.start) as usize;
            let above = &sprite.bytes[source..source + count * PIXEL];
            let below = &mut self.bytes[target..target + count * PIXEL];
            for (over, under) in
                above.as_chunks::<PIXEL>().0.iter().zip(below.as_chunks_mut::<PIXEL>().0.iter_mut())
            {
                match over[3] {
                    0 => {}
                    255 => under.copy_from_slice(over),
                    cover => {
                        let left = 255 - u32::from(cover);
                        for part in 0..3 {
                            let mixed =
                                u32::from(over[part]) + (u32::from(under[part]) * left + 127) / 255;
                            under[part] = mixed.min(255) as u8;
                        }
                    }
                }
            }
        }
    }

    /// As [`Scene::blit`], lightening each pixel towards white by `light`
    /// of 255, which is asked for from where the pixel lies.
    pub fn blit_lit(&mut self, sprite: &Sprite, x: i32, y: i32, light: impl Fn(i32, i32) -> u32) {
        self.blit(sprite, x, y);
        let from = x.max(0)..(x + sprite.w).min(self.w);
        for row in y.max(0)..(y + sprite.h).min(self.h) {
            for column in from.clone() {
                let lit = light(column, row);
                let own = ((row - y) * sprite.w + (column - x)) as usize * PIXEL;
                if lit == 0 || sprite.bytes[own + 3] == 0 {
                    continue;
                }
                let at = (row * self.w + column) as usize * PIXEL;
                for part in 0..3 {
                    let now = u32::from(self.bytes[at + part]);
                    self.bytes[at + part] = (now + (255 - now) * lit / 255).min(255) as u8;
                }
            }
        }
    }

    /// Draws a button in `frame` with `label`.
    pub fn button(&mut self, frame: &Frame, label: &str, style: Style, enabled: bool) {
        let rect = self.rect(frame);
        let look = self.look;
        let (colours, edge, text) = match style {
            Style::Plain => (look.button, look.button_edge, look.text),
            Style::Primary => (look.primary, look.primary_edge, look.primary_text),
            Style::Chosen => ([look.accent; 4], look.accent, look.on_accent),
        };
        let radius = self.px(4.0);
        let high = look.scheme == Scheme::HighContrast;
        let text = if enabled || high { text } else { text.covering(110) };
        let mut canvas = self.canvas();
        canvas.round(rect, window_frame::canvas::all_round(radius), |y| {
            colours[((y - rect.y) * 4 / rect.h.max(1)).clamp(0, 3) as usize]
        });
        let width = if high && style == Style::Chosen { 3 } else { 1 };
        canvas.ring(rect, radius, width, if enabled { edge } else { edge.covering(110) });
        let face = self.face(12.5, 500);
        self.write_in(frame, Align::Middle, face, label, text);
    }
}

/// Draws the ground: the table's blue, lit a little in the middle.
fn make_ground(w: i32, h: i32, look: &Look) -> Vec<u8> {
    let mut bytes = vec![255; w.max(0) as usize * h.max(0) as usize * PIXEL];
    let (middle, edge) = (look.table_middle, look.table_edge);
    let (cx, cy) = (w as f32 / 2.0, h as f32 * 0.45);
    let reach = (w.max(h) as f32 * 0.7).max(1.0);
    for y in 0..h {
        for x in 0..w {
            let t = ((x as f32 - cx).hypot(y as f32 - cy) / reach).clamp(0.0, 1.0);
            let at = (y * w + x) as usize * PIXEL;
            let mixed = |from: u8, to: u8| {
                (f32::from(from) + (f32::from(to) - f32::from(from)) * t).round() as u8
            };
            bytes[at] = mixed(middle.blue, edge.blue);
            bytes[at + 1] = mixed(middle.green, edge.green);
            bytes[at + 2] = mixed(middle.red, edge.red);
        }
    }
    bytes
}

/// The color of `WHOLE` nearest to the pixel with these channels. A pixel
/// that is nearly gray is black or white, whatever the nearest hue is, so
/// that the edge between black and white has no color of its own.
fn nearest(blue: u8, green: u8, red: u8) -> u32 {
    let (b, g, r) = (i32::from(blue), i32::from(green), i32::from(red));
    let spread = r.max(g).max(b) - r.min(g).min(b);
    if spread < 48 {
        return if (r + g + b) / 3 >= 128 { 0xFF_FFFF } else { 0 };
    }
    WHOLE
        .iter()
        .min_by_key(|&&own| {
            let (or, og, ob) =
                (((own >> 16) & 255) as i32, ((own >> 8) & 255) as i32, (own & 255) as i32);
            (or - r).pow(2) + (og - g).pow(2) + (ob - b).pow(2)
        })
        .copied()
        .unwrap_or(0)
}

/// Makes every pixel one of the colors high contrast is drawn in.
fn snap(bytes: &mut [u8]) {
    let mut last: Option<([u8; 3], u32)> = None;
    for pixel in bytes.as_chunks_mut::<PIXEL>().0 {
        let own = [pixel[0], pixel[1], pixel[2]];
        let near = match last {
            Some((was, near)) if was == own => near,
            _ => {
                let near = nearest(own[0], own[1], own[2]);
                last = Some((own, near));
                near
            }
        };
        pixel[0] = (near & 255) as u8;
        pixel[1] = ((near >> 8) & 255) as u8;
        pixel[2] = ((near >> 16) & 255) as u8;
        pixel[3] = 255;
    }
}

/// Draws the picture and tells what changed.
#[derive(Debug, Default)]
pub struct Painter {
    sprites: cards::Sprites,
    ground: Vec<u8>,
    ground_for: Option<(i32, i32, Scheme)>,
    frame: Vec<u8>,
    before: Vec<u8>,
    before_size: (i32, i32),
}

impl Painter {
    /// A painter that has drawn nothing.
    #[must_use]
    pub fn new() -> Painter {
        Painter::default()
    }

    /// Lets go of the picture before, so that the next paint tells all.
    pub fn forget(&mut self) {
        self.before_size = (0, 0);
        self.before.clear();
        self.sprites = cards::Sprites::default();
    }

    /// Draws `play` at `at` on the game's clock over `canvas`, a picture
    /// `scale` pixels to the unit, and returns the rectangles changed.
    pub fn paint(
        &mut self,
        play: &Play,
        canvas: &mut Canvas<'_>,
        letters: &dyn Letters,
        scheme: Scheme,
        scale: f32,
        at: Duration,
    ) -> Vec<Rect> {
        let whole = canvas.rect();
        let (w, h) = (whole.w, whole.h);
        let paint = look(scheme);
        if self.ground_for != Some((w, h, scheme)) {
            self.ground = make_ground(w, h, &paint);
            self.ground_for = Some((w, h, scheme));
        }
        self.frame.clear();
        self.frame.extend_from_slice(&self.ground);
        {
            let mut scene = Scene { bytes: &mut self.frame, w, h, scale, look: paint, letters };
            match (play.screen(), play.board()) {
                (Screen::Menu, _) => menu::draw(&mut scene, &mut self.sprites, play),
                (Screen::Table, board) => {
                    table::draw(&mut scene, &mut self.sprites, play, board, at);
                }
            }
        }
        if scheme == Scheme::HighContrast {
            snap(&mut self.frame);
        }
        let changed = self.changed(w, h);
        for rect in &changed {
            let mut picture = Vec::with_capacity(Canvas::bytes_of(rect));
            for y in rect.y..rect.bottom() {
                let start = (y * w + rect.x) as usize * PIXEL;
                for pixel in
                    self.frame[start..start + rect.w as usize * PIXEL].as_chunks::<PIXEL>().0
                {
                    picture.extend_from_slice(&[pixel[2], pixel[1], pixel[0], 255]);
                }
            }
            canvas.picture(*rect, &picture);
        }
        std::mem::swap(&mut self.before, &mut self.frame);
        self.before_size = (w, h);
        changed
    }

    /// The rectangles of tiles in which the picture differs from before.
    fn changed(&self, w: i32, h: i32) -> Vec<Rect> {
        if self.before_size != (w, h) || self.before.len() != self.frame.len() {
            return vec![Rect::new(0, 0, w, h)];
        }
        let mut rects: Vec<Rect> = Vec::new();
        for top in (0..h).step_by(TILE as usize) {
            let rows = TILE.min(h - top);
            let mut run: Option<i32> = None;
            for left in (0..w).step_by(TILE as usize) {
                let across = TILE.min(w - left);
                let differs = (top..top + rows).any(|y| {
                    let start = (y * w + left) as usize * PIXEL;
                    let end = start + across as usize * PIXEL;
                    self.frame[start..end] != self.before[start..end]
                });
                match (differs, run) {
                    (true, None) => run = Some(left),
                    (false, Some(from)) => {
                        rects.push(Rect::new(from, top, left - from, rows));
                        run = None;
                    }
                    _ => {}
                }
            }
            if let Some(from) = run {
                rects.push(Rect::new(from, top, w - from, rows));
            }
        }
        rects
    }
}

#[cfg(test)]
mod tests;
