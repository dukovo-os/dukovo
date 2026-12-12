//! DukUI's own fine stage for wide windows (section 36.3): vello_common
//! turns each path into strips of coverage, and this stage paints them,
//! blending premultiplied linear light in floats and storing half floats,
//! 8 bytes a pixel.
//!
//! It works a row of tiles (4 pixel rows) at a time: every item of the
//! scene that reaches the row is painted into a float scratch in the
//! scene's order, then the row is stored once as half floats. So each
//! pixel is converted in and out once a frame, not once an item, which is
//! what a coarse pass gives vello_cpu's own fine stage.
//!
//! What it leaves out: gradients are evaluated per pixel from a 256-entry
//! ramp, with no dither; glyph coverage gets no contrast curve; the
//! output is the half-float buffer, and the 8-bit sRGB rows are written
//! only when the spike compares pixels ([`OwnF16::compare_pixels`]).

use std::sync::Arc;

use fearless_simd::Level;
use half::f16;
use half::slice::HalfFloatSliceExt;
use vello_common::peniko::Fill;
use vello_common::strip::Strip;
use vello_common::strip_generator::{StripGenerator, StripStorage};
use vello_common::tile::Tile;
use vello_cpu::kurbo::{Affine, BezPath, Point, Shape};

use crate::backends::{Backend, Frame};
use crate::font::{Coverage, Font, GlyphCache, Mask};
use crate::scene::{Item, Paint, Rgba, Scene};

const ROWS: usize = Tile::HEIGHT as usize;

pub struct OwnF16 {
    font: Arc<Font>,
    coverage: Coverage,
    level: Level,
    masks: GlyphCache,
    generator: Option<StripGenerator>,
    strips: Vec<StripStorage>,
    /// The window's picture, premultiplied extended linear sRGB in half
    /// floats: what a wide window keeps and hands windowd.
    pub picture: Vec<f16>,
    /// Whether to write the 8-bit sRGB rows too, which only the spike's
    /// pixel checks read.
    pub compare_pixels: bool,
    to_linear: [f32; 256],
}

/// What an item paints, prepared once a frame.
enum Prepared {
    Solid([f32; 4]),
    /// A gradient's ramp of premultiplied linear colors, and the line it
    /// runs along in device pixels.
    Ramp { ramp: Box<[[f32; 4]; 256]>, from: Point, along: (f64, f64) },
    /// A run's glyphs: each mask and the device pixel of its top left.
    Glyphs { color: [f32; 4], glyphs: Vec<(Arc<Mask>, i32, i32)>, rows: (i32, i32) },
}

impl OwnF16 {
    pub fn new(coverage: Coverage, hinted: bool, level: Level, font: Arc<Font>) -> OwnF16 {
        let mut to_linear = [0.0; 256];
        for (value, linear) in to_linear.iter_mut().enumerate() {
            *linear = srgb_to_linear(value as f32 / 255.0);
        }
        OwnF16 {
            font,
            coverage,
            level,
            masks: GlyphCache::new(hinted),
            generator: None,
            strips: Vec::new(),
            picture: Vec::new(),
            compare_pixels: false,
            to_linear,
        }
    }

    /// Turns each item into strips or placed glyphs, in device pixels.
    fn prepare(&mut self, scene: &Scene, transform: Affine, frame: &Frame<'_>) -> Vec<Prepared> {
        let (width, height) = (frame.width, frame.height);
        let fits = self.generator.as_ref().is_some_and(|g| g.width() == width && g.height() == height);
        if !fits {
            self.generator = Some(StripGenerator::new(width, height, self.level));
        }
        let generator = self.generator.as_mut().expect("made above");
        while self.strips.len() < scene.items.len() {
            self.strips.push(StripStorage::default());
        }
        let mut prepared = Vec::with_capacity(scene.items.len());
        for (item, strips) in scene.items.iter().zip(&mut self.strips) {
            strips.clear();
            match item {
                Item::Fill { rect, radius, paint } => {
                    let path: BezPath = if *radius > 0.0 {
                        vello_cpu::kurbo::RoundedRect::from_rect(*rect, *radius).to_path(0.1)
                    } else {
                        rect.to_path(0.1)
                    };
                    generator.generate_filled_path(&path, Fill::NonZero, transform, None, strips, None);
                    prepared.push(match paint {
                        Paint::Solid(rgba) => Prepared::Solid(premultiplied(&self.to_linear, *rgba)),
                        Paint::Linear { from, to, stops } => {
                            let from = transform * Point::new(from.0, from.1);
                            let to = transform * Point::new(to.0, to.1);
                            let (dx, dy) = (to.x - from.x, to.y - from.y);
                            let length = dx * dx + dy * dy;
                            let along = (dx / length, dy / length);
                            Prepared::Ramp { ramp: ramp(&self.to_linear, stops), from, along }
                        }
                    });
                }
                Item::Text { x, baseline, size, color, glyphs } => {
                    let scale = frame.scale;
                    let device_size = size * scale as f32;
                    let base = (baseline * scale - frame.top).round() as i32;
                    let mut placed = Vec::with_capacity(glyphs.len());
                    let (mut first, mut last) = (i32::MAX, i32::MIN);
                    for glyph in glyphs {
                        let pen = ((x + f64::from(glyph.x)) * scale) as f32;
                        let (mask, whole) = self.masks.mask(&self.font, glyph.id, device_size, pen, self.coverage);
                        let top = base + mask.top;
                        first = first.min(top);
                        last = last.max(top + mask.height as i32);
                        placed.push((mask.clone(), whole + mask.left, top));
                    }
                    let color = premultiplied(&self.to_linear, *color);
                    prepared.push(Prepared::Glyphs { color, glyphs: placed, rows: (first, last) });
                }
            }
        }
        prepared
    }
}

fn premultiplied(to_linear: &[f32; 256], rgba: Rgba) -> [f32; 4] {
    let alpha = f32::from(rgba.0[3]) / 255.0;
    let [r, g, b] = [0, 1, 2].map(|c| to_linear[usize::from(rgba.0[c])] * alpha);
    [r, g, b, alpha]
}

/// A gradient's ramp: stops interpolated in sRGB values, as the renderer
/// gets them (section 36.3), each entry then premultiplied linear light.
fn ramp(to_linear: &[f32; 256], stops: &[(f32, Rgba)]) -> Box<[[f32; 4]; 256]> {
    let mut ramp = Box::new([[0.0; 4]; 256]);
    for (n, entry) in ramp.iter_mut().enumerate() {
        let t = n as f32 / 255.0;
        let next = stops.iter().position(|(at, _)| *at >= t).unwrap_or(stops.len() - 1);
        let previous = next.saturating_sub(1);
        let (a, b) = (stops[previous], stops[next]);
        let span = (b.0 - a.0).max(f32::EPSILON);
        let f = ((t - a.0) / span).clamp(0.0, 1.0);
        let mixed = [0, 1, 2, 3].map(|c| {
            (f32::from(a.1.0[c]) * (1.0 - f) + f32::from(b.1.0[c]) * f).round() as u8
        });
        *entry = premultiplied(to_linear, Rgba(mixed));
    }
    ramp
}

fn srgb_to_linear(v: f32) -> f32 {
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

fn linear_to_srgb(v: f32) -> f32 {
    if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
}

/// Source over: `dst = src * cover + dst * (1 - src.a * cover)`.
#[inline(always)]
fn blend(dst: &mut [f32], src: [f32; 4], cover: f32) {
    let keep = 1.0 - src[3] * cover;
    for c in 0..4 {
        dst[c] = src[c] * cover + dst[c] * keep;
    }
}

impl Backend for OwnF16 {
    fn name(&self) -> String {
        let text = match self.coverage {
            Coverage::Gray => "masks-gray",
            Coverage::Lcd => "masks-lcd",
        };
        let hinting = if self.masks.hinted { "+hinted" } else { "" };
        format!("own-f16/{text}{hinting}")
    }

    fn cache(&self) -> (usize, usize) {
        (self.masks.len(), self.masks.bytes())
    }

    fn set_compare_pixels(&mut self, on: bool) {
        self.compare_pixels = on;
    }

    fn draw(&mut self, scene: &Scene, frame: Frame<'_>) {
        let transform = Affine::translate((0.0, -frame.top)) * Affine::scale(frame.scale);
        let prepared = self.prepare(scene, transform, &frame);
        let (width, height) = (usize::from(frame.width), usize::from(frame.height));
        self.picture.resize(width * height * 4, f16::ZERO);
        let mut scratch = vec![0.0f32; width * ROWS * 4];
        let mut cursors = vec![0usize; prepared.len()];
        for tile_row in 0..height.div_ceil(ROWS) {
            let rows = ROWS.min(height - tile_row * ROWS);
            scratch.fill(0.0);
            for (n, paint) in prepared.iter().enumerate() {
                match paint {
                    Prepared::Glyphs { color, glyphs, rows: (first, last) } => {
                        let y0 = (tile_row * ROWS) as i32;
                        if *last > y0 && *first < y0 + rows as i32 {
                            paint_glyphs(&mut scratch, width, y0, rows, *color, glyphs, self.coverage);
                        }
                    }
                    Prepared::Solid(_) | Prepared::Ramp { .. } => {
                        let strips = &self.strips[n];
                        paint_strips(&mut scratch, width, tile_row, rows, &strips.strips, &strips.alphas, &mut cursors[n], paint);
                    }
                }
            }
            let start = tile_row * ROWS * width * 4;
            let floats = rows * width * 4;
            self.picture[start..start + floats].convert_from_f32_slice(&scratch[..floats]);
            if self.compare_pixels {
                write_srgb(&scratch[..floats], &mut frame.target[start..start + floats]);
            }
        }
    }
}

/// Paints one item's strips that lie in `tile_row` into the scratch rows,
/// walking them from `cursor`, where the last row left off.
#[allow(clippy::too_many_arguments)]
fn paint_strips(
    scratch: &mut [f32],
    width: usize,
    tile_row: usize,
    rows: usize,
    strips: &[Strip],
    alphas: &[u8],
    cursor: &mut usize,
    paint: &Prepared,
) {
    while *cursor + 1 < strips.len() && usize::from(strips[*cursor].strip_y()) < tile_row {
        *cursor += 1;
    }
    let y0 = tile_row * ROWS;
    while *cursor + 1 < strips.len() && usize::from(strips[*cursor].strip_y()) == tile_row {
        let strip = strips[*cursor];
        let next = strips[*cursor + 1];
        let x0 = usize::from(strip.x);
        let columns = usize::from(strip.width_to(&next));
        let alpha_at = strip.alpha_idx() as usize;
        for column in 0..columns {
            let x = x0 + column;
            if x >= width {
                break;
            }
            for row in 0..rows {
                let cover = f32::from(alphas[alpha_at + column * ROWS + row]) / 255.0;
                if cover > 0.0 {
                    let at = (row * width + x) * 4;
                    blend(&mut scratch[at..at + 4], color_at(paint, x, y0 + row), cover);
                }
            }
        }
        if next.fill_gap() && next.y == strip.y {
            let gap = (x0 + columns).min(width)..usize::from(next.x).min(width);
            for row in 0..rows {
                for x in gap.clone() {
                    let at = (row * width + x) * 4;
                    blend(&mut scratch[at..at + 4], color_at(paint, x, y0 + row), 1.0);
                }
            }
        }
        *cursor += 1;
    }
}

#[inline(always)]
fn color_at(paint: &Prepared, x: usize, y: usize) -> [f32; 4] {
    match paint {
        Prepared::Solid(color) => *color,
        Prepared::Ramp { ramp, from, along } => {
            let t = (x as f64 + 0.5 - from.x) * along.0 + (y as f64 + 0.5 - from.y) * along.1;
            ramp[(t.clamp(0.0, 1.0) * 255.0).round() as usize]
        }
        Prepared::Glyphs { color, .. } => *color,
    }
}

/// Paints the rows `y0..y0 + rows` of a run's glyphs into the scratch, in
/// linear light; LCD coverage blends each channel by its own subpixel.
fn paint_glyphs(
    scratch: &mut [f32],
    width: usize,
    y0: i32,
    rows: usize,
    color: [f32; 4],
    glyphs: &[(Arc<Mask>, i32, i32)],
    coverage: Coverage,
) {
    for (mask, left, top) in glyphs {
        let first = (*top).max(y0);
        let last = (*top + mask.height as i32).min(y0 + rows as i32);
        for y in first..last {
            let my = (y - top) as usize;
            let row = (y - y0) as usize;
            let x0 = (*left).max(0);
            let x1 = (*left + mask.width as i32).min(width as i32);
            for x in x0..x1 {
                let mx = (x - left) as usize;
                let at = (row * width + x as usize) * 4;
                let pixel = &mut scratch[at..at + 4];
                match coverage {
                    Coverage::Gray => {
                        let cover = f32::from(mask.alpha[my * mask.width + mx]) / 255.0;
                        if cover > 0.0 {
                            blend(pixel, color, cover);
                        }
                    }
                    Coverage::Lcd => {
                        let m = (my * mask.width + mx) * 3;
                        let covers = [0, 1, 2].map(|c| f32::from(mask.alpha[m + c]) / 255.0);
                        for c in 0..3 {
                            pixel[c] = color[c] * covers[c] + pixel[c] * (1.0 - color[3] * covers[c]);
                        }
                        let most = covers[0].max(covers[1]).max(covers[2]);
                        pixel[3] = color[3] * most + pixel[3] * (1.0 - color[3] * most);
                    }
                }
            }
        }
    }
}

/// Premultiplied linear floats to premultiplied 8-bit sRGB values.
fn write_srgb(floats: &[f32], out: &mut [u8]) {
    for (pixel, rgba) in floats.chunks_exact(4).zip(out.chunks_exact_mut(4)) {
        let alpha = pixel[3].clamp(0.0, 1.0);
        for c in 0..3 {
            let straight = if alpha > 0.0 { pixel[c] / alpha } else { 0.0 };
            rgba[c] = (linear_to_srgb(straight.clamp(0.0, 1.0)) * alpha * 255.0).round() as u8;
        }
        rgba[3] = (alpha * 255.0).round() as u8;
    }
}
