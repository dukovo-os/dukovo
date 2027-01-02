// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the engine drew of a page, and of the lists and choosers that the
//! page opened over itself.
//!
//! The engine draws into buffers it shares with the app. Whoever hears that
//! one is drawn copies what changed out of it, in squares of [`SIDE`] pixels,
//! and gives the buffer back at once. A square that didn't change stays the
//! same [`Sprite`], from which the renderer knows that nothing there is to be
//! drawn again: a blinking cursor costs one square, and never the page.
//!
//! The engine may be any program by the time a page got the better of it, so
//! nothing it says of sizes and rectangles is taken on trust, and a buffer is
//! read and never mapped: one cut short is an error and not a crash.

use std::collections::BTreeMap;
use std::fs::File;
use std::io;

use dukui_render::sprite::{Pose, Sprite};

use super::files;
use crate::layout::Point;
use crate::log;
use crate::render::Painter;

/// How many pixels a square is wide and high.
const SIDE: u32 = 128;

/// The longest side of a buffer, in pixels.
const LONGEST: u32 = 16_384;

/// The bytes of a pixel.
const DEEP: u32 = 4;

/// The most buffers the engine has at once: three for each of the page's
/// surfaces, which are few.
const MOST_BUFFERS: usize = 64;

/// The most lists and choosers that are open at once, with the page.
const MOST_SURFACES: usize = 16;

/// The page's own surface.
const PAGE: u32 = 0;

/// The surfaces of a page as they were drawn last.
#[derive(Debug, Default)]
pub(super) struct Pictures {
    buffers: BTreeMap<u32, Buffer>,
    surfaces: BTreeMap<u32, Surface>,
}

/// Memory that the engine draws in.
#[derive(Debug)]
struct Buffer {
    file: File,
    width: u32,
    height: u32,
    /// Bytes from one row to the next.
    stride: u32,
}

#[derive(Debug, Default)]
struct Surface {
    /// Where it is over the page.
    at: Point,
    /// In pixels.
    width: u32,
    height: u32,
    /// Its squares, row by row. One that could not be read has none.
    squares: Vec<Option<Sprite>>,
}

/// Pixels of a buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Part {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}

impl Pictures {
    /// The engine made a buffer, which it calls `number`.
    pub(super) fn add(
        &mut self,
        number: u32,
        file: File,
        (width, height): (u32, u32),
        stride: u32,
    ) {
        let sound = (1..=LONGEST).contains(&width)
            && (1..=LONGEST).contains(&height)
            && (width * DEEP..=LONGEST * DEEP * 2).contains(&stride);
        if !sound || self.buffers.len() >= MOST_BUFFERS {
            log::info(format_args!(
                "a web page's buffer of {width} by {height} pixels is not taken"
            ));
            return;
        }
        self.buffers.insert(number, Buffer { file, width, height, stride });
    }

    /// The buffer `number` does not come again.
    pub(super) fn remove(&mut self, number: u32) {
        self.buffers.remove(&number);
    }

    /// A list or a chooser is at `at` over the page, or has closed when its
    /// `width` is 0.
    pub(super) fn place(&mut self, surface: u32, at: Point, width: u32) {
        if surface == PAGE {
            return;
        }
        if width == 0 {
            self.surfaces.remove(&surface);
        } else if self.surfaces.len() < MOST_SURFACES || self.surfaces.contains_key(&surface) {
            self.surfaces.entry(surface).or_default().at = at;
        }
    }

    /// `surface` is drawn in the buffer `number`, and differs from what it
    /// showed in the rectangles of `damage`: everywhere when there are none.
    /// Its pixels are `scale` to a unit of the page's. Takes the squares that
    /// changed out of the buffer, which is not looked at after that.
    pub(super) fn drawn(&mut self, surface: u32, number: u32, damage: &[u8], scale: f64) {
        let Some(buffer) = self.buffers.get(&number) else { return };
        if surface != PAGE && !self.surfaces.contains_key(&surface) {
            return;
        }
        let shown = self.surfaces.entry(surface).or_default();
        if let Err(why) = shown.take(buffer, damage, scale) {
            log::info(format_args!("a web page's picture can't be read: {why}"));
        }
    }

    /// Whether the page was ever drawn.
    pub(super) fn has_page(&self) -> bool {
        self.surfaces.get(&PAGE).is_some_and(|page| !page.squares.is_empty())
    }

    /// Forgets all of it: the engine that drew it is gone.
    pub(super) fn clear(&mut self) {
        *self = Pictures::default();
    }

    /// Draws the page from the painter's corner on, and over it what it
    /// opened, the newest above.
    pub(super) fn draw(&self, painter: &mut Painter<'_>) {
        self.surfaces.values().for_each(|surface| surface.draw(painter));
    }
}

impl Surface {
    fn take(&mut self, buffer: &Buffer, damage: &[u8], scale: f64) -> io::Result<()> {
        let is_new = (self.width, self.height) != (buffer.width, buffer.height);
        if is_new {
            (self.width, self.height) = (buffer.width, buffer.height);
            self.squares.clear();
            self.squares.resize_with(self.count(), || None);
        }
        let whole = Part { x: 0, y: 0, width: buffer.width, height: buffer.height };
        let parts = if is_new { vec![whole] } else { parts_of(damage, whole) };
        let mut changed = vec![false; self.squares.len()];
        for part in parts {
            for row in part.y / SIDE..=(part.y + part.height - 1) / SIDE {
                for column in part.x / SIDE..=(part.x + part.width - 1) / SIDE {
                    changed[index(row * self.columns() + column)] = true;
                }
            }
        }
        // The squares of a row that changed are read at once, from the first
        // of them to the last.
        let mut bytes = Vec::new();
        for row in 0..buffer.height.div_ceil(SIDE) {
            let start = index(row * self.columns());
            let is_changed = &changed[start..start + index(self.columns())];
            let Some(first) = is_changed.iter().position(|changed| *changed) else { continue };
            let last = is_changed.iter().rposition(|changed| *changed).unwrap_or(first);
            let (from, to) = (first * index(SIDE), ((last + 1) * index(SIDE)));
            let to = to.min(index(buffer.width));
            let height = SIDE.min(buffer.height - row * SIDE);
            let stride = index(buffer.stride);
            // The last row ends with its pixels: the buffer may end there too.
            bytes.resize((index(height) - 1) * stride + (to - from) * index(DEEP), 0);
            let at = index(row * SIDE) * stride + from * index(DEEP);
            files::read_at(&buffer.file, &mut bytes, at as u64)?;
            for column in (first..=last).filter(|column| is_changed[*column]) {
                let left = column * index(SIDE);
                let right = (left + index(SIDE)).min(index(buffer.width));
                let pixels = (left - from) * index(DEEP)..(right - from) * index(DEEP);
                let rows = bytes.chunks(stride).map(|row| &row[pixels.clone()]);
                let size = (short(right - left), short(index(height)));
                self.squares[start + column] = Sprite::from_rows(size, scale, rows);
            }
        }
        Ok(())
    }

    fn columns(&self) -> u32 {
        self.width.div_ceil(SIDE)
    }

    fn count(&self) -> usize {
        index(self.columns() * self.height.div_ceil(SIDE))
    }

    fn draw(&self, painter: &mut Painter<'_>) {
        for (place, square) in (0u32..).zip(&self.squares) {
            let Some(square) = square else { continue };
            let side = f64::from(SIDE) / square.scale();
            let (row, column) = (place / self.columns(), place % self.columns());
            let corner =
                Point::new(self.at.x + f64::from(column) * side, self.at.y + f64::from(row) * side);
            painter.sprite(square, Pose::from_corner(corner));
        }
    }
}

/// The rectangles of `damage` as far as they are in `whole`: four signed
/// numbers each, in the machine's order. All of it when there are none.
fn parts_of(damage: &[u8], whole: Part) -> Vec<Part> {
    if damage.is_empty() {
        return vec![whole];
    }
    let number = |four: &[u8]| {
        let bytes: [u8; 4] = four.try_into().unwrap_or_default();
        i64::from(i32::from_ne_bytes(bytes))
    };
    let clip = |from: i64, length: i64, most: u32| {
        let start = from.clamp(0, most.into());
        let end = (from + length.max(0)).clamp(start, most.into());
        // Both are between 0 and `most`.
        let short = |place: i64| u32::try_from(place).unwrap_or(most);
        (short(start), short(end - start))
    };
    damage
        .as_chunks::<16>()
        .0
        .iter()
        .map(|four| {
            let (x, width) = clip(number(&four[0..4]), number(&four[8..12]), whole.width);
            let (y, height) = clip(number(&four[4..8]), number(&four[12..16]), whole.height);
            Part { x, y, width, height }
        })
        .filter(|part| part.width > 0 && part.height > 0)
        .collect()
}

/// A number of pixels or squares as a place in memory. Both are far less than
/// 32 bits hold.
fn index(number: u32) -> usize {
    number as usize
}

/// The side of a square, which is [`SIDE`] at most.
fn short(side: usize) -> u16 {
    u16::try_from(side).unwrap_or(u16::MAX)
}

#[cfg(test)]
mod tests;
