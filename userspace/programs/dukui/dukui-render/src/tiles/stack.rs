// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A stack: scenes and pictures, each drawn over those before it into one
//! target, as a window's frame is its base with its layers over it
//! (section 35.4).
//!
//! A picture is a layer's pixels, drawn once and kept, so a layer that
//! moves, fades or scrolls is drawn again only where its content changed.
//! Each tile replays the pieces that meet it into one context, so a piece
//! clipped or faded over another blends as the scene's own groups do, and
//! the tile's bytes still depend only on the stack and where the tile is.

use std::sync::Arc;

use vello_common::kurbo::{Rect, Shape as _};
use vello_common::paint::{Image, ImageSource, PaintType};
use vello_common::peniko::{Extend, Fill, ImageQuality, ImageSampler};
use vello_common::pixmap::Pixmap;
use vello_cpu::RenderContext;

use super::{PixelRect, Pixels, translate};
use crate::geometry::Transform;
use crate::scene::{Bounds, Scene};

/// Pixels drawn once and kept, in the renderer's order: a layer's
/// (section 35.4). A stack draws it where a transform puts it.
#[derive(Clone, Debug)]
pub struct Picture {
    pixmap: Arc<Pixmap>,
}

impl Picture {
    /// A transparent picture of `width` by `height` pixels.
    #[must_use]
    pub fn new(width: u16, height: u16) -> Self {
        Self { pixmap: Arc::new(Pixmap::new(width, height)) }
    }

    /// Its width in pixels.
    #[must_use]
    pub fn width(&self) -> u16 {
        self.pixmap.width()
    }

    /// Its height in pixels.
    #[must_use]
    pub fn height(&self) -> u16 {
        self.pixmap.height()
    }

    /// The bytes of its pixels.
    #[must_use]
    pub fn bytes(&self) -> usize {
        usize::from(self.width()) * usize::from(self.height()) * 4
    }

    /// Its pixels, to draw into: none only while a stack that draws it
    /// is being drawn.
    pub fn pixels(&mut self) -> Option<Pixels<'_>> {
        let pixmap = Arc::get_mut(&mut self.pixmap)?;
        let (width, height) = (pixmap.width(), pixmap.height());
        Pixels::new(pixmap.data_as_u8_slice_mut(), width, height, usize::from(width) * 4)
    }

    /// A picture of `pixmap`'s pixels.
    pub(crate) fn from_pixmap(pixmap: Pixmap) -> Self {
        Self { pixmap: Arc::new(pixmap) }
    }

    /// Its pixmap, for its memory to be used again: none while a stack
    /// that draws it is being drawn, when the picture is given back.
    pub(crate) fn into_pixmap(self) -> Result<Pixmap, Picture> {
        Arc::try_unwrap(self.pixmap).map_err(|pixmap| Picture { pixmap })
    }

    /// The bytes its memory holds, which may be more than its pixels use.
    pub(crate) fn capacity(&self) -> usize {
        self.pixmap.capacity() * 4
    }

    /// Its pixels, row after row, in the renderer's order.
    pub(super) fn data(&self) -> &[u8] {
        self.pixmap.data_as_u8_slice()
    }

    /// The rectangle of its pixels, in its own.
    fn rect(&self) -> Rect {
        Rect::new(0.0, 0.0, f64::from(self.width()), f64::from(self.height()))
    }
}

/// One piece of a stack.
#[derive(Clone, Copy, Debug)]
pub struct Piece<'a> {
    /// What it draws.
    pub content: Content<'a>,
    /// The target's pixels it may cover, or all of them.
    pub clip: Option<PixelRect>,
    /// How much of it shows, from 0 to 1.
    pub opacity: f32,
}

/// What a piece of a stack draws.
#[derive(Clone, Copy, Debug)]
pub enum Content<'a> {
    /// A scene, its pixel (0, 0) at `at` in the target.
    Scene {
        /// The scene.
        scene: &'a Scene,
        /// Where its origin goes.
        at: (i32, i32),
    },
    /// A picture, its pixels taken into the target's by `transform`. A
    /// translation by whole pixels copies them as they are; any other
    /// transform samples them bilinearly.
    Picture {
        /// The picture.
        picture: &'a Picture,
        /// From the picture's pixels to the target's.
        transform: Transform,
    },
    /// The next `members` pieces, drawn as one group: the group's clip
    /// and opacity are the piece's, so pieces that overlap inside it are
    /// faded together, as a layer and the layers in it are. A group may
    /// hold groups.
    Group {
        /// How many of the pieces after it are in it, those in groups
        /// inside it counted.
        members: usize,
    },
}

/// The target's pixels each piece of `stack` can touch: a group, those
/// its members can.
pub(super) fn bounds_of_pieces(stack: &[Piece<'_>]) -> Vec<Bounds> {
    let mut bounds = vec![Bounds::EMPTY; stack.len()];
    // From the top, so that a group's members are known before it.
    for (at, piece) in stack.iter().enumerate().rev() {
        if piece.opacity <= 0.0 {
            continue;
        }
        let touched = match piece.content {
            Content::Scene { scene, at } => scene.bounds().shifted(at.0, at.1),
            Content::Picture { picture, transform } => {
                Bounds::around(transform.to_kurbo().transform_rect_bbox(picture.rect()))
            }
            Content::Group { members } => {
                let end = (at + 1 + members).min(stack.len());
                bounds[at + 1..end].iter().fold(Bounds::EMPTY, |all, member| all.union(*member))
            }
        };
        bounds[at] = piece.clip.map_or(touched, |clip| touched.intersect(bounds_of(clip)));
    }
    bounds
}

/// The groups a piece opened in a tile's context, to close after it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Opened {
    clipped: bool,
    faded: bool,
}

/// Opens the groups `piece` is drawn in, in the context of the tile whose
/// top left is `origin`: its clip, then its opacity. A group's members are
/// drawn inside both until [`close`].
pub(super) fn open(context: &mut RenderContext, piece: &Piece<'_>, origin: (i32, i32)) -> Opened {
    let clipped = if let Some(clip) = piece.clip {
        context.set_transform(translate(origin.0, origin.1));
        context.push_clip_rect(&rect_of(clip));
        true
    } else {
        false
    };
    let faded = piece.opacity < 1.0;
    if faded {
        context.push_opacity_layer(piece.opacity);
    }
    Opened { clipped, faded }
}

/// Closes what [`open`] opened.
pub(super) fn close(context: &mut RenderContext, opened: Opened) {
    if opened.faded {
        context.pop_layer();
    }
    if opened.clipped {
        context.pop_clip();
    }
}

/// Paints `picture` through `transform` in the context of the tile whose
/// top left is `origin`.
pub(super) fn paint_picture(
    context: &mut RenderContext,
    picture: &Picture,
    transform: Transform,
    origin: (i32, i32),
) {
    let affine = transform.to_kurbo();
    let whole = whole_offset(transform).is_some();
    let quality = if whole { ImageQuality::Low } else { ImageQuality::Medium };
    let sampler =
        ImageSampler { x_extend: Extend::Pad, y_extend: Extend::Pad, quality, alpha: 1.0 };
    let image = Image { image: ImageSource::Pixmap(Arc::clone(&picture.pixmap)), sampler };
    context.set_transform(translate(origin.0, origin.1));
    context.set_fill_rule(Fill::NonZero);
    context.set_paint_transform(affine);
    context.set_paint(PaintType::Image(image));
    let [a, b, c, d, _, _] = affine.as_coeffs();
    if b == 0.0 && c == 0.0 && a > 0.0 && d > 0.0 {
        context.fill_rect(&affine.transform_rect_bbox(picture.rect()));
    } else {
        context.fill_path(&(affine * picture.rect().to_path(0.1)));
    }
}

/// How far `transform` moves a picture, if it only moves it by whole pixels,
/// so that the picture's pixels land on the target's one for one.
pub(super) fn whole_offset(transform: Transform) -> Option<(i32, i32)> {
    let [a, b, c, d, x, y] = transform.to_kurbo().as_coeffs();
    let whole = |by: f64| by.fract() == 0.0 && by.abs() < f64::from(i32::MAX / 2);
    #[expect(clippy::cast_possible_truncation, reason = "whole, and far inside i32's range")]
    let by = (x as i32, y as i32);
    ((a, b, c, d) == (1.0, 0.0, 0.0, 1.0) && whole(x) && whole(y)).then_some(by)
}

/// A rectangle of whole pixels as the renderer's.
fn rect_of(rect: PixelRect) -> Rect {
    let (x, y) = (f64::from(rect.x), f64::from(rect.y));
    Rect::new(x, y, x + f64::from(rect.width), y + f64::from(rect.height))
}

/// A rectangle of whole pixels as a box of them.
fn bounds_of(rect: PixelRect) -> Bounds {
    let (x, y) = (i32::from(rect.x), i32::from(rect.y));
    Bounds { x0: x, y0: y, x1: x + i32::from(rect.width), y1: y + i32::from(rect.height) }
}

#[cfg(test)]
mod tests {
    use vello_common::fearless_simd::Level;

    use super::super::TILE;
    use super::*;
    use crate::color::Color;
    use crate::geometry::{Point, Rect as Area, Size, Vector};
    use crate::painter::Painter;
    use crate::tiles::{CallingThread, Order, Renderer};

    const SIZE: (u16, u16) = (600, 520);

    /// A scene of whole-pixel rectangles, which every offset draws alike.
    fn squares(color: Color) -> Scene {
        let mut scene = Scene::new(1.0);
        let all = Area::new(Point::new(0.0, 0.0), Size::new(300.0, 300.0));
        let mut painter = Painter::new(&mut scene, all);
        for n in 0..6 {
            let at = f64::from(n) * 40.0;
            painter.fill(&Area::new(Point::new(at, at), Size::new(64.0, 24.0)), color);
        }
        scene
    }

    fn draw(stack: &[Piece<'_>], order: Order, damage: &[PixelRect], data: &mut [u8]) {
        let stride = usize::from(SIZE.0) * 4;
        let mut target = Pixels::new(data, SIZE.0, SIZE.1, stride).unwrap().with_order(order);
        Renderer::with_level(Level::fallback()).draw_stack(
            stack,
            &mut target,
            damage,
            &CallingThread,
        );
    }

    fn whole() -> PixelRect {
        PixelRect { x: 0, y: 0, width: SIZE.0, height: SIZE.1 }
    }

    fn blank() -> Vec<u8> {
        vec![0; usize::from(SIZE.0) * usize::from(SIZE.1) * 4]
    }

    fn scene_at(scene: &Scene, at: (i32, i32)) -> Piece<'_> {
        Piece { content: Content::Scene { scene, at }, clip: None, opacity: 1.0 }
    }

    #[test]
    fn a_buffer_s_order_is_the_renderer_s_with_red_and_blue_swapped() {
        let scene = squares(Color::rgb8(200, 100, 30));
        let (mut rgba, mut bgra) = (blank(), blank());
        draw(&[scene_at(&scene, (5, 7))], Order::Rgba, &[whole()], &mut rgba);
        draw(&[scene_at(&scene, (5, 7))], Order::Bgra, &[whole()], &mut bgra);
        let swapped: Vec<u8> =
            rgba.as_chunks::<4>().0.iter().flat_map(|[r, g, b, a]| [*b, *g, *r, *a]).collect();
        assert!(bgra == swapped);
        assert!(rgba.iter().any(|byte| *byte != 0));
    }

    #[test]
    fn a_picture_placed_by_whole_pixels_shows_what_its_scene_draws_there() {
        let scene = squares(Color::hex("#2266aa"));
        let mut picture = Picture::new(300, 300);
        let mut pixels = picture.pixels().unwrap();
        Renderer::with_level(Level::fallback()).draw(&scene, &mut pixels, None, &CallingThread);
        for at in [(0, 0), (256, 0), (37, 129), (-20, 300)] {
            let (mut drawn, mut placed) = (blank(), blank());
            draw(&[scene_at(&scene, at)], Order::Bgra, &[whole()], &mut drawn);
            let by = Vector::new(f64::from(at.0), f64::from(at.1));
            let content =
                Content::Picture { picture: &picture, transform: Transform::translate(by) };
            draw(
                &[Piece { content, clip: None, opacity: 1.0 }],
                Order::Bgra,
                &[whole()],
                &mut placed,
            );
            assert!(drawn == placed, "at {at:?}");
        }
    }

    #[test]
    fn a_picture_laid_on_top_is_as_the_renderer_draws_it() {
        // A picture of every cover there is, clear and opaque runs among
        // them, over a ground that shows through.
        let ground = squares(Color::hex("#2266aa"));
        let mut picture = Picture::new(300, 300);
        let mut random = 1_u32;
        let pixels = picture.pixels().unwrap();
        for (number, pixel) in pixels.data.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let alpha = match number / 21 % 4 {
                0 => 0,
                1 => 255,
                _ => random >> 24,
            };
            let part = |shift: u32| u8::try_from((random >> shift & 0xff) * alpha / 255).unwrap();
            *pixel = [part(0), part(8), part(16), u8::try_from(alpha).unwrap()];
        }
        let nothing = Scene::new(1.0);
        let mut clear = Scene::new(1.0);
        let all = Area::new(Point::new(0.0, 0.0), Size::new(600.0, 520.0));
        Painter::new(&mut clear, all).fill(&all, Color::rgb8(0, 0, 0).with_alpha(0.0));
        let clip = PixelRect { x: 30, y: 41, width: 211, height: 260 };
        for level in [Level::fallback(), Level::new()] {
            for order in [Order::Rgba, Order::Bgra] {
                for (at, clip) in [((0, 0), None), ((37, 129), Some(clip)), ((-20, -7), Some(clip))]
                {
                    let by = Vector::new(f64::from(at.0), f64::from(at.1));
                    let content =
                        Content::Picture { picture: &picture, transform: Transform::translate(by) };
                    let picture = Piece { content, clip, opacity: 1.0 };
                    // A clear scene over all has the renderer draw both.
                    let [laid, drawn] = [&nothing, &clear].map(|over| {
                        let mut data = blank();
                        let stack = [scene_at(&ground, (0, 0)), picture, scene_at(over, (0, 0))];
                        let mut target =
                            Pixels::new(&mut data, SIZE.0, SIZE.1, usize::from(SIZE.0) * 4)
                                .unwrap()
                                .with_order(order);
                        let renderer = Renderer::with_level(level);
                        renderer.draw_stack(&stack, &mut target, &[whole()], &CallingThread);
                        data
                    });
                    // The renderer draws the blocks of four pixels at a
                    // rectangle's sides as an outline's, which may round
                    // another way.
                    let whole = PixelRect { x: 0, y: 0, width: 337, height: 429 };
                    let shown = clip.unwrap_or(whole);
                    let lies = [at.0.max(0), at.1.max(0), at.0 + 300, at.1 + 300];
                    let lies = lies.map(|side| u16::try_from(side).unwrap() / 4);
                    let sides = |from: u16, length: u16, lies: [u16; 2]| {
                        [from / 4, (from + length) / 4, TILE / 4, lies[0], lies[1]]
                    };
                    let across = sides(shown.x, shown.width, [lies[0], lies[2]]);
                    let down = sides(shown.y, shown.height, [lies[1], lies[3]]);
                    let row = usize::from(SIZE.0) * 4;
                    for (place, (laid, drawn)) in laid.iter().zip(&drawn).enumerate() {
                        let block = |at: usize| u16::try_from(at / 4).unwrap();
                        let (x, y) = (block(place % row / 4), block(place / row));
                        let near = u8::from(across.contains(&x) || down.contains(&y));
                        assert!(
                            laid.abs_diff(*drawn) <= near,
                            "{level:?} {order:?} at {at:?} in {clip:?}: {laid} for {drawn} at {place}"
                        );
                    }
                    assert!(laid.iter().any(|byte| *byte != 0));
                }
            }
        }
    }

    #[test]
    fn a_piece_is_clipped_and_faded_over_those_before_it() {
        let ground = squares(Color::rgb8(255, 255, 255));
        let mut over = Scene::new(1.0);
        let all = Area::new(Point::new(0.0, 0.0), Size::new(600.0, 520.0));
        Painter::new(&mut over, all).fill(&all, Color::rgb8(255, 0, 0));
        let clip = PixelRect { x: 0, y: 0, width: 50, height: 50 };
        let stack = [
            scene_at(&ground, (0, 0)),
            Piece { clip: Some(clip), opacity: 0.5, ..scene_at(&over, (0, 0)) },
        ];
        let mut data = blank();
        draw(&stack, Order::Rgba, &[whole()], &mut data);
        let pixel = |x: usize, y: usize| {
            let at = (y * usize::from(SIZE.0) + x) * 4;
            [data[at], data[at + 1], data[at + 2], data[at + 3]]
        };
        // Half of red over white, half of red over nothing, within the 8-bit
        // pipeline's rounding, and outside the clip the white square alone.
        let near =
            |got: [u8; 4], want: [u8; 4]| got.iter().zip(want).all(|(a, b)| a.abs_diff(b) <= 1);
        assert!(near(pixel(10, 10), [255, 128, 128, 255]), "{:?}", pixel(10, 10));
        assert!(near(pixel(10, 40), [128, 0, 0, 128]), "{:?}", pixel(10, 40));
        assert_eq!(pixel(60, 10), [255, 255, 255, 255]);
        assert_eq!(pixel(500, 500), [0, 0, 0, 0]);
    }

    #[test]
    fn only_the_blocks_a_damage_rectangle_touches_are_drawn() {
        let scene = squares(Color::rgb8(10, 20, 30));
        let mut data = vec![7; blank().len()];
        let damage = [
            PixelRect { x: 10, y: 10, width: 4, height: 4 },
            PixelRect { x: 300, y: 300, width: 1, height: 1 },
        ];
        draw(&[scene_at(&scene, (0, 0))], Order::Rgba, &damage, &mut data);
        for (at, byte) in data.iter().enumerate() {
            let (x, y) = ((at / 4) % usize::from(SIZE.0), at / 4 / usize::from(SIZE.0));
            let drawn = matches!((x, y), (8..16, 8..16) | (300..304, 300..304));
            assert_eq!(*byte == 7, !drawn, "byte {at}");
        }
    }

    #[test]
    fn a_picture_a_stack_still_holds_lends_no_pixels() {
        let mut picture = Picture::new(4, 4);
        let held = picture.clone();
        assert!(picture.pixels().is_none());
        drop(held);
        assert_eq!(picture.pixels().map(|pixels| pixels.width()), Some(4));
        assert_eq!(picture.bytes(), 64);
    }
}
