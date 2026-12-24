// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Pixels of windowd's own, drawn for the pixels of one screen
//! (ADR 0878).
//!
//! The strips of a window's frame, a panel, the picker, a banner and a
//! tip are each drawn from the theme as it is in the pixels of the
//! screen they show on ([`window_frame::Theme::zoomed`]): a line is
//! whole pixels wide and the letters are shaped for the size they show
//! at, whatever the screen's zoom. On that screen a picture's pixels
//! are the screen's own, one for one, and its corner is the nearest
//! pixel to its place on the desktop. On a screen of another zoom,
//! which a window that lies over two screens reaches, the same pixels
//! show as much larger or smaller as that screen's zoom is of the
//! picture's.

use std::convert::Infallible;

use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::memory::{
    MemoryRenderBuffer, MemoryRenderBufferRenderElement,
};
use smithay::backend::renderer::element::{Element, Id, Kind, RenderElement, UnderlyingStorage};
use smithay::backend::renderer::pixman::{PixmanError, PixmanFrame, PixmanRenderer};
use smithay::backend::renderer::utils::{CommitCounter, DamageSet, OpaqueRegions};
use smithay::utils::{Buffer, Logical, Physical, Point, Rectangle, Scale, Size, Transform};

use window_frame::canvas::PIXEL;
use window_frame::{Canvas, Rect, Zoom};

/// Where what was drawn for the pixels of a screen at one zoom lies on
/// a screen: from a corner, pixel for pixel on a screen of that zoom,
/// and as much larger or smaller on another as its zoom is of that one.
#[derive(Debug, Clone, Copy)]
pub struct Fit {
    corner: Point<i32, Physical>,
    /// How many of the screen's pixels one of the drawn pixels is
    /// across, unless it is one.
    by: Option<f64>,
}

impl Fit {
    /// What was drawn for `drawn` from the pixel `corner` of a screen
    /// whose zoom is `screen`.
    pub fn new(corner: Point<i32, Physical>, drawn: Zoom, screen: f64) -> Fit {
        let same = Zoom::of(screen) == Some(drawn);
        Fit { corner, by: (!same).then(|| screen / drawn.number()) }
    }

    /// Whether a drawn pixel is a pixel of the screen.
    pub fn is_pixel_for_pixel(self) -> bool {
        self.by.is_none()
    }

    /// The screen's pixel that the drawn pixel (`x`, `y`) is at.
    pub fn point(self, x: i32, y: i32) -> Point<i32, Physical> {
        let across = |drawn: i32| match self.by {
            None => drawn,
            Some(by) => (f64::from(drawn) * by).round() as i32,
        };
        self.corner + Point::from((across(x), across(y)))
    }

    /// The screen's pixels that the drawn pixels `rect` fill: each
    /// edge to the nearest pixel, so that what shares an edge as it
    /// was drawn shares it on the screen.
    pub fn rect(self, rect: Rect) -> Rectangle<i32, Physical> {
        let (from, to) = (self.point(rect.x, rect.y), self.point(rect.right(), rect.bottom()));
        Rectangle::new(from, (to - from).to_size())
    }
}

/// A screen as a box of windowd's own is shown on it: its area of the
/// desktop, and its zoom.
pub type On = (Rectangle<i32, Logical>, Zoom);

/// Pixels windowd drew for a screen at one zoom.
#[derive(Debug)]
pub struct Picture {
    /// Where the pixels lie from the corner of what they are a
    /// picture of, in the pixels they were drawn for: the line outside
    /// a box and its shadow are pixels too.
    rect: Rect,
    zoom: Zoom,
    /// The rectangles of `rect`, in its own plane, whose every pixel
    /// covers all.
    opaque: Vec<Rect>,
    buffer: MemoryRenderBuffer,
}

impl Default for Picture {
    fn default() -> Picture {
        let buffer = MemoryRenderBuffer::new(Fourcc::Argb8888, (1, 1), 1, Transform::Normal, None);
        Picture { rect: Rect::default(), zoom: Zoom::ONE, opaque: Vec::new(), buffer }
    }
}

impl Picture {
    /// Whether the picture was last drawn in `rect`, for a screen at
    /// `zoom`.
    pub fn is_of(&self, zoom: Zoom, rect: Rect) -> bool {
        self.zoom == zoom && self.rect == rect
    }

    /// The picture of what `draw` draws in `rect`, for a screen at
    /// `zoom`.
    pub fn of(zoom: Zoom, rect: Rect, draw: impl FnOnce(&mut Canvas<'_>)) -> Picture {
        let mut picture = Picture::default();
        picture.draw(zoom, rect, draw);
        picture
    }

    /// The picture of a whole screen of `size` pixels at `zoom`: `bytes`
    /// has each blue, green, red and a last byte that says it covers all.
    pub fn of_screen(zoom: Zoom, size: (i32, i32), bytes: &[u8]) -> Picture {
        let rect = Rect::new(0, 0, size.0, size.1);
        let format = Fourcc::Argb8888;
        let buffer =
            MemoryRenderBuffer::from_slice(bytes, format, size, 1, Transform::Normal, None);
        Picture { rect, zoom, opaque: vec![rect], buffer }
    }

    /// The picture of `pixels`, which fill `rect` of a screen at `zoom`, a
    /// row after another from the top: each has how much it covers in the
    /// highest byte, its red in the next, its green in the one after and
    /// its blue in the lowest.
    pub fn of_pixels(zoom: Zoom, rect: Rect, pixels: &[u32]) -> Picture {
        let mut picture = Picture::default();
        picture.fill(zoom, rect, |bytes| {
            for (into, pixel) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(pixels) {
                *into = pixel.to_ne_bytes();
            }
        });
        picture
    }

    /// Draws the picture anew: `draw` draws in `rect`, for a screen at
    /// `zoom`. What the picture held is gone.
    pub fn draw(&mut self, zoom: Zoom, rect: Rect, draw: impl FnOnce(&mut Canvas<'_>)) {
        self.fill(zoom, rect, |pixels| draw(&mut Canvas::over(rect, pixels)));
    }

    /// Has `fill` put the pixels of `rect` there, for a screen at `zoom`.
    fn fill(&mut self, zoom: Zoom, rect: Rect, fill: impl FnOnce(&mut [u8])) {
        (self.zoom, self.rect) = (zoom, rect);
        let size = (rect.w, rect.h);
        let mut opaque = Vec::new();
        let mut context = self.buffer.render();
        context.resize(size);
        let drawn = context.draw(|pixels| {
            fill(pixels);
            opaque = opaque_rects(rect, pixels);
            Ok::<_, Infallible>(vec![Rectangle::from_size(size.into())])
        });
        let Ok(()) = drawn;
        self.opaque = opaque;
    }

    /// Draws `part` of the picture anew, as [`Picture::draw`] would: the
    /// rest stays as it is.
    pub fn draw_part(&mut self, part: Rect, draw: impl FnOnce(&mut Canvas<'_>)) {
        let (rect, part) = (self.rect, part.shared(&self.rect));
        if part.is_empty() {
            return;
        }
        let mut anew = vec![0; Canvas::bytes_of(&part)];
        draw(&mut Canvas::over(part, &mut anew));
        let place =
            Rectangle::new((part.x - rect.x, part.y - rect.y).into(), (part.w, part.h).into());
        let opaque = &mut self.opaque;
        let drawn = self.buffer.render().draw(|pixels| {
            let (width, across) = (rect.w as usize, part.w as usize);
            let (left, top) = ((part.x - rect.x) as usize, (part.y - rect.y) as usize);
            let rows = pixels.as_chunks_mut::<4>().0.chunks_exact_mut(width).skip(top);
            let mut covers_as_before = true;
            for (row, anew) in rows.zip(anew.as_chunks::<4>().0.chunks_exact(across)) {
                let row = &mut row[left..left + across];
                let alike = |(old, new): (&[u8; 4], &[u8; 4])| old[3] == new[3];
                covers_as_before &= row.iter().zip(anew).all(alike);
                row.copy_from_slice(anew);
            }
            if !covers_as_before {
                *opaque = opaque_rects(rect, pixels);
            }
            Ok::<_, Infallible>(vec![place])
        });
        let Ok(()) = drawn;
    }

    /// The places of the desktop, from the corner of what the picture
    /// is a picture of, that the picture covers all of: each rectangle
    /// is as far in from the pixels it was drawn in as whole points
    /// allow.
    pub fn opaque(&self) -> impl Iterator<Item = Rectangle<i32, Logical>> + '_ {
        let number = self.zoom.number();
        let inward = move |pixel: i32, up: bool| {
            let points = f64::from(pixel) / number;
            (if up { points.ceil() } else { points.floor() }) as i32
        };
        self.opaque.iter().filter_map(move |rect| {
            let (left, top) = (inward(rect.x, true), inward(rect.y, true));
            let (right, bottom) = (inward(rect.right(), false), inward(rect.bottom(), false));
            let whole = right > left && bottom > top;
            whole.then(|| Rectangle::new((left, top).into(), (right - left, bottom - top).into()))
        })
    }

    /// The pixels of `part` of the picture, a row after another from the
    /// top, each blue, green, red and how much it covers: `part` is in the
    /// pixels the picture was drawn for, and whole in it.
    pub fn part(&self, part: Rect) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(Canvas::bytes_of(&part));
        let (from, row) = (part.x - self.rect.x, self.rect.w as usize * PIXEL);
        // A clone is of the same pixels.
        let mut buffer = self.buffer.clone();
        let read = buffer.render().draw(|pixels| {
            for y in part.y..part.bottom() {
                let at = (y - self.rect.y) as usize * row + from as usize * PIXEL;
                bytes.extend_from_slice(&pixels[at..at + part.w as usize * PIXEL]);
            }
            Ok::<_, Infallible>(Vec::new())
        });
        let Ok(()) = read;
        bytes
    }

    /// How many pixels of a screen whose zoom is `screen` it fills, wide and
    /// high.
    pub fn size_on(&self, screen: f64) -> Size<i32, Physical> {
        Fit::new(Point::default(), self.zoom, screen).rect(self.rect).size
    }

    /// The part of the desktop that it covers when the corner of what it is
    /// a picture of is at `at`.
    pub fn lies(&self, at: Point<i32, Logical>) -> Rectangle<i32, Logical> {
        let Rectangle { loc, size } = Fit::new(Point::default(), self.zoom, 1.0).rect(self.rect);
        Rectangle::new(at + Point::from((loc.x, loc.y)), (size.w, size.h).into())
    }

    /// Where the pixels lie from the corner of what they are a picture
    /// of, in the pixels they were drawn for.
    pub fn rect(&self) -> Rect {
        self.rect
    }

    /// The zoom of the screen the picture was drawn for.
    #[cfg(test)]
    pub fn zoom(&self) -> Zoom {
        self.zoom
    }

    /// The picture as a piece of the frame of a screen whose zoom is
    /// `screen`, the corner of what it is a picture of at the pixel
    /// `corner` of that frame.
    ///
    /// # Errors
    ///
    /// If the renderer cannot take the pixels in.
    pub fn laid(
        &self,
        renderer: &mut PixmanRenderer,
        corner: Point<i32, Physical>,
        screen: f64,
    ) -> Result<Laid, PixmanError> {
        self.laid_faint(renderer, (corner, screen), 1.0)
    }

    /// The same as [`Picture::laid`] has it, with `strength` of it showing,
    /// of 1.
    ///
    /// # Errors
    ///
    /// If the renderer cannot take the pixels in.
    pub fn laid_faint(
        &self,
        renderer: &mut PixmanRenderer,
        (corner, screen): (Point<i32, Physical>, f64),
        strength: f32,
    ) -> Result<Laid, PixmanError> {
        let onto = Fit::new(corner, self.zoom, screen).rect(self.rect);
        let pixels = MemoryRenderBufferRenderElement::from_buffer(
            renderer,
            onto.loc.to_f64(),
            &self.buffer,
            Some(strength),
            None,
            None,
            Kind::Unspecified,
        )?;
        Ok(Laid { pixels, onto })
    }

    /// The picture's pixels, a row after another from the top, each
    /// blue, green, red and how much it covers.
    pub fn pixels(&self) -> Vec<u8> {
        let mut buffer = self.buffer.clone();
        let mut held = Vec::new();
        let read = buffer.render().draw(|pixels| {
            held = pixels.to_vec();
            Ok::<_, Infallible>(Vec::new())
        });
        let Ok(()) = read;
        held
    }
}

/// How many pixels of a row are looked at together.
const TOGETHER: usize = 16;

/// The runs of `row` whose every pixel covers all, each from a column up
/// to another.
fn runs_that_cover(row: &[[u8; 4]]) -> Vec<(usize, usize)> {
    let mut runs = Vec::new();
    let mut from = None;
    for (at, pixels) in row.chunks(TOGETHER).enumerate() {
        // Most of a frame is as what is left of it, where no run begins or
        // ends.
        let covers = |pixel: &[u8; 4]| pixel[3] == u8::MAX;
        let as_before =
            pixels.iter().fold(true, |all, pixel| all & (covers(pixel) == from.is_some()));
        if as_before {
            continue;
        }
        for (column, pixel) in (at * TOGETHER..).zip(pixels) {
            match (covers(pixel), from) {
                (true, None) => from = Some(column),
                (false, Some(start)) => {
                    runs.push((start, column));
                    from = None;
                }
                _ => {}
            }
        }
    }
    runs.extend(from.map(|start| (start, row.len())));
    runs
}

/// The rectangles of the plane `rect` whose every pixel covers all,
/// from `pixels`, each blue, green, red and how much it covers, a row
/// after another from the top. Rows that cover all in the same columns
/// are one rectangle.
fn opaque_rects(rect: Rect, pixels: &[u8]) -> Vec<Rect> {
    let Ok(width) = usize::try_from(rect.w) else { return Vec::new() };
    if width == 0 {
        return Vec::new();
    }
    let mut done = Vec::new();
    // The rectangles whose last row is the one before.
    let mut growing: Vec<Rect> = Vec::new();
    for (row, pixels) in pixels.as_chunks::<4>().0.chunks_exact(width).enumerate() {
        let y = rect.y + row as i32;
        let mut next = Vec::new();
        for (from, to) in runs_that_cover(pixels) {
            let (x, w) = (rect.x + from as i32, (to - from) as i32);
            match growing.iter().position(|above| above.x == x && above.w == w) {
                Some(at) => {
                    let mut above = growing.swap_remove(at);
                    above.h += 1;
                    next.push(above);
                }
                None => next.push(Rect::new(x, y, w, 1)),
            }
        }
        done.append(&mut growing);
        growing = next;
    }
    done.append(&mut growing);
    done
}

/// A picture where it lies in a screen's frame.
#[derive(Debug)]
pub struct Laid {
    pixels: MemoryRenderBufferRenderElement<PixmanRenderer>,
    /// The pixels of the screen's frame it fills.
    onto: Rectangle<i32, Physical>,
}

impl Laid {
    /// The picture's own size, in the pixels it was drawn for.
    fn drawn(&self) -> Size<i32, Physical> {
        self.pixels.geometry(Scale::from(1.0)).size
    }

    /// `rects` of the picture's own pixels as rectangles of the pixels
    /// it fills, none of them short of what it covers there.
    fn onto(
        &self,
        rects: impl IntoIterator<Item = Rectangle<i32, Physical>>,
    ) -> Vec<Rectangle<i32, Physical>> {
        let drawn = self.drawn();
        if drawn == self.onto.size || drawn.is_empty() {
            return rects.into_iter().collect();
        }
        let by = Scale::from((
            f64::from(self.onto.size.w) / f64::from(drawn.w),
            f64::from(self.onto.size.h) / f64::from(drawn.h),
        ));
        rects.into_iter().map(|rect| rect.to_f64().upscale(by).to_i32_up()).collect()
    }
}

impl Element for Laid {
    fn id(&self) -> &Id {
        self.pixels.id()
    }

    fn current_commit(&self) -> CommitCounter {
        self.pixels.current_commit()
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        self.pixels.src()
    }

    fn geometry(&self, _scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.onto
    }

    fn transform(&self) -> Transform {
        self.pixels.transform()
    }

    fn damage_since(
        &self,
        _scale: Scale<f64>,
        commit: Option<CommitCounter>,
    ) -> DamageSet<i32, Physical> {
        // What changed is said in the picture's own pixels: a picture
        // is as many points as it is pixels.
        let changed = self.pixels.damage_since(Scale::from(1.0), commit);
        DamageSet::from_slice(&self.onto(changed))
    }

    fn opaque_regions(&self, _scale: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        // A picture shown at another size may cover less of a pixel at
        // its edges than it does of its own: it hides nothing there.
        if self.drawn() == self.onto.size {
            self.pixels.opaque_regions(Scale::from(1.0))
        } else {
            OpaqueRegions::default()
        }
    }

    fn alpha(&self) -> f32 {
        self.pixels.alpha()
    }

    fn kind(&self) -> Kind {
        self.pixels.kind()
    }
}

impl RenderElement<PixmanRenderer> for Laid {
    fn draw(
        &self,
        frame: &mut PixmanFrame<'_, '_>,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
    ) -> Result<(), PixmanError> {
        self.pixels.draw(frame, src, dst, damage, opaque_regions)
    }

    fn underlying_storage(&self, renderer: &mut PixmanRenderer) -> Option<UnderlyingStorage<'_>> {
        self.pixels.underlying_storage(renderer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zoom(number: f64) -> Zoom {
        Zoom::of(number).expect("a zoom")
    }

    #[test]
    fn what_was_drawn_for_a_screen_lies_on_it_pixel_for_pixel() {
        let fit = Fit::new((100, 40).into(), zoom(1.5), 1.5);
        assert_eq!(fit.point(7, -3), Point::from((107, 37)));
        let rect = fit.rect(Rect::new(-2, -2, 603, 51));
        assert_eq!(rect, Rectangle::new((98, 38).into(), (603, 51).into()));
    }

    #[test]
    fn on_a_screen_of_another_zoom_it_is_as_much_larger_or_smaller() {
        // Drawn for a screen at 2, shown on one at 1: half the size.
        let half = Fit::new((10, 10).into(), zoom(2.0), 1.0);
        assert_eq!(
            half.rect(Rect::new(-2, -2, 644, 70)),
            Rectangle::new((9, 9).into(), (322, 35).into())
        );
        // Two that share an edge as drawn share it there.
        let (upper, lower) = (half.rect(Rect::new(0, 0, 9, 5)), half.rect(Rect::new(0, 5, 9, 6)));
        assert_eq!(upper.loc.y + upper.size.h, lower.loc.y);
        // Drawn for 1, shown at 1.25.
        let more = Fit::new((0, 0).into(), Zoom::ONE, 1.25);
        assert_eq!(
            more.rect(Rect::new(4, 4, 8, 8)),
            Rectangle::new((5, 5).into(), (10, 10).into())
        );
    }

    #[test]
    fn rows_that_cover_all_in_the_same_columns_are_one_opaque_rectangle() {
        let rect = Rect::new(-1, 2, 4, 3);
        let (opaque, clear) = ([1, 2, 3, 255], [0; 4]);
        let rows = [
            [clear, opaque, opaque, clear],
            [clear, opaque, opaque, clear],
            [opaque, opaque, opaque, [1, 2, 3, 254]],
        ];
        let pixels: Vec<u8> = rows.into_iter().flatten().flatten().collect();
        let mut found = opaque_rects(rect, &pixels);
        found.sort_by_key(|found| (found.y, found.x));
        // A pixel that covers 254 of 255 hides nothing entirely.
        assert_eq!(found, [Rect::new(0, 2, 2, 2), Rect::new(-1, 4, 3, 1)]);
    }

    #[test]
    fn a_run_of_a_row_ends_where_its_last_pixel_covers_all() {
        // Runs that begin and end at every place around the pixels that
        // are looked at together.
        let length = 3 * TOGETHER + 5;
        for from in 0..length {
            for to in from + 1..=length {
                let row: Vec<_> = (0..length)
                    .map(|column| [9, 9, 9, if (from..to).contains(&column) { 255 } else { 254 }])
                    .collect();
                assert_eq!(runs_that_cover(&row), [(from, to)]);
            }
        }
        let row = [[0, 0, 0, 255], [0; 4], [0, 0, 0, 255]].repeat(TOGETHER);
        let runs = runs_that_cover(&row);
        assert_eq!(runs.len(), TOGETHER + 1);
        assert!(runs.iter().all(|&(from, to)| row[from..to].iter().all(|pixel| pixel[3] == 255)));
        assert_eq!(runs.iter().map(|(from, to)| to - from).sum::<usize>(), 2 * TOGETHER);
        assert_eq!(runs_that_cover(&[[255; 4]; 20]), [(0, 20)]);
        assert_eq!(runs_that_cover(&[[0; 4]; 20]), []);
    }

    #[test]
    fn a_part_drawn_anew_leaves_the_rest_and_says_that_it_alone_changed() {
        let rect = Rect::new(-2, -2, 8, 6);
        let gray = window_frame::Colour::written("#808080").unwrap();
        let filled = |canvas: &mut Canvas<'_>| canvas.fill(rect, window_frame::Colour::WHITE);
        let anew = |canvas: &mut Canvas<'_>| canvas.fill(rect, gray);
        let mut picture = Picture::of(Zoom::ONE, rect, filled);
        let mut renderer = PixmanRenderer::new().unwrap();
        let laid = |picture: &Picture, renderer: &mut PixmanRenderer| {
            picture.laid(renderer, (10, 10).into(), 1.0).unwrap()
        };
        let before = laid(&picture, &mut renderer).current_commit();
        // What of the part is outside the picture is not drawn.
        picture.draw_part(Rect::new(3, -5, 9, 5), anew);
        let part = Rect::new(3, -2, 3, 2);
        let is_gray = |at: usize| part.contains(at as i32 % 8 - 2, at as i32 / 8 - 2);
        let pixels = picture.pixels();
        for (at, pixel) in pixels.as_chunks::<4>().0.iter().enumerate() {
            assert_eq!(*pixel, if is_gray(at) { [128, 128, 128, 255] } else { [255; 4] });
        }
        assert_eq!(picture.opaque, [rect]);
        let damage = laid(&picture, &mut renderer).damage_since(Scale::from(1.0), Some(before));
        assert_eq!(&damage[..], [Rectangle::new((5, 0).into(), (3, 2).into())]);
        // A part that covers less is no longer among what covers all.
        picture.draw_part(part, |_| {});
        let left = [Rect::new(-2, -2, 5, 2), Rect::new(-2, 0, 8, 4)];
        assert_eq!(picture.opaque, left);
        picture.draw_part(Rect::new(20, 20, 4, 4), |_| panic!("nothing of the picture is there"));
    }

    #[test]
    fn a_picture_is_the_pixels_of_its_rectangle_and_is_drawn_anew_at_another_size() {
        let rect = Rect::new(-1, -1, 6, 4);
        let mut picture = Picture::of(zoom(1.25), rect, |canvas| {
            canvas.clear();
            canvas.fill(Rect::new(0, 0, 2, 1), window_frame::Colour::WHITE);
        });
        assert_eq!((picture.rect(), picture.zoom()), (rect, zoom(1.25)));
        let pixels = picture.pixels();
        assert_eq!(pixels.len(), 6 * 4 * 4);
        // The canvas's place (0, 0) is the picture's second pixel of
        // its second row.
        let lit: Vec<usize> = (0..24).filter(|at| pixels[at * 4 + 3] != 0).collect();
        assert_eq!(lit, [7, 8]);
        let small = Rect::new(0, 0, 2, 2);
        picture.draw(Zoom::ONE, small, |canvas| canvas.fill(small, window_frame::Colour::WHITE));
        assert_eq!((picture.pixels().len(), picture.zoom()), (16, Zoom::ONE));
    }
}
