// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What fills an outline: colors, gradients and pictures, in color or in
//! gray.

use dukui_render::geometry::{Point, Rect, Size, Transform, Vector};
use dukui_render::paper::{KeptPixels, Pixels, Shading};
use dukui_render::picture::Picture;
use krilla::color::{Color, luma, rgb};
use krilla::image::Image;
use krilla::num::NormalizedF32;
use krilla::paint::{Fill, FillRule, LinearGradient, Paint, RadialGradient, SpreadMethod, Stop};

/// How many pictures are kept to be known again: a mark beside every item
/// of a list is one picture in the file.
const KEPT: usize = 16;

/// `color`, sRGB from 0 to 1, as the file says it.
fn color([red, green, blue, _]: [f32; 4], gray: bool) -> Color {
    let byte = |channel: f32| (channel * 255.0).round().clamp(0.0, 255.0) as u8;
    let [red, green, blue] = [red, green, blue].map(byte);
    if gray {
        luma::Color::new(crate::gray([red, green, blue])).into()
    } else {
        rgb::Color::new(red, green, blue).into()
    }
}

/// `fraction` as krilla takes it.
pub(crate) fn fraction(fraction: f32) -> NormalizedF32 {
    NormalizedF32::new(fraction.clamp(0.0, 1.0)).unwrap_or(NormalizedF32::ONE)
}

/// The fill of a color.
pub(crate) fn solid(ink: [f32; 4], even_odd: bool, gray: bool) -> Fill {
    fill(color(ink, gray).into(), ink[3], even_odd)
}

/// The fill of a gradient.
pub(crate) fn gradient(shading: &Shading, to_page: &Transform, even_odd: bool, gray: bool) -> Fill {
    let stops: Vec<Stop> = shading
        .stops
        .iter()
        .map(|(offset, ink)| Stop {
            offset: fraction(*offset),
            color: color(*ink, gray),
            opacity: fraction(ink[3]),
        })
        .collect();
    let transform = transform(&shading.space.then(to_page));
    let [x1, y1, x2, y2] =
        [shading.from.x, shading.from.y, shading.to.x, shading.to.y].map(|at| at as f32);
    let spread_method = SpreadMethod::Pad;
    let paint: Paint = if shading.radial {
        let radius = (x2 - x1).hypot(y2 - y1);
        let (cx, cy, fx, fy, fr) = (x1, y1, x1, y1, 0.0);
        let cr = radius;
        RadialGradient { cx, cy, cr, fx, fy, fr, transform, spread_method, stops, anti_alias: true }
            .into()
    } else {
        LinearGradient { x1, y1, x2, y2, transform, spread_method, stops, anti_alias: true }.into()
    };
    fill(paint, 1.0, even_odd)
}

fn fill(paint: Paint, opacity: f32, even_odd: bool) -> Fill {
    let rule = if even_odd { FillRule::EvenOdd } else { FillRule::NonZero };
    Fill { paint, opacity: fraction(opacity), rule }
}

/// `transform` as krilla takes it.
pub(crate) fn transform(transform: &Transform) -> krilla::geom::Transform {
    let origin = transform.apply(Point::new(0.0, 0.0));
    let across = transform.apply_vector(Vector::new(1.0, 0.0));
    let down = transform.apply_vector(Vector::new(0.0, 1.0));
    let [a, b, c, d, e, f] =
        [across.x, across.y, down.x, down.y, origin.x, origin.y].map(|number| number as f32);
    krilla::geom::Transform::from_row(a, b, c, d, e, f)
}

/// The pictures drawn lately.
#[derive(Default)]
pub(crate) struct Pictures {
    kept: Vec<(KeptPixels, u32, Image)>,
    gray: bool,
}

impl Pictures {
    /// Has every picture from now on come out in gray, or in color.
    pub(crate) fn set_gray(&mut self, gray: bool) {
        if self.gray != gray {
            self.kept.clear();
            self.gray = gray;
        }
    }

    /// `pixels`, with squares of `by` pixels a side made one.
    pub(crate) fn image(&mut self, pixels: Pixels<'_>, by: u32) -> Image {
        let same =
            |(kept, kept_by, _): &(KeptPixels, u32, Image)| *kept_by == by && kept.are(&pixels);
        if let Some(at) = self.kept.iter().position(same) {
            let found = self.kept.remove(at);
            let image = found.2.clone();
            self.kept.push(found);
            return image;
        }
        let size = [pixels.width(), pixels.height()].map(u32::from);
        let image = image(pixels.rgba(), size, by, self.gray);
        if self.kept.len() == KEPT {
            self.kept.remove(0);
        }
        self.kept.push((pixels.kept(), by, image.clone()));
        image
    }

    /// What the renderer drew.
    pub(crate) fn drawn(&self, picture: &Picture, by: u32) -> Image {
        let size = [picture.width, picture.height].map(u32::from);
        image(&picture.data, size, by, self.gray)
    }
}

/// `rgba`, premultiplied by its opacity, as a picture of the file.
fn image(rgba: &[u8], [width, height]: [u32; 2], by: u32, gray: bool) -> Image {
    let (across, down) = (width.div_ceil(by), height.div_ceil(by));
    let at = |column: u32, row: u32| (row as usize * width as usize + column as usize) * 4;
    let mut straight = Vec::with_capacity(across as usize * down as usize * 4);
    for row in 0..down {
        for column in 0..across {
            let mut sums = [0_u32; 4];
            let mut count = 0;
            for y in row * by..((row + 1) * by).min(height) {
                let row = at(column * by, y)..at(((column + 1) * by).min(width), y);
                for pixel in rgba[row].as_chunks::<4>().0 {
                    for (sum, channel) in sums.iter_mut().zip(pixel) {
                        *sum += u32::from(*channel);
                    }
                    count += 1;
                }
            }
            straight.extend(unmultiplied(sums, count, gray));
        }
    }
    Image::from_rgba8(straight, across, down)
}

/// The mean of `count` premultiplied pixels, which add up to `sums`, with
/// its color as it is without the opacity.
fn unmultiplied([red, green, blue, alpha]: [u32; 4], count: u32, gray: bool) -> [u8; 4] {
    if alpha == 0 {
        // White, so that a reader that smooths a picture as it scales it
        // draws no dark edge.
        return [255, 255, 255, 0];
    }
    // At most 255 each, as no channel of a premultiplied pixel is over its
    // opacity.
    let color = [red, green, blue].map(|sum| ((sum * 255 + alpha / 2) / alpha).min(255) as u8);
    let opacity = ((alpha + count / 2) / count) as u8;
    let [red, green, blue] = if gray { [crate::gray(color); 3] } else { color };
    [red, green, blue, opacity]
}

/// How many pixels a side of a picture go into one of 300 an inch, where
/// `on_page` takes its pixels to points.
pub(crate) fn shrunk(on_page: &Transform) -> u32 {
    let [across, down] = [Vector::new(1.0, 0.0), Vector::new(0.0, 1.0)]
        .map(|side| on_page.apply_vector(side))
        .map(|side| side.x.hypot(side.y) * crate::SCALE);
    let longest = across.max(down);
    if longest > 0.0 { (1.0 / longest).floor().clamp(1.0, 64.0) as u32 } else { 1 }
}

/// How much larger `space` makes things, if it does nothing else but move
/// them.
pub(crate) fn scales(space: &Transform) -> Option<f64> {
    let across = space.apply_vector(Vector::new(1.0, 0.0));
    let down = space.apply_vector(Vector::new(0.0, 1.0));
    let straight = across.y == 0.0 && down.x == 0.0 && (across.x - down.y).abs() < 1e-9;
    (straight && across.x > 0.0).then_some(across.x)
}

/// Where the pixels of a picture of `width` by `height` come to lie, if
/// they lie straight.
pub(crate) fn lies(space: &Transform, width: u16, height: u16) -> Option<Rect> {
    let of = transform(space);
    let straight = of.ky() == 0.0 && of.kx() == 0.0;
    let end = Point::new(width.into(), height.into());
    straight.then(|| Rect::from_points(space.apply(Point::new(0.0, 0.0)), space.apply(end)))
}

/// A size as krilla takes it.
pub(crate) fn size(size: Size) -> Option<krilla::geom::Size> {
    krilla::geom::Size::from_wh(size.width as f32, size.height as f32)
}
