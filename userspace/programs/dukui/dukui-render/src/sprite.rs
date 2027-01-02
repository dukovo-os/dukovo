// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Sprites: drawings recorded once and shown many times, each time where a
//! [`Pose`] puts them, turned, sized, tinted or faded (section 22.10 of the
//! DukUI design).
//!
//! A [`Sprite`] is recorded through the same painter as everything else, at
//! the display's scale. The renderer draws it into pixels the first time it
//! shows, and from then on only samples those: a drone of sixty shapes with
//! a glow costs what its pixels do, whatever it is made of. A copy of a
//! sprite shares its recording and its pixels, so a game keeps its sprites
//! and places them by reference. The renderer lays them in `tiles::sprites`.

use std::sync::{Arc, OnceLock};
use std::vec::Vec;

use vello_common::fearless_simd::Level;

use crate::color::Color;
use crate::geometry::{Point, Rect, Size, Transform, Vector};
use crate::painter::Painter;
use crate::scene::{Bounds, Scene};
use crate::tiles::{Pixels, Renderer, TileWorkers};

/// The clear pixels around a sprite's own on each side, which let its edges
/// fade into what is beneath when it lies between pixels or is turned.
const RING: u16 = 1;

/// How many times a sprite's pixels are halved at most, for showing it
/// smaller than it was drawn.
const HALVINGS: usize = 4;

/// The widest and tallest a sprite's pixels are, its ring aside.
const LARGEST: u16 = 16_384;

/// A drawing recorded once, to be shown many times.
///
/// ```
/// use dukui_render::color::Color;
/// use dukui_render::geometry::{Circle, Point, Rect, Size};
/// use dukui_render::painter::Painter;
/// use dukui_render::scene::Scene;
/// use dukui_render::sprite::{Pose, Sprite};
///
/// let star = Sprite::draw(Size::new(16.0, 16.0), 2.0, |painter| {
///     painter.fill(&Circle::new(Point::new(8.0, 8.0), 6.0), Color::hex("#FFE3A8"));
/// });
/// let mut scene = Scene::new(2.0);
/// let sky = Rect::new(Point::new(0.0, 0.0), Size::new(300.0, 200.0));
/// let mut painter = Painter::new(&mut scene, sky);
/// painter.sprite(&star, Point::new(40.0, 30.0));
/// painter.sprite(&star, Pose::at(Point::new(90.0, 60.0)).turned(0.5).faded(0.4));
/// ```
#[derive(Clone, Debug)]
pub struct Sprite {
    drawing: Arc<Drawing>,
}

#[derive(Debug)]
struct Drawing {
    size: Size,
    scene: Arc<Scene>,
    /// Those of its own device pixels that the scene can touch: the box is
    /// often much larger, so that all sprites of a kind have one middle.
    touched: Bounds,
    /// Its pixels, where it was made of them.
    given: Option<Texels>,
    /// Its pixels, and then those of each halving, made as they first show:
    /// the ones a renderer with the machine's own instructions draws, and
    /// the ones a renderer without any draws, as a golden image's does.
    /// Those may differ by the last bit of a channel.
    levels: [[OnceLock<Texels>; HALVINGS + 1]; 2],
}

/// Two are equal when one is a clone of the other: what is drawn alike twice
/// is two sprites.
impl PartialEq for Sprite {
    fn eq(&self, other: &Sprite) -> bool {
        self.is(other)
    }
}

impl Sprite {
    /// Records what `draw` draws in a box of `size` logical pixels, from its
    /// top left corner on, for a display of `scale` device pixels to a
    /// logical one. What reaches past the box is cut off.
    ///
    /// It shows at its sharpest in its own size on such a display. When the
    /// scale changes, a game draws its sprites again; until then the pixels
    /// there are stretched.
    #[must_use]
    pub fn draw(size: Size, scale: f64, draw: impl FnOnce(&mut Painter<'_>)) -> Sprite {
        let mut scene = Scene::in_gray(scale);
        draw(&mut Painter::new(&mut scene, Rect::new(Point::new(0.0, 0.0), size)));
        Sprite::recorded(Arc::new(scene), size)
    }

    /// A sprite of `width` by `height` device pixels that shows `scene`,
    /// which is gray.
    pub(crate) fn of(scene: Arc<Scene>, (width, height): (u16, u16)) -> Sprite {
        let logical = |pixels: u16| f64::from(pixels) / scene.scale();
        let size = Size::new(logical(width), logical(height));
        Sprite::recorded(scene, size)
    }

    /// A sprite of pixels that something else drew: `width` by `height` of
    /// them, for a display of `scale` device pixels to a logical one, from
    /// `rows`, each blue first and alpha last with its colors multiplied by
    /// that. This is how a Wayland buffer in the format `argb8888` has them.
    /// A color that is more than its alpha is held to it, so pixels from
    /// another program can't be anything but pixels. `None` where a side is 0
    /// or more than 16,384 or the rows are not that many or that long.
    #[must_use]
    pub fn from_rows<'p>(
        (width, height): (u16, u16),
        scale: f64,
        rows: impl IntoIterator<Item = &'p [u8]>,
    ) -> Option<Sprite> {
        if width == 0 || height == 0 || width.max(height) > LARGEST {
            return None;
        }
        let texels = Texels::from_rows(width.into(), height.into(), rows)?;
        let scene = Arc::new(Scene::in_gray(scale));
        let size = Size::new(f64::from(width) / scale, f64::from(height) / scale);
        let touched = Bounds { x0: 0, y0: 0, x1: width.into(), y1: height.into() };
        let levels = Default::default();
        let drawing = Drawing { size, scene, touched, given: Some(texels), levels };
        Some(Sprite { drawing: Arc::new(drawing) })
    }

    fn recorded(scene: Arc<Scene>, size: Size) -> Sprite {
        let (touched, levels) = (scene.bounds(), Default::default());
        Sprite { drawing: Arc::new(Drawing { size, scene, touched, given: None, levels }) }
    }

    /// The box it was drawn in, in logical pixels.
    #[must_use]
    pub fn size(&self) -> Size {
        self.drawing.size
    }

    /// The device pixels to a logical one that it was drawn for.
    #[must_use]
    pub fn scale(&self) -> f64 {
        self.drawing.scene.scale()
    }

    /// Whether `other` is a copy of it, and so looks the same.
    pub(crate) fn is(&self, other: &Sprite) -> bool {
        Arc::ptr_eq(&self.drawing, &other.drawing)
    }

    /// Its width and height in its own device pixels.
    pub(crate) fn pixels(&self) -> (u16, u16) {
        let Size { width, height } = self.drawing.size;
        // Held to what a sprite may measure, so the cast is exact.
        #[expect(clippy::cast_possible_truncation, reason = "held far inside u16's range")]
        #[expect(clippy::cast_sign_loss, reason = "held above 0")]
        let whole = |length: f64| {
            // A length that is whole but for its rounding takes no pixel more.
            let pixels = (length * self.scale() - 1.0e-6).ceil();
            pixels.clamp(1.0, f64::from(LARGEST)) as u16
        };
        (whole(width), whole(height))
    }

    /// Those of its own device pixels that show something of it when they are
    /// halved `halvings` times and sampled, half of such a pixel around them
    /// among them: so far they may reach past its box, whose edge fades.
    pub(crate) fn touched(&self, halvings: usize) -> Bounds {
        // Half a pixel at either side is what a sample blends with, and the
        // halved pixels lie at whole steps from the corner.
        let (step, beside) = (1 << halvings, (1 << halvings) / 2 + 1);
        let up = |at: i32| at.saturating_add(step - 1).div_euclid(step) * step;
        let down = |at: i32| at.div_euclid(step) * step;
        let (width, height) = self.pixels();
        let own = Bounds { x0: 0, y0: 0, x1: width.into(), y1: height.into() };
        let Bounds { x0, y0, x1, y1 } = self.drawing.touched.intersect(own);
        Bounds { x0: down(x0), y0: down(y0), x1: up(x1), y1: up(y1) }.grown(beside)
    }

    /// Its pixels halved `halvings` times as a renderer at `level` draws
    /// them, if they are made.
    pub(crate) fn texels(&self, halvings: usize, level: Level) -> Option<&Texels> {
        match &self.drawing.given {
            Some(given) if halvings == 0 => Some(given),
            _ => self.levels(level)[halvings].get(),
        }
    }

    fn levels(&self, level: Level) -> &[OnceLock<Texels>; HALVINGS + 1] {
        &self.drawing.levels[usize::from(level.is_fallback())]
    }

    /// Makes its pixels halved `halvings` times, drawn on `workers`.
    pub(crate) fn make(&self, halvings: usize, renderer: &Renderer, workers: &dyn TileWorkers) {
        let levels = self.levels(renderer.level());
        if self.drawing.given.is_none() {
            levels[0].get_or_init(|| {
                Texels::drawn(&self.drawing.scene, self.pixels(), renderer, workers)
            });
        }
        for (finer, level) in levels[1..=halvings].iter().enumerate() {
            level.get_or_init(|| {
                let finer = self.texels(finer, renderer.level());
                let finer = finer.expect("each level is made after the finer");
                finer.halved()
            });
        }
    }
}

/// The halvings to sample a sprite's pixels from when each is shown `scale`
/// device pixels wide: the smallest pixels that are not smaller than those.
pub(crate) fn halvings_for(mut scale: f64) -> usize {
    let mut halvings = 0;
    while scale <= 0.5 && halvings < HALVINGS {
        scale *= 2.0;
        halvings += 1;
    }
    halvings
}

/// A sprite's pixels, premultiplied sRGB with red first, in a ring of clear
/// ones.
#[derive(Debug)]
pub(crate) struct Texels {
    /// How many of them a row has, the ring's two among them.
    pub(crate) width: usize,
    /// The rows, the ring's two among them.
    pub(crate) height: usize,
    data: Vec<[u8; 4]>,
    /// Whether every pixel but the ring's is opaque.
    pub(crate) opaque: bool,
}

impl Texels {
    /// `scene` in `width` by `height` pixels.
    fn drawn(
        scene: &Scene,
        (width, height): (u16, u16),
        renderer: &Renderer,
        workers: &dyn TileWorkers,
    ) -> Texels {
        let mut texels = Texels::clear(width.into(), height.into());
        let ring = usize::from(RING);
        let stride = texels.width * 4;
        let within = &mut texels.data.as_flattened_mut()[ring * stride + ring * 4..];
        let mut pixels = Pixels::new(within, width, height, stride)
            .expect("the ringed pixels hold the sprite's rows");
        renderer.draw(scene, &mut pixels, None, workers);
        let rows = (0..usize::from(height)).map(|row| texels.row(row + ring));
        texels.opaque = rows
            .flat_map(|row| &row[ring..ring + usize::from(width)])
            .all(|&[.., alpha]| alpha == u8::MAX);
        texels
    }

    /// `rows` of `width` pixels, `height` of them, blue first.
    fn from_rows<'p>(
        width: usize,
        height: usize,
        rows: impl IntoIterator<Item = &'p [u8]>,
    ) -> Option<Texels> {
        let ring = usize::from(RING);
        let mut texels = Texels::clear(width, height);
        let mut least = u8::MAX;
        let mut rows = rows.into_iter();
        for to in texels.data.chunks_exact_mut(width + 2 * ring).skip(ring).take(height) {
            let (from, []) = rows.next()?.as_chunks::<4>() else { return None };
            if from.len() != width {
                return None;
            }
            for (to, &[blue, green, red, alpha]) in to[ring..][..width].iter_mut().zip(from) {
                *to = [red.min(alpha), green.min(alpha), blue.min(alpha), alpha];
                least = least.min(alpha);
            }
        }
        texels.opaque = least == u8::MAX;
        rows.next().is_none().then_some(texels)
    }

    /// Clear pixels, `width` by `height` in their ring.
    fn clear(width: usize, height: usize) -> Texels {
        let ring = 2 * usize::from(RING);
        let (width, height) = (width + ring, height + ring);
        Texels { width, height, data: vec![[0; 4]; width * height], opaque: false }
    }

    /// The row `row`, the ring's pixels among its.
    pub(crate) fn row(&self, row: usize) -> &[[u8; 4]] {
        &self.data[row * self.width..][..self.width]
    }

    /// The pixels from the one numbered `index`, counted along the rows, on.
    #[inline(always)]
    pub(crate) fn from(&self, index: usize) -> &[[u8; 4]] {
        self.data.get(index..).unwrap_or_default()
    }

    /// It at half its width and height, each pixel the average of four.
    fn halved(&self) -> Texels {
        let ring = usize::from(RING);
        let own = |length: usize| length - 2 * ring;
        let mut half = Texels::clear(own(self.width).div_ceil(2), own(self.height).div_ceil(2));
        let width = half.width;
        for (row, to) in half.data.chunks_exact_mut(width).enumerate().skip(ring) {
            // Past the last row lies the ring, and nothing past the ring.
            let above = ring + (row - ring) * 2;
            if above + 1 >= self.height {
                break;
            }
            let (above, below) = (self.row(above), self.row(above + 1));
            let four = above[ring..].chunks(2).zip(below[ring..].chunks(2));
            for (to, (above, below)) in to[ring..width - ring].iter_mut().zip(four) {
                *to = std::array::from_fn(|channel| {
                    let sum: u16 =
                        above.iter().chain(below).map(|pixel| u16::from(pixel[channel])).sum();
                    u8::try_from((sum + 2) / 4).unwrap_or(u8::MAX)
                });
            }
        }
        half
    }
}

/// Where a sprite shows, and how: its middle on a point, turned about it,
/// larger or smaller, tinted, faded, or as light.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    point: Point,
    /// Whether `point` is where its top left corner goes and not its middle.
    corner: bool,
    turn: f64,
    size: f64,
    tint: Option<Color>,
    opacity: f32,
    light: bool,
}

impl Pose {
    /// The sprite's middle at `middle`, as it was drawn.
    #[must_use]
    pub const fn at(middle: Point) -> Pose {
        Pose {
            point: middle,
            corner: false,
            turn: 0.0,
            size: 1.0,
            tint: None,
            opacity: 1.0,
            light: false,
        }
    }

    /// The sprite's top left corner at `corner`, as it was drawn: a card on
    /// its pile, whose edges then lie on the same pixels as those of what
    /// is around it.
    #[must_use]
    pub const fn from_corner(corner: Point) -> Pose {
        Pose { corner: true, ..Pose::at(corner) }
    }

    /// Turned about its middle by `angle` radians, clockwise on screen.
    #[must_use]
    pub const fn turned(self, angle: f64) -> Pose {
        Pose { turn: angle, ..self }
    }

    /// `factor` times as large, about its middle.
    #[must_use]
    pub const fn sized(self, factor: f64) -> Pose {
        Pose { size: factor, ..self }
    }

    /// Each of its colors multiplied by `color`, whose opacity fades it: a
    /// white glow becomes one of that color.
    #[must_use]
    pub const fn tinted(self, color: Color) -> Pose {
        Pose { tint: Some(color), ..self }
    }

    /// At `fraction` of its opacity, from 0 to 1.
    #[must_use]
    pub const fn faded(self, fraction: f32) -> Pose {
        Pose { opacity: fraction, ..self }
    }

    /// As light that falls on what is beneath, which it brightens and never
    /// covers: a glow, a spark, a beam. It is drawn as `BlendMode::Screen`
    /// blends.
    #[must_use]
    pub const fn as_light(self) -> Pose {
        Pose { light: true, ..self }
    }

    /// Whether it falls on what is beneath as light.
    pub(crate) fn is_light(&self) -> bool {
        self.light
    }

    /// From the logical pixels of a sprite of `size` to those of the space
    /// it is placed in.
    pub(crate) fn transform(&self, size: Size) -> Transform {
        let middle = Vector::new(size.width / 2.0, size.height / 2.0);
        let to = if self.corner { self.point + middle } else { self.point };
        // A sprite that is only moved is moved exactly.
        if self.turn == 0.0 && self.size == 1.0 {
            return Transform::translate(to - Point::new(middle.x, middle.y));
        }
        let mut shape = Transform::scale(self.size);
        if self.turn != 0.0 {
            shape = shape.then(&Transform::rotate(self.turn));
        }
        Transform::translate(-middle)
            .then(&shape)
            .then(&Transform::translate(to - Point::default()))
    }

    /// What each channel of its premultiplied pixels is multiplied by, in
    /// parts of 256: red, green, blue and alpha.
    pub(crate) fn factors(&self) -> [u16; 4] {
        let [red, green, blue, alpha] = self.tint.map_or([1.0; 4], Color::to_standard);
        let opacity = alpha * self.opacity;
        [red, green, blue, 1.0].map(|share| {
            let share = f64::from(share.clamp(0.0, 1.0)) * f64::from(opacity.clamp(0.0, 1.0));
            // From 0 to 256, so the cast is exact.
            #[expect(clippy::cast_possible_truncation, reason = "held far inside u16's range")]
            #[expect(clippy::cast_sign_loss, reason = "held above 0")]
            let parts = (share * 256.0).round() as u16;
            parts
        })
    }
}

impl From<Point> for Pose {
    fn from(middle: Point) -> Pose {
        Pose::at(middle)
    }
}

#[cfg(test)]
mod tests;
