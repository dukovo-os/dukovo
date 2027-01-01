// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The pixels a frame is drawn in.
//!
//! A [`Canvas`] is a rectangle of the frame's plane and the memory of
//! its pixels, which its owner gives: windowd draws straight into the
//! buffers it hands the renderer. A pixel is four bytes, blue, green,
//! red and cover, with the colours already multiplied by the cover, as
//! pixman and the display layer's `FORMAT_ARGB8888` have them.
//!
//! Everything drawn is cut to the canvas, so the frame is drawn the
//! same way into each of its strips and only what lies in a strip
//! costs anything. A fill writes whole runs of a row; only the pixels
//! of a round corner, of a stroke and of a shape with slanted sides are
//! reckoned one by one, by how much of each the shape covers.

use radix_fbcon::Font;

/// The bytes of a pixel.
pub const PIXEL: usize = 4;

/// How many times across and down a pixel is sampled to find how much
/// of it a round corner or a stroke covers.
const SAMPLES: i32 = 4;

/// A colour, and how much of what is under it it covers: 255 is all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Colour {
    /// Red.
    pub red: u8,
    /// Green.
    pub green: u8,
    /// Blue.
    pub blue: u8,
    /// How much it covers.
    pub cover: u8,
}

impl<'de> serde::Deserialize<'de> for Colour {
    fn deserialize<D: serde::Deserializer<'de>>(from: D) -> Result<Colour, D::Error> {
        let text = String::deserialize(from)?;
        Colour::written(&text).ok_or_else(|| {
            serde::de::Error::custom(format!(
                "`{text}` is not a color: a color is #RRGGBB or #RRGGBBAA"
            ))
        })
    }
}

impl Colour {
    /// White.
    pub const WHITE: Colour = Colour::rgb(0xff_ffff);

    /// Black.
    pub const BLACK: Colour = Colour::rgb(0);

    /// The colour a web page writes as `#RRGGBB`, which covers all.
    pub const fn rgb(value: u32) -> Colour {
        Colour {
            red: (value >> 16) as u8,
            green: (value >> 8) as u8,
            blue: value as u8,
            cover: 255,
        }
    }

    /// The colour a theme writes as `#RRGGBB`, or as `#RRGGBBAA` with
    /// how much of 255 it covers.
    pub fn written(text: &str) -> Option<Colour> {
        let digits = text.strip_prefix('#')?;
        if !matches!(digits.len(), 6 | 8) || !digits.bytes().all(|digit| digit.is_ascii_hexdigit())
        {
            return None;
        }
        let value = u32::from_str_radix(digits, 16).ok()?;
        Some(if digits.len() == 6 {
            Colour::rgb(value)
        } else {
            Colour::rgb(value >> 8).covering(value as u8)
        })
    }

    /// The colour covering `cover` of 255.
    #[must_use]
    pub const fn covering(self, cover: u8) -> Colour {
        Colour { cover, ..self }
    }

    /// The colour `share` of 255 of the way from this one to `other`.
    #[must_use]
    pub fn towards(self, other: Colour, share: u8) -> Colour {
        let part = |from: u8, to: u8| {
            let (from, to, share) = (u32::from(from), u32::from(to), u32::from(share));
            ((from * (255 - share) + to * share + 127) / 255) as u8
        };
        Colour {
            red: part(self.red, other.red),
            green: part(self.green, other.green),
            blue: part(self.blue, other.blue),
            cover: part(self.cover, other.cover),
        }
    }
}

/// A rectangle of the frame's plane.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    /// Its left column.
    pub x: i32,
    /// Its top row.
    pub y: i32,
    /// Its width.
    pub w: i32,
    /// Its height.
    pub h: i32,
}

impl Rect {
    /// The rectangle of `w` by `h` whose top left corner is (`x`, `y`).
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Rect {
        Rect { x, y, w, h }
    }

    /// The column after its last.
    pub const fn right(&self) -> i32 {
        self.x + self.w
    }

    /// The row after its last.
    pub const fn bottom(&self) -> i32 {
        self.y + self.h
    }

    /// Whether it holds no pixel.
    pub const fn is_empty(&self) -> bool {
        self.w <= 0 || self.h <= 0
    }

    /// Whether the pixel at (`x`, `y`) is in it.
    pub const fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }

    /// What it shares with `other`: empty if nothing.
    #[must_use]
    pub fn shared(&self, other: &Rect) -> Rect {
        let (x, y) = (self.x.max(other.x), self.y.max(other.y));
        let w = self.right().min(other.right()) - x;
        let h = self.bottom().min(other.bottom()) - y;
        Rect { x, y, w: w.max(0), h: h.max(0) }
    }

    /// The rectangle `by` larger on every side, or smaller for a
    /// negative `by`.
    #[must_use]
    pub const fn grown(&self, by: i32) -> Rect {
        Rect { x: self.x - by, y: self.y - by, w: self.w + 2 * by, h: self.h + 2 * by }
    }

    /// The rectangle moved (`dx`, `dy`) right and down.
    #[must_use]
    pub const fn moved(&self, dx: i32, dy: i32) -> Rect {
        Rect { x: self.x + dx, y: self.y + dy, ..*self }
    }
}

/// The radius of each corner of a box: top left, top right, bottom
/// right, bottom left. 0 is a square corner.
pub type Radii = [i32; 4];

/// A box whose every corner has the radius `radius`.
pub const fn all_round(radius: i32) -> Radii {
    [radius; 4]
}

/// A straight stroke from one point to another, in pixels and parts of
/// pixels: a pixel's middle is half a pixel in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    /// Where it starts.
    pub from: (f32, f32),
    /// Where it ends.
    pub to: (f32, f32),
}

/// The stroke along a line, which ends square at both ends.
struct Stroke {
    from: (f32, f32),
    /// One pixel along the line.
    along: (f32, f32),
    length: f32,
    /// How far from the line the stroke reaches on each side.
    aside: f32,
}

impl Stroke {
    /// The stroke of `width` along `line`, or none along a line of no
    /// length.
    fn of(line: &Line, width: f32) -> Option<Stroke> {
        let across = (line.to.0 - line.from.0, line.to.1 - line.from.1);
        let length = across.0.hypot(across.1);
        (length > 0.0).then(|| Stroke {
            from: line.from,
            along: (across.0 / length, across.1 / length),
            length,
            aside: width / 2.0,
        })
    }

    /// How far the point (`x`, `y`) is along the line from its start, and
    /// how far beside it.
    fn at(&self, x: f32, y: f32) -> (f32, f32) {
        let to_point = (x - self.from.0, y - self.from.1);
        let forward = to_point.0 * self.along.0 + to_point.1 * self.along.1;
        let aside = to_point.0 * self.along.1 - to_point.1 * self.along.0;
        (forward, aside.abs())
    }

    /// Whether the point (`x`, `y`) is in it.
    fn covers(&self, x: f32, y: f32) -> bool {
        let (forward, aside) = self.at(x, y);
        (0.0..=self.length).contains(&forward) && aside <= self.aside
    }

    /// Whether a pixel whose middle is (`x`, `y`) may lie in it in part:
    /// none of a pixel is further from its middle than its corners.
    fn meets(&self, x: f32, y: f32) -> bool {
        const CORNER: f32 = core::f32::consts::FRAC_1_SQRT_2;
        let (forward, aside) = self.at(x, y);
        (-CORNER..=self.length + CORNER).contains(&forward) && aside <= self.aside + CORNER
    }
}

/// How much of the pixel `across` columns and `down` rows in from the
/// corner of a box a corner of `radius` covers, of 255.
fn corner_cover(radius: i32, across: i32, down: i32) -> u8 {
    let radius_units = radius * 2 * SAMPLES;
    let mut inside = 0;
    for sample_down in 0..SAMPLES {
        for sample_across in 0..SAMPLES {
            // In half samples, so that a sample's middle is a whole
            // number.
            let from_centre_x = radius_units - (across * 2 * SAMPLES + 2 * sample_across + 1);
            let from_centre_y = radius_units - (down * 2 * SAMPLES + 2 * sample_down + 1);
            let far = from_centre_x * from_centre_x + from_centre_y * from_centre_y;
            inside += i32::from(far <= radius_units * radius_units);
        }
    }
    (inside * 255 / (SAMPLES * SAMPLES)) as u8
}

/// The whole number whose square is `of`, or the next below it.
fn root(of: i64) -> i64 {
    if of <= 0 {
        return 0;
    }
    let (mut near, mut nearer) = (of, of.midpoint(1));
    while nearer < near {
        (near, nearer) = (nearer, (nearer + of / nearer) / 2);
    }
    near
}

/// How far the middle of the pixel (`x`, `y`) lies outside the box
/// `rect` whose corners have the radius `radius`, in 16ths of a pixel:
/// under nothing inside the box, by how deep in it lies.
fn outside(rect: Rect, radius: i32, x: i32, y: i32) -> i64 {
    let radius = i64::from(radius.min(rect.w / 2).min(rect.h / 2).max(0)) * 16;
    // From the middle of the box, less the half of the box that is
    // straight: over nothing, the pixel is past where a corner begins.
    let past = |at: i32, from: i32, side: i32| {
        i64::from(2 * (at - from) + 1 - side).abs() * 8 - (i64::from(side) * 8 - radius)
    };
    let (across, down) = (past(x, rect.x, rect.w), past(y, rect.y, rect.h));
    let round = match (across > 0, down > 0) {
        (true, true) => root(across * across + down * down),
        _ => across.max(down).max(0),
    };
    round + across.max(down).min(0) - radius
}

/// How much is left of a soft edge `far` 16ths of a pixel past the
/// line it fades about, of 255, when it fades over `blur` pixels to
/// each side of the line: all of it that far before the line, half at
/// the line, and nothing that far past it.
fn fade(far: i64, blur: i32) -> u8 {
    let blur = i64::from(blur) * 16;
    if far <= -blur {
        return 255;
    }
    if far >= blur {
        return 0;
    }
    // How far through the fade, in 1024ths, and the same on a curve
    // that starts and ends level: t³(t(6t − 15) + 10).
    let through = (far + blur) * 1024 / (2 * blur);
    let cubed = through * through * through;
    let curve = (cubed * (through * (6 * through - 15 * 1024) + 10 * 1024 * 1024)) >> 40;
    (255 * (1024 - curve) / 1024) as u8
}

/// How much of the pixel whose middle is `far` 16ths of a pixel
/// outside a shape the shape covers, of 255: the half of it at the
/// shape's edge.
fn edge_cover(far: i64) -> i64 {
    (8 - far).clamp(0, 16) * 255 / 16
}

/// Where a grain of the frame's plane is lighter or darker than the
/// plane, by `most` at the most: the same at a place every time.
fn grain_at(x: i32, y: i32, most: i32) -> i32 {
    let mut mixed = (x as u32).wrapping_mul(0x9e37_79b1) ^ (y as u32).wrapping_mul(0x85eb_ca6b);
    mixed ^= mixed >> 15;
    mixed = mixed.wrapping_mul(0x2c1b_3c6d);
    mixed ^= mixed >> 12;
    ((mixed >> 8) % (2 * most as u32 + 1)) as i32 - most
}

/// Puts `colour`, covering `cover` of 255 of the pixel, over the pixel
/// `pixel`.
fn blend(pixel: &mut [u8], colour: Colour, cover: u8) {
    const WHOLE: u32 = 255 * 255;
    let over = u32::from(colour.cover) * u32::from(cover);
    if over == 0 {
        return;
    }
    if over == WHOLE {
        pixel.copy_from_slice(&[colour.blue, colour.green, colour.red, 255]);
        return;
    }
    let under = WHOLE - over;
    let mixed = |new: u8, old: u8| {
        ((u32::from(new) * over + u32::from(old) * under + WHOLE / 2) / WHOLE) as u8
    };
    pixel[0] = mixed(colour.blue, pixel[0]);
    pixel[1] = mixed(colour.green, pixel[1]);
    pixel[2] = mixed(colour.red, pixel[2]);
    pixel[3] = mixed(255, pixel[3]);
}

/// What a pixel of a canvas shows as over a pixel that covers all,
/// whose red, green and blue are `under`: as the renderer reckons it
/// (pixman's `OVER`), so that a test can say what a screen shows to
/// the last bit.
pub fn shown_over(pixel: [u8; PIXEL], under: [u8; 3]) -> [u8; 3] {
    let [blue, green, red, cover] = pixel;
    let through = 255 - u16::from(cover);
    let over = |own: u8, under: u8| {
        // The share of what is under, to the nearest 255th.
        let share = u16::from(under) * through + 128;
        own.saturating_add(((share + (share >> 8)) >> 8) as u8)
    };
    [over(red, under[0]), over(green, under[1]), over(blue, under[2])]
}

/// A rectangle of the frame's plane, and its pixels.
#[derive(Debug)]
pub struct Canvas<'a> {
    rect: Rect,
    pixels: &'a mut [u8],
}

impl<'a> Canvas<'a> {
    /// The canvas of `rect` whose pixels are `pixels`, row after row
    /// with nothing between them. What the pixels hold stays.
    ///
    /// # Panics
    ///
    /// If `pixels` is not the size of `rect`'s pixels.
    pub fn over(rect: Rect, pixels: &'a mut [u8]) -> Canvas<'a> {
        assert_eq!(pixels.len(), Canvas::bytes_of(&rect), "a canvas of {rect:?}");
        Canvas { rect, pixels }
    }

    /// How many bytes the pixels of `rect` are.
    pub fn bytes_of(rect: &Rect) -> usize {
        rect.w.max(0) as usize * rect.h.max(0) as usize * PIXEL
    }

    /// The canvas's rectangle.
    pub fn rect(&self) -> Rect {
        self.rect
    }

    /// The canvas of the rows of this one from `top` up to `bottom`,
    /// on the same pixels: what is drawn in it is cut to those rows.
    pub fn band(&mut self, top: i32, bottom: i32) -> Canvas<'_> {
        let top = top.clamp(self.rect.y, self.rect.bottom());
        let bottom = bottom.clamp(top, self.rect.bottom());
        let row = self.rect.w.max(0) as usize * PIXEL;
        let from = (top - self.rect.y) as usize * row;
        let rect = Rect::new(self.rect.x, top, self.rect.w, bottom - top);
        let pixels = &mut self.pixels[from..from + Canvas::bytes_of(&rect)];
        Canvas { rect, pixels }
    }

    /// Makes every pixel see-through.
    pub fn clear(&mut self) {
        self.pixels.fill(0);
    }

    /// The pixels of row `y` from column `from` up to `to`, which are
    /// in the canvas.
    fn run(&mut self, y: i32, from: i32, to: i32) -> &mut [u8] {
        let row = (y - self.rect.y) as usize * self.rect.w as usize;
        let start = (row + (from - self.rect.x) as usize) * PIXEL;
        let end = (row + (to - self.rect.x) as usize) * PIXEL;
        &mut self.pixels[start..end]
    }

    /// Puts `colour` over the pixels of row `y` from column `from` up
    /// to `to`, where they are in the canvas.
    fn span(&mut self, y: i32, from: i32, to: i32, colour: Colour) {
        let (from, to) = (from.max(self.rect.x), to.min(self.rect.right()));
        if from >= to || y < self.rect.y || y >= self.rect.bottom() {
            return;
        }
        let pixels = self.run(y, from, to).as_chunks_mut::<PIXEL>().0;
        if colour.cover == u8::MAX {
            pixels.fill([colour.blue, colour.green, colour.red, u8::MAX]);
            return;
        }
        // Most of a row is one color, over which the mix is one too.
        let mut last = ([0; PIXEL], [0; PIXEL]);
        blend(&mut last.1, colour, 255);
        for pixel in pixels {
            if *pixel != last.0 {
                last = (*pixel, *pixel);
                blend(&mut last.1, colour, 255);
            }
            *pixel = last.1;
        }
    }

    /// Puts `colour`, covering `cover` of 255 of the pixel, over the
    /// pixel at (`x`, `y`), if it is in the canvas.
    fn put(&mut self, x: i32, y: i32, colour: Colour, cover: u8) {
        if self.rect.contains(x, y) {
            blend(self.run(y, x, x + 1), colour, cover);
        }
    }

    /// Makes the pixels of `rect` see-through.
    pub fn open(&mut self, rect: Rect) {
        let open = rect.shared(&self.rect);
        for y in open.y..open.bottom() {
            self.run(y, open.x, open.right()).fill(0);
        }
    }

    /// Fills `rect` with `colour`.
    pub fn fill(&mut self, rect: Rect, colour: Colour) {
        self.fill_rows(rect, |_| colour);
    }

    /// Fills `rect`, each row with the colour `colour_of` gives for it.
    pub fn fill_rows(&mut self, rect: Rect, colour_of: impl Fn(i32) -> Colour) {
        self.round(rect, all_round(0), colour_of);
    }

    /// Fills the box `rect` whose corners have the radii `radii`, each
    /// row with the colour `colour_of` gives for it.
    pub fn round(&mut self, rect: Rect, radii: Radii, colour_of: impl Fn(i32) -> Colour) {
        let rows = rect.shared(&self.rect);
        let [top_left, top_right, bottom_right, bottom_left] = radii;
        for y in rows.y..rows.bottom() {
            let colour = colour_of(y);
            let (from_top, from_bottom) = (y - rect.y, rect.bottom() - 1 - y);
            // The corner this row crosses at each end, and how far in
            // from the corner's own edge the row is.
            let corner = |above: i32, below: i32| {
                if from_top < above {
                    (above, from_top)
                } else if from_bottom < below {
                    (below, from_bottom)
                } else {
                    (0, 0)
                }
            };
            let (left, left_down) = corner(top_left, bottom_left);
            let (right, right_down) = corner(top_right, bottom_right);
            for across in 0..left {
                self.put(rect.x + across, y, colour, corner_cover(left, across, left_down));
            }
            for across in 0..right {
                let cover = corner_cover(right, across, right_down);
                self.put(rect.right() - 1 - across, y, colour, cover);
            }
            self.span(y, rect.x + left, rect.right() - right, colour);
        }
    }

    /// Fills the box `rect` whose corners have the radius `radius`,
    /// each pixel with the colour `colour_at` gives for it.
    pub fn round_each(&mut self, rect: Rect, radius: i32, colour_at: impl Fn(i32, i32) -> Colour) {
        let seen = rect.shared(&self.rect);
        for y in seen.y..seen.bottom() {
            for x in seen.x..seen.right() {
                let cover = edge_cover(outside(rect, radius, x, y)) as u8;
                if cover > 0 {
                    blend(self.run(y, x, x + 1), colour_at(x, y), cover);
                }
            }
        }
    }

    /// Puts `colour` over the pixels of `area` by how much of the soft
    /// shadow of the box `rect`, whose corners have the radius
    /// `radius`, lies on each: the shadow fades out over `blur` pixels
    /// past the box's edge, and is half itself at the edge.
    pub fn shadow(&mut self, rect: Rect, radius: i32, blur: i32, colour: Colour, area: Rect) {
        let seen = rect.grown(blur).shared(&area).shared(&self.rect);
        for y in seen.y..seen.bottom() {
            for x in seen.x..seen.right() {
                let cover = fade(outside(rect, radius, x, y), blur);
                if cover > 0 {
                    blend(self.run(y, x, x + 1), colour, cover);
                }
            }
        }
    }

    /// Lights the box `rect`, whose corners have the radius `radius`,
    /// from its edge inwards with `colour`: half of it at the edge,
    /// and none `blur` pixels in.
    pub fn lit_within(&mut self, rect: Rect, radius: i32, blur: i32, colour: Colour) {
        let seen = rect.shared(&self.rect);
        // What is further in than the light reaches, from every side.
        let dark = rect.grown(-blur - radius.max(0));
        for y in seen.y..seen.bottom() {
            for x in seen.x..seen.right() {
                if dark.contains(x, y) {
                    continue;
                }
                let far = outside(rect, radius, x, y);
                if far <= 0 {
                    let cover = fade(-far, blur);
                    blend(self.run(y, x, x + 1), colour, cover);
                }
            }
        }
    }

    /// Draws a line `width` wide in `colour` just inside the edge of
    /// the box `rect`, whose corners have the radius `radius`.
    pub fn ring(&mut self, rect: Rect, radius: i32, width: i32, colour: Colour) {
        let seen = rect.shared(&self.rect);
        let within = rect.grown(-width - radius.max(0) - 1);
        for y in seen.y..seen.bottom() {
            for x in seen.x..seen.right() {
                if within.contains(x, y) {
                    continue;
                }
                let far = outside(rect, radius, x, y);
                let cover = edge_cover(far) - edge_cover(far + i64::from(width) * 16);
                if cover > 0 {
                    blend(self.run(y, x, x + 1), colour, cover as u8);
                }
            }
        }
    }

    /// Gives the pixels of `rect` that cover all a grain: each is
    /// lighter or darker than it was by `most` of 255 at the most, the
    /// same at a place of the plane every time.
    pub fn grain(&mut self, rect: Rect, most: i32) {
        let seen = rect.shared(&self.rect);
        if most <= 0 {
            return;
        }
        for y in seen.y..seen.bottom() {
            let from = seen.x;
            let pixels = self.run(y, from, seen.right()).as_chunks_mut::<PIXEL>().0;
            for (pixel, x) in pixels.iter_mut().zip(from..) {
                if pixel[3] == 255 {
                    let by = grain_at(x, y, most);
                    for part in &mut pixel[..3] {
                        *part = (i32::from(*part) + by).clamp(0, 255) as u8;
                    }
                }
            }
        }
    }

    /// How much each pixel of `rect` covers, a row after another. A
    /// pixel outside the canvas covers nothing.
    pub fn covers(&self, rect: Rect) -> Vec<u8> {
        let mut covers = vec![0; rect.w.max(0) as usize * rect.h.max(0) as usize];
        let seen = rect.shared(&self.rect);
        for y in seen.y..seen.bottom() {
            for x in seen.x..seen.right() {
                let own = ((y - self.rect.y) * self.rect.w + (x - self.rect.x)) as usize * PIXEL;
                covers[((y - rect.y) * rect.w + (x - rect.x)) as usize] = self.pixels[own + 3];
            }
        }
        covers
    }

    /// Puts the colour that `colour_of` gives for its row over each pixel
    /// that lies no further than `reach` from one of `points`, by how many
    /// of the pixel's samples `inside` holds. A pixel of which `meets`,
    /// asked of its middle, says that it lies wholly outside is not
    /// sampled.
    fn sampled(
        &mut self,
        points: impl Iterator<Item = (f32, f32)>,
        reach: f32,
        colour_of: impl Fn(i32) -> Colour,
        meets: impl Fn(f32, f32) -> bool,
        inside: impl Fn(f32, f32) -> bool,
    ) {
        let (mut left, mut top, mut right, mut bottom) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for (x, y) in points {
            (left, top) = (left.min(x - reach), top.min(y - reach));
            (right, bottom) = (right.max(x + reach), bottom.max(y + reach));
        }
        if left > right {
            return;
        }
        let around = Rect::new(
            left.floor() as i32,
            top.floor() as i32,
            (right.ceil() - left.floor()) as i32,
            (bottom.ceil() - top.floor()) as i32,
        );
        let drawn = around.shared(&self.rect);
        let step = 1.0 / SAMPLES as f32;
        for y in drawn.y..drawn.bottom() {
            let colour = colour_of(y);
            for x in drawn.x..drawn.right() {
                if !meets(x as f32 + 0.5, y as f32 + 0.5) {
                    continue;
                }
                let mut held = 0;
                for sample in 0..SAMPLES * SAMPLES {
                    let at_x = x as f32 + ((sample % SAMPLES) as f32 + 0.5) * step;
                    let at_y = y as f32 + ((sample / SAMPLES) as f32 + 0.5) * step;
                    held += i32::from(inside(at_x, at_y));
                }
                self.put(x, y, colour, (held * 255 / (SAMPLES * SAMPLES)) as u8);
            }
        }
    }

    /// Draws `lines` as strokes of `width` in `colour`, as one shape:
    /// where two strokes cross, the colour is put once.
    pub fn stroke(&mut self, lines: &[Line], width: f32, colour: Colour) {
        let ends = lines.iter().flat_map(|line| [line.from, line.to]);
        let strokes: Vec<_> = lines.iter().filter_map(|line| Stroke::of(line, width)).collect();
        let meets = |x: f32, y: f32| strokes.iter().any(|stroke| stroke.meets(x, y));
        self.sampled(
            ends,
            width / 2.0,
            |_| colour,
            meets,
            |x, y| strokes.iter().any(|stroke| stroke.covers(x, y)),
        );
    }

    /// Fills the shape whose corners are `corners`, in their order
    /// around it, with `colour`. No edge of it crosses another: a point
    /// is in the shape when a line from it to the right crosses an odd
    /// number of edges.
    pub fn shape(&mut self, corners: &[(f32, f32)], colour: Colour) {
        self.shape_rows(corners, |_| colour);
    }

    /// Fills the shape of [`Canvas::shape`], each row with the colour
    /// `colour_of` gives for it.
    pub fn shape_rows(&mut self, corners: &[(f32, f32)], colour_of: impl Fn(i32) -> Colour) {
        let edges = || corners.iter().zip(corners.iter().cycle().skip(1));
        self.sampled(
            corners.iter().copied(),
            0.0,
            colour_of,
            |_, _| true,
            |x, y| {
                let crossed = |(from, to): &(&(f32, f32), &(f32, f32))| {
                    let along = || from.0 + (to.0 - from.0) * (y - from.1) / (to.1 - from.1);
                    (from.1 > y) != (to.1 > y) && x < along()
                };
                edges().filter(crossed).count() % 2 == 1
            },
        );
    }

    /// Puts `colour` over the pixels of `rect`, each by its own byte
    /// of `cover`, which holds them row after row: a letter's shape, as
    /// a font's drawer gives it.
    ///
    /// # Panics
    ///
    /// If `cover` is not a byte for each pixel of `rect`.
    pub fn mask(&mut self, rect: Rect, cover: &[u8], colour: Colour) {
        assert_eq!(cover.len() * PIXEL, Canvas::bytes_of(&rect), "a mask of {rect:?}");
        let seen = rect.shared(&self.rect);
        for y in seen.y..seen.bottom() {
            let row = ((y - rect.y) * rect.w + (seen.x - rect.x)) as usize;
            let covers = &cover[row..row + seen.w as usize];
            let pixels = self.run(y, seen.x, seen.right()).as_chunks_mut::<PIXEL>().0;
            for (pixel, cover) in pixels.iter_mut().zip(covers) {
                blend(pixel, colour, *cover);
            }
        }
    }

    /// Puts the picture `picture` over the pixels of `rect`: four bytes
    /// for each pixel, red, green, blue and cover, row after row, with
    /// the colours not multiplied by the cover, as a font's drawer
    /// gives a letter that has colours of its own.
    ///
    /// # Panics
    ///
    /// If `picture` is not four bytes for each pixel of `rect`.
    pub fn picture(&mut self, rect: Rect, picture: &[u8]) {
        assert_eq!(picture.len(), Canvas::bytes_of(&rect), "a picture of {rect:?}");
        let seen = rect.shared(&self.rect);
        // A picture wholly beside the canvas shares its rows but none of
        // its columns, and has no row to take pixels from.
        if seen.is_empty() {
            return;
        }
        for y in seen.y..seen.bottom() {
            let row = ((y - rect.y) * rect.w + (seen.x - rect.x)) as usize * PIXEL;
            let own = picture[row..row + seen.w as usize * PIXEL].as_chunks::<PIXEL>().0;
            let pixels = self.run(y, seen.x, seen.right()).as_chunks_mut::<PIXEL>().0;
            for (pixel, &[red, green, blue, cover]) in pixels.iter_mut().zip(own) {
                blend(pixel, Colour { red, green, blue, cover }, 255);
            }
        }
    }

    /// Lays the pixels `drawn` of another canvas, which are those of `rect`,
    /// over this one: for a box that is drawn by itself and shows beside
    /// another in one picture.
    ///
    /// # Panics
    ///
    /// If `drawn` is not the pixels of `rect` ([`Canvas::bytes_of`]).
    pub fn lay(&mut self, rect: Rect, drawn: &[u8]) {
        assert_eq!(drawn.len(), Canvas::bytes_of(&rect), "the pixels of {rect:?}");
        let seen = rect.shared(&self.rect);
        if seen.is_empty() {
            return;
        }
        for y in seen.y..seen.bottom() {
            let row = ((y - rect.y) * rect.w + (seen.x - rect.x)) as usize * PIXEL;
            let over = drawn[row..row + seen.w as usize * PIXEL].as_chunks::<PIXEL>().0;
            let pixels = self.run(y, seen.x, seen.right()).as_chunks_mut::<PIXEL>().0;
            for (under, over) in pixels.iter_mut().zip(over) {
                let left = 255 - u32::from(over[3]);
                for (under, over) in under.iter_mut().zip(over) {
                    let shows = (u32::from(*under) * left + 127) / 255;
                    *under = u32::from(*over).saturating_add(shows).min(255) as u8;
                }
            }
        }
    }

    /// Writes `text` in `font` and `colour`, its first letter's top
    /// left corner at `at`.
    pub fn text(&mut self, font: &Font<'_>, at: (i32, i32), text: &str, colour: Colour) {
        let (width, height) = (font.width as i32, font.height as i32);
        let mut left = at.0;
        for letter in text.chars() {
            let cell = Rect::new(left, at.1, width, height);
            if !cell.shared(&self.rect).is_empty() {
                let glyph = font.glyph(letter);
                for down in 0..height {
                    let bits = glyph.row_bits(down as usize);
                    for across in (0..width).filter(|across| bits >> (width - 1 - across) & 1 != 0)
                    {
                        self.put(left + across, at.1 + down, colour, 255);
                    }
                }
            }
            left += width;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A canvas of `rect` on memory of its own, drawn on by `draw`: its
    /// pixels.
    fn drawn(rect: Rect, draw: impl FnOnce(&mut Canvas<'_>)) -> Vec<u8> {
        let mut pixels = vec![0; Canvas::bytes_of(&rect)];
        draw(&mut Canvas::over(rect, &mut pixels));
        pixels
    }

    /// The pixel at (`x`, `y`) of the pixels of `rect`.
    fn at(pixels: &[u8], rect: Rect, x: i32, y: i32) -> [u8; 4] {
        let index = ((y - rect.y) * rect.w + (x - rect.x)) as usize * PIXEL;
        pixels[index..index + PIXEL].try_into().unwrap()
    }

    #[test]
    fn a_pixel_shows_over_another_by_how_much_it_covers() {
        // One that covers all hides what is under, one that covers
        // nothing shows it.
        assert_eq!(shown_over([3, 2, 1, 255], [9, 9, 9]), [1, 2, 3]);
        assert_eq!(shown_over([0, 0, 0, 0], [7, 8, 9]), [7, 8, 9]);
        // Black that covers 35 of 100 leaves 65 of what is under, to
        // the nearest: 166 of 255 of 0x1e is 19.53.
        assert_eq!(shown_over([0, 0, 0, 89], [0x12, 0x16, 0x1e]), [12, 14, 20]);
        // The colours of a pixel that covers a part are less by that
        // part already.
        assert_eq!(shown_over([100, 50, 25, 128], [255, 255, 255]), [152, 177, 227]);
    }

    #[test]
    fn the_pixels_of_another_canvas_lie_over_by_how_much_they_cover() {
        let rect = Rect::new(0, 0, 4, 2);
        // It begins outside at the left and the top: its second column and
        // row are the first that show.
        let over = Rect::new(-1, -1, 3, 3);
        let mut own = drawn(over, |canvas| canvas.fill(over, Colour::rgb(0x01_0203)));
        // Its last pixel covers half, the one in its middle nothing.
        own[8 * PIXEL..].copy_from_slice(&[50, 25, 0, 128]);
        own[4 * PIXEL..5 * PIXEL].fill(0);
        let pixels = drawn(rect, |canvas| {
            canvas.fill(rect, Colour::WHITE);
            canvas.lay(over, &own);
        });
        assert_eq!(at(&pixels, rect, 0, 0), [255; 4]);
        assert_eq!(at(&pixels, rect, 1, 0), [3, 2, 1, 255]);
        assert_eq!(at(&pixels, rect, 1, 1), [177, 152, 127, 255]);
        assert_eq!(at(&pixels, rect, 2, 1), [255; 4]);
        // One that is nowhere on it changes nothing.
        let far = Rect::new(9, 9, 3, 3);
        assert_eq!(drawn(rect, |canvas| canvas.lay(far, &own)), vec![0; Canvas::bytes_of(&rect)]);
    }

    #[test]
    fn a_colour_is_its_web_number_and_goes_towards_another_by_shares() {
        let colour = Colour::rgb(0x3e_5c7e);
        assert_eq!((colour.red, colour.green, colour.blue, colour.cover), (0x3e, 0x5c, 0x7e, 255));
        assert_eq!(Colour::BLACK.towards(Colour::WHITE, 0), Colour::BLACK);
        assert_eq!(Colour::BLACK.towards(Colour::WHITE, 255), Colour::WHITE);
        assert_eq!(Colour::rgb(0x10_2030).towards(Colour::rgb(0x30_2010), 128).red, 0x20);
        assert_eq!(Colour::WHITE.towards(Colour::BLACK, 51), Colour::rgb(0xcc_cccc));
    }

    #[test]
    fn rectangles_share_what_both_hold() {
        let one = Rect::new(0, 0, 10, 10);
        assert_eq!(one.shared(&Rect::new(5, -5, 10, 10)), Rect::new(5, 0, 5, 5));
        assert!(one.shared(&Rect::new(10, 0, 5, 5)).is_empty());
        assert_eq!(one.grown(1), Rect::new(-1, -1, 12, 12));
        assert_eq!(one.moved(3, -2), Rect::new(3, -2, 10, 10));
        assert!(one.contains(9, 9) && !one.contains(10, 9) && !one.contains(-1, 0));
    }

    #[test]
    fn a_fill_is_cut_to_the_canvas_and_leaves_the_rest() {
        let rect = Rect::new(-2, -2, 4, 4);
        let pixels =
            drawn(rect, |canvas| canvas.fill(Rect::new(0, 0, 100, 1), Colour::rgb(0x01_0203)));
        assert_eq!(at(&pixels, rect, 0, 0), [3, 2, 1, 255]);
        assert_eq!(at(&pixels, rect, 1, 0), [3, 2, 1, 255]);
        assert_eq!(at(&pixels, rect, -1, 0), [0; 4]);
        assert_eq!(at(&pixels, rect, 0, 1), [0; 4]);
    }

    #[test]
    fn a_colour_that_covers_part_lets_the_rest_show() {
        let rect = Rect::new(0, 0, 1, 1);
        let pixels = drawn(rect, |canvas| {
            canvas.fill(rect, Colour::WHITE);
            canvas.fill(rect, Colour::BLACK.covering(51));
        });
        assert_eq!(pixels, [204, 204, 204, 255]);
        // On nothing, the pixel holds the colour times its cover.
        let pixels = drawn(rect, |canvas| canvas.fill(rect, Colour::WHITE.covering(51)));
        assert_eq!(pixels, [51, 51, 51, 51]);
    }

    #[test]
    fn opening_a_rectangle_takes_what_was_drawn_there() {
        let rect = Rect::new(0, 0, 3, 3);
        let pixels = drawn(rect, |canvas| {
            canvas.fill(rect, Colour::WHITE);
            canvas.open(Rect::new(1, 1, 5, 1));
        });
        assert_eq!(at(&pixels, rect, 0, 1), [255; 4]);
        assert_eq!(at(&pixels, rect, 1, 1), [0; 4]);
        assert_eq!(at(&pixels, rect, 2, 1), [0; 4]);
        assert_eq!(at(&pixels, rect, 1, 2), [255; 4]);
    }

    #[test]
    fn each_row_of_a_fill_has_its_own_colour() {
        let rect = Rect::new(0, 0, 2, 3);
        let pixels =
            drawn(rect, |canvas| canvas.fill_rows(rect, |y| Colour::rgb(y as u32 * 0x10_0000)));
        assert_eq!(at(&pixels, rect, 1, 0), [0, 0, 0, 255]);
        assert_eq!(at(&pixels, rect, 1, 2), [0, 0, 0x20, 255]);
    }

    #[test]
    fn a_round_corner_leaves_its_tip_open_and_fills_its_inside() {
        let rect = Rect::new(0, 0, 32, 32);
        let pixels = drawn(rect, |canvas| canvas.round(rect, all_round(8), |_| Colour::WHITE));
        for (x, y) in [(0, 0), (31, 0), (0, 31), (31, 31)] {
            assert_eq!(at(&pixels, rect, x, y), [0; 4], "the tip at ({x}, {y})");
        }
        for (x, y) in [(8, 0), (0, 8), (23, 31), (31, 23), (16, 16), (7, 7), (24, 24)] {
            assert_eq!(at(&pixels, rect, x, y), [255; 4], "inside at ({x}, {y})");
        }
        // The edge of the arc covers part of a pixel, alike at all four.
        let edge = at(&pixels, rect, 2, 2);
        assert!(edge[3] > 0 && edge[3] < 255, "{edge:?}");
        assert_eq!(edge, at(&pixels, rect, 29, 2));
        assert_eq!(edge, at(&pixels, rect, 2, 29));
        assert_eq!(edge, at(&pixels, rect, 29, 29));
    }

    #[test]
    fn only_the_corners_named_are_round() {
        let rect = Rect::new(0, 0, 16, 16);
        let pixels = drawn(rect, |canvas| canvas.round(rect, [0, 0, 5, 0], |_| Colour::WHITE));
        assert_eq!(at(&pixels, rect, 0, 0), [255; 4]);
        assert_eq!(at(&pixels, rect, 15, 0), [255; 4]);
        assert_eq!(at(&pixels, rect, 0, 15), [255; 4]);
        assert_eq!(at(&pixels, rect, 15, 15), [0; 4]);
    }

    #[test]
    fn a_stroke_is_as_wide_as_asked_and_ends_square() {
        let rect = Rect::new(0, 0, 12, 6);
        let line = Line { from: (2.0, 3.0), to: (10.0, 3.0) };
        let pixels = drawn(rect, |canvas| canvas.stroke(&[line], 2.0, Colour::WHITE));
        for x in 2..10 {
            assert_eq!(at(&pixels, rect, x, 2), [255; 4]);
            assert_eq!(at(&pixels, rect, x, 3), [255; 4]);
            assert_eq!(at(&pixels, rect, x, 1), [0; 4]);
            assert_eq!(at(&pixels, rect, x, 4), [0; 4]);
        }
        assert_eq!(at(&pixels, rect, 1, 3), [0; 4]);
        assert_eq!(at(&pixels, rect, 10, 3), [0; 4]);
    }

    #[test]
    fn strokes_that_cross_put_their_colour_once() {
        let rect = Rect::new(0, 0, 8, 8);
        let cross =
            [Line { from: (0.0, 4.0), to: (8.0, 4.0) }, Line { from: (4.0, 0.0), to: (4.0, 8.0) }];
        let half = Colour::WHITE.covering(128);
        let pixels = drawn(rect, |canvas| canvas.stroke(&cross, 2.0, half));
        assert_eq!(at(&pixels, rect, 4, 4), at(&pixels, rect, 1, 4));
    }

    #[test]
    fn a_shape_is_filled_between_its_corners_whichever_way_round_they_go() {
        let rect = Rect::new(0, 0, 8, 8);
        let white = Colour::WHITE;
        // A triangle with its tip at the top: half of the box under
        // the tip, none of the corners beside it.
        let corners = [(4.0, 0.0), (8.0, 8.0), (0.0, 8.0)];
        let pixels = drawn(rect, |canvas| canvas.shape(&corners, white));
        assert_eq!(at(&pixels, rect, 0, 0), [0; 4]);
        assert_eq!(at(&pixels, rect, 7, 0), [0; 4]);
        assert_eq!(at(&pixels, rect, 3, 7), [255; 4]);
        assert_eq!(at(&pixels, rect, 4, 4), [255; 4]);
        // A pixel a side crosses is covered in part.
        let crossed = at(&pixels, rect, 1, 4)[3];
        assert!(crossed > 0 && crossed < 255, "{crossed}");
        let lit: u32 = pixels.as_chunks::<PIXEL>().0.iter().map(|pixel| u32::from(pixel[3])).sum();
        assert!((lit / 255).abs_diff(32) <= 1, "{lit}");
        // The same corners the other way round are the same shape.
        let reversed = [corners[2], corners[1], corners[0]];
        assert_eq!(drawn(rect, |canvas| canvas.shape(&reversed, white)), pixels);
        // One that bulges inwards is open there: a box with a notch down
        // from its top.
        let notched =
            [(0.0, 0.0), (2.0, 0.0), (4.0, 6.0), (6.0, 0.0), (8.0, 0.0), (8.0, 8.0), (0.0, 8.0)];
        let open = drawn(rect, |canvas| canvas.shape(&notched, white));
        assert_eq!((at(&open, rect, 4, 1), at(&open, rect, 0, 1)), ([0; 4], [255; 4]));
        assert_eq!((at(&open, rect, 7, 1), at(&open, rect, 4, 7)), ([255; 4], [255; 4]));
        // Each row may have a colour of its own.
        let rows = drawn(rect, |canvas| {
            canvas.shape_rows(&corners, |y| if y < 7 { white } else { Colour::BLACK });
        });
        assert_eq!((at(&rows, rect, 4, 4), at(&rows, rect, 4, 7)), ([255; 4], [0, 0, 0, 255]));
        // Cut to the canvas, as everything is.
        let part = Rect::new(4, 4, 4, 4);
        let cut = drawn(part, |canvas| canvas.shape(&corners, white));
        assert_eq!(at(&cut, part, 4, 4), [255; 4]);
        assert_eq!(at(&cut, part, 7, 7), at(&pixels, rect, 7, 7));
    }

    #[test]
    fn a_mask_puts_the_colour_by_each_pixels_cover_and_is_cut_to_the_canvas() {
        let rect = Rect::new(0, 0, 3, 2);
        let red = Colour::rgb(0xff_0000);
        // The mask is one column left of the canvas and one row longer.
        let cover = [9, 255, 128, 0, 9, 0, 0, 255, 9, 9, 9, 9];
        let pixels = drawn(rect, |canvas| {
            canvas.fill(rect, Colour::BLACK);
            canvas.mask(Rect::new(-1, 0, 4, 3), &cover, red);
        });
        assert_eq!(at(&pixels, rect, 0, 0), [0, 0, 255, 255]);
        assert_eq!(at(&pixels, rect, 1, 0), [0, 0, 128, 255]);
        assert_eq!(at(&pixels, rect, 2, 0), [0, 0, 0, 255]);
        assert_eq!(at(&pixels, rect, 2, 1), [0, 0, 255, 255]);
        assert_eq!(at(&pixels, rect, 0, 1), [0, 0, 0, 255]);
    }

    #[test]
    fn a_picture_brings_its_own_colours_and_lets_the_rest_show() {
        let rect = Rect::new(0, 0, 2, 1);
        let picture = [0, 255, 0, 255, 255, 255, 255, 0];
        let pixels = drawn(rect, |canvas| {
            canvas.fill(rect, Colour::rgb(0x00_00ff));
            canvas.picture(rect, &picture);
        });
        assert_eq!(at(&pixels, rect, 0, 0), [0, 255, 0, 255]);
        assert_eq!(at(&pixels, rect, 1, 0), [255, 0, 0, 255]);
    }

    #[test]
    fn a_picture_beside_the_canvas_or_half_off_it_shows_only_what_is_on_it() {
        let rect = Rect::new(0, 0, 2, 2);
        let picture: Vec<u8> = [[9, 9, 9, 255]; 6].concat();
        let pixels = drawn(rect, |canvas| {
            canvas.picture(Rect::new(-3, 0, 3, 2), &picture);
            canvas.picture(Rect::new(2, 0, 3, 2), &picture);
            canvas.picture(Rect::new(-2, 1, 3, 2), &picture);
        });
        assert_eq!(at(&pixels, rect, 0, 0), [0, 0, 0, 0]);
        assert_eq!(at(&pixels, rect, 0, 1), [9, 9, 9, 255]);
        assert_eq!(at(&pixels, rect, 1, 1), [0, 0, 0, 0]);
    }

    #[test]
    fn text_is_the_fonts_bits_in_the_colour() {
        let font = radix_fbcon::builtin_font("8x16").unwrap();
        let rect = Rect::new(0, 0, 16, 16);
        let pixels = drawn(rect, |canvas| canvas.text(&font, (0, 0), "I ", Colour::rgb(0x00_00ff)));
        let lit = pixels.as_chunks::<PIXEL>().0.iter().filter(|pixel| pixel[3] != 0).count();
        let glyph = font.glyph('I');
        let bits: u32 = (0..16).map(|row| glyph.row_bits(row).count_ones()).sum();
        assert!(bits > 0);
        assert_eq!(lit as u32, bits);
        assert!(
            pixels
                .as_chunks::<PIXEL>()
                .0
                .iter()
                .all(|pixel| pixel[3] == 0 || *pixel == [255, 0, 0, 255])
        );
    }
}
