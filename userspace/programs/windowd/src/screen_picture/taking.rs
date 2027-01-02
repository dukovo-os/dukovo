// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The pixels of a picture of the screen.
//!
//! A picture is drawn from the same pieces as a screen's frame
//! ([`crate::scene`]), a second time and into memory, at the screen's own
//! pixels. So nothing that is laid over a frame afterwards is in it: the
//! color filter, the tint, the magnifier, the pointer. What is never in a
//! picture ([`crate::scene::leave_out`]) is a plate in its place, and is not
//! drawn at all.
//!
//! All the pixels here are as pixman has them: blue, green, red and how
//! much the pixel covers, the colors already times that.

use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::Element as _;
use smithay::backend::renderer::pixman::{PixmanError, PixmanRenderer};
use smithay::backend::renderer::utils::draw_render_elements;
use smithay::backend::renderer::{Bind, Color32F, ExportMem, Frame, Renderer, TextureFilter};
use smithay::reexports::pixman::{FormatCode, Image};
use smithay::utils::{Logical, Physical, Rectangle, Transform};
use window_frame::{Canvas, Colour, Rect, Shape, Zoom};

use crate::picture::Picture;
use crate::pointer::{self, Ready};
use crate::scene::{Onto, Piece, Scene, of_window, solid};
use crate::screens::Pointing;
use crate::windows::glaze::with_pixels_of;
use crate::windows::{Framed, Windows};

/// How many bytes a pixel is.
const PIXEL: usize = 4;

/// How many bytes of a picture are drawn at a time. The renderer draws into
/// pixels of its own and gives a copy of them, and in bands of this size both
/// stay in the processor's cache. For all of a large picture at once the
/// kernel clears memory anew each time, which takes longer than to draw it.
const BAND: usize = 96 * 1024;

/// The side of the picture the pointer is drawn in, in pixels: the largest
/// a card's pointer plane takes from windowd.
const POINTER_SIDE: u32 = 128;

/// The pixels of a picture that was taken.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pixels {
    /// How wide and how high it is.
    pub size: (u32, u32),
    /// Its rows from the top, with nothing between them.
    pub bytes: Vec<u8>,
}

/// A screen as a picture is taken of it.
#[derive(Clone, Copy, Debug)]
pub struct On {
    /// Its area of the desktop.
    pub area: Rectangle<i32, Logical>,
    /// How many of its pixels a point is across.
    pub zoom: Zoom,
    /// Its width and height in pixels.
    pub size: (i32, i32),
}

/// Has the renderer fill in what is drawn larger than it is as a screen at
/// `zoom` does.
fn smooths(renderer: &mut PixmanRenderer, zoom: Zoom) -> Result<(), PixmanError> {
    let filter = if zoom.is_whole() { TextureFilter::Nearest } else { TextureFilter::Linear };
    renderer.upscale_filter(filter)
}

/// The pixels `seen` of what `pieces` draw over `ground` at `zoom`.
fn drawn(
    renderer: &mut PixmanRenderer,
    pieces: &[Piece],
    over: (Zoom, Color32F),
    seen: Rectangle<i32, Physical>,
) -> Result<Vec<u8>, PixmanError> {
    let mut bytes = vec![0; seen.size.w.max(0) as usize * seen.size.h.max(0) as usize * PIXEL];
    draw_part(renderer, pieces, over, (seen, seen), &mut bytes)?;
    Ok(bytes)
}

/// Draws `part` of the pixels `seen` of what `pieces` draw over `ground` at
/// `zoom` into `bytes`, which are all that are seen, a band of rows at a
/// time. The part is within them.
///
/// # Errors
///
/// What the renderer fails with, as when a program cut its pixels short.
pub fn draw_part(
    renderer: &mut PixmanRenderer,
    pieces: &[Piece],
    (zoom, ground): (Zoom, Color32F),
    (seen, part): (Rectangle<i32, Physical>, Rectangle<i32, Physical>),
    bytes: &mut [u8],
) -> Result<(), PixmanError> {
    if part.is_empty() {
        return Ok(());
    }
    smooths(renderer, zoom)?;
    let (row_of_all, wide) = (seen.size.w as usize * PIXEL, part.size.w as usize * PIXEL);
    let left = (part.loc.x - seen.loc.x) as usize * PIXEL;
    let most = (BAND / wide).max(1) as i32;
    let mut row = 0;
    while row < part.size.h {
        let rows = most.min(part.size.h - row);
        let top = part.loc.y + row;
        let band = Rectangle::new((part.loc.x, top).into(), (part.size.w, rows).into());
        let first = (top - seen.loc.y) as usize;
        with_pixels_of(renderer, pieces, (zoom.number(), ground), band, |pixels| {
            for (at, pixels) in pixels.chunks_exact(wide).enumerate() {
                let to = (first + at) * row_of_all + left;
                bytes[to..to + wide].copy_from_slice(pixels);
            }
        })?;
        row += rows;
    }
    Ok(())
}

/// All of the screen `on` as `scene` has it, with the pointer of
/// `pointing` in it if one is given.
///
/// # Errors
///
/// What the renderer fails with, as when a program cut its pixels short.
pub fn screen(
    renderer: &mut PixmanRenderer,
    scene: &Scene<'_>,
    on: &On,
    pointing: Option<&Pointing<'_>>,
) -> Result<Pixels, PixmanError> {
    let pieces = scene.pieces(renderer, on.area, scene.onto(on.area, on.zoom.number()))?;
    let ground = solid(scene.windows.theme().ground.covering(u8::MAX));
    let seen = Rectangle::from_size(on.size.into());
    let mut bytes = drawn(renderer, &pieces, (on.zoom, ground), seen)?;
    if let Some(over) = pointing.map(|it| pointer_over(renderer, it, on)).transpose()?.flatten() {
        lay(&mut bytes, on.size, over.at, &over.pixels);
    }
    Ok(Pixels { size: (on.size.0 as u32, on.size.1 as u32), bytes })
}

/// The pointer over a picture.
#[derive(Debug, PartialEq, Eq)]
pub struct Over {
    /// The pixels of the picture it is drawn in.
    pub at: Rect,
    /// Its own pixels.
    pub pixels: Vec<u8>,
}

/// The pointer of `pointing` as it lies over a picture of `on`, if it shows
/// and is there.
///
/// # Errors
///
/// What the renderer fails with.
pub fn pointer_over(
    renderer: &mut PixmanRenderer,
    pointing: &Pointing<'_>,
    on: &On,
) -> Result<Option<Over>, PixmanError> {
    if !on.area.to_f64().contains(pointing.at) {
        return Ok(None);
    }
    let Pointing { shown, own, turn, .. } = *pointing;
    let ready = pointer::ready(renderer, shown, own, on.zoom.number(), POINTER_SIDE, turn);
    let Some(Ready { drawn, zoom, spot }) = ready else { return Ok(None) };
    let side = POINTER_SIDE as i32;
    let mut image = Image::new(FormatCode::A8R8G8B8, side as usize, side as usize, true)
        .map_err(|_| PixmanError::Unsupported)?;
    let all: Rectangle<i32, Physical> = Rectangle::from_size((side, side).into());
    let mut target = renderer.bind(&mut image)?;
    {
        let mut frame = renderer.render(&mut target, all.size, Transform::Normal)?;
        frame.clear(Color32F::TRANSPARENT, &[all])?;
        draw_render_elements(&mut frame, zoom, &drawn, &[all])?;
        // pixman has drawn by the time it returns: nothing to wait for.
        let _ = frame.finish()?;
    }
    let copied = Rectangle::from_size((side, side).into());
    let copy = renderer.copy_framebuffer(&target, copied, Fourcc::Argb8888)?;
    let pixels = renderer.map_texture(&copy)?.to_vec();
    let tip = (pointing.at - on.area.loc.to_f64()).to_physical(on.zoom.number());
    let tip = tip.to_i32_floor::<i32>();
    let at = Rect::new(tip.x - spot.0 as i32, tip.y - spot.1 as i32, side, side);
    Ok(Some(Over { at, pixels }))
}

/// Lays `over`, the pixels of `at`, over `bytes`, those of a picture of
/// `size`. What of `at` is beside the screen is in none.
pub fn lay(bytes: &mut [u8], size: (i32, i32), at: Rect, over: &[u8]) {
    let seen = at.shared(&Rect::new(0, 0, size.0, size.1));
    for (y, x) in (seen.y..seen.bottom()).flat_map(|y| (seen.x..seen.right()).map(move |x| (y, x)))
    {
        let from = ((y - at.y) * at.w + (x - at.x)) as usize * PIXEL;
        let to = (y * size.0 + x) as usize * PIXEL;
        let left = u16::from(u8::MAX - over[from + PIXEL - 1]);
        for (under, over) in bytes[to..to + PIXEL].iter_mut().zip(&over[from..from + PIXEL]) {
            let shows = (u16::from(*under) * left + 127) / 255;
            *under = over.saturating_add(shows as u8);
        }
    }
}

/// The window of `framed` by itself: its contents, its title bar and its
/// round corners, clear outside them, with neither the line nor the shadow
/// that lie around a frame. What covers the window is not in it.
///
/// # Errors
///
/// What the renderer fails with, as when the program cut its pixels short.
pub fn window(
    renderer: &mut PixmanRenderer,
    windows: &Windows,
    framed: &Framed,
) -> Result<Pixels, PixmanError> {
    let (zoom, frame) = (framed.zoom(), framed.drawn().frame);
    let pieces = pieces_of(renderer, windows, framed, zoom)?;
    let seen = Rectangle::new((frame.x, frame.y).into(), (frame.w, frame.h).into());
    let mut bytes = drawn(renderer, &pieces, (zoom, Color32F::TRANSPARENT), seen)?;
    if framed.drawn().shape == Shape::Normal {
        clear_corners(&mut bytes, frame, windows.theme().zoomed(zoom).radius);
    }
    Ok(Pixels { size: (frame.w.max(0) as u32, frame.h.max(0) as u32), bytes })
}

/// `inner`, the picture of the window of `framed` by itself, with the shadow
/// around its frame over nothing.
///
/// # Errors
///
/// What the renderer fails with, as when the program cut its pixels short.
pub fn with_shadow(
    renderer: &mut PixmanRenderer,
    windows: &Windows,
    framed: &Framed,
    inner: &Pixels,
) -> Result<Pixels, PixmanError> {
    let (zoom, frame) = (framed.zoom(), framed.drawn().frame);
    if framed.drawn().shape != Shape::Normal {
        // One that fills a side of its screen casts none.
        return Ok(inner.clone());
    }
    let pieces = pieces_of(renderer, windows, framed, zoom)?;
    let frame = Rectangle::new((frame.x, frame.y).into(), (frame.w, frame.h).into());
    let seen = pieces.iter().fold(frame, |seen: Rectangle<i32, Physical>, piece| {
        seen.merge(piece.geometry(zoom.number().into()))
    });
    let mut bytes = drawn(renderer, &pieces, (zoom, Color32F::TRANSPARENT), seen)?;
    let at = frame.loc - seen.loc;
    let at = Rect::new(at.x, at.y, inner.size.0 as i32, inner.size.1 as i32);
    lay(&mut bytes, (seen.size.w, seen.size.h), at, &inner.bytes);
    Ok(Pixels { size: (seen.size.w as u32, seen.size.h as u32), bytes })
}

/// What the window of `framed` by itself is drawn from: it lies on a screen of
/// its own at `zoom`, with its corner in that screen's.
///
/// # Errors
///
/// What the renderer fails with, as when the program cut its pixels short.
pub fn pieces_of(
    renderer: &mut PixmanRenderer,
    windows: &Windows,
    framed: &Framed,
    zoom: Zoom,
) -> Result<Vec<Piece>, PixmanError> {
    let mut pieces = Vec::new();
    let onto = Onto::new(framed.frame(), zoom.number());
    of_window(renderer, windows.theme(), framed, (framed.frame(), onto), &mut pieces)?;
    Ok(pieces)
}

/// Clears of `bytes`, the pixels of `frame`, what is outside its corners
/// of `radius`: the line and the shadow around a frame reach in there. A
/// pixel the corner's edge goes through keeps its share.
pub fn clear_corners(bytes: &mut [u8], frame: Rect, radius: i32) {
    let radius = radius.min(frame.w / 2).min(frame.h / 2);
    let (right, bottom) = (frame.right() - radius, frame.bottom() - radius);
    for (x, y) in [(frame.x, frame.y), (right, frame.y), (frame.x, bottom), (right, bottom)] {
        let corner = Rect::new(x, y, radius, radius);
        let mut shape = vec![0; Canvas::bytes_of(&corner)];
        let mut canvas = Canvas::over(corner, &mut shape);
        canvas.round(frame, [radius; 4], |_| Colour::WHITE);
        let covers = canvas.covers(corner);
        for (index, cover) in covers.into_iter().enumerate() {
            let (column, row) = (index as i32 % radius, index as i32 / radius);
            let at = ((y - frame.y + row) * frame.w + (x - frame.x + column)) as usize * PIXEL;
            for part in &mut bytes[at..at + PIXEL] {
                *part = ((u16::from(*part) * u16::from(cover) + 127) / 255) as u8;
            }
        }
    }
}

/// Lays over `pixels`, a window's own at the place `at` of a screen of
/// `size`, what `still` showed of it there: the window as it was when the
/// screens stood still, where it covers all.
pub fn as_it_stood(pixels: &mut Pixels, at: (i32, i32), still: &Picture, size: (i32, i32)) {
    let part = Rect::new(at.0, at.1, pixels.size.0 as i32, pixels.size.1 as i32);
    let whole = Rect::new(0, 0, size.0, size.1);
    if part.shared(&whole) != part {
        return;
    }
    let stood = still.part(part);
    let pairs = pixels.bytes.as_chunks_mut::<PIXEL>().0.iter_mut();
    for (pixel, stood) in pairs.zip(stood.as_chunks::<PIXEL>().0) {
        if pixel[3] == u8::MAX {
            *pixel = *stood;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pointer_lies_over_a_screen_s_pixels_as_much_as_it_covers() {
        let blue = [200, 0, 0, 255];
        let mut bytes = blue.repeat(6);
        // Red that covers half, and nothing, a pixel past the left edge.
        let half = [0, 0, 128, 128];
        let over = [half, half, [0; 4], half].concat();
        lay(&mut bytes, (3, 2), Rect::new(-1, 1, 4, 1), &over);
        let row: Vec<&[u8]> = bytes[12..].chunks(4).collect();
        assert_eq!(bytes[..12], blue.repeat(3));
        assert_eq!(row, [[100, 0, 128, 255], blue, [100, 0, 128, 255]]);
    }

    #[test]
    fn outside_its_round_corners_a_window_s_picture_is_clear() {
        let frame = Rect::new(0, 0, 40, 30);
        let mut bytes = vec![255; Canvas::bytes_of(&frame)];
        clear_corners(&mut bytes, frame, 8);
        let at = |x: usize, y: usize| bytes[(y * 40 + x) * PIXEL + 3];
        assert_eq!([at(0, 0), at(39, 0), at(0, 29), at(39, 29)], [0; 4]);
        assert_eq!([at(8, 0), at(0, 8), at(20, 15), at(31, 29)], [255; 4]);
        // The edge goes through some pixels, which keep a share.
        assert!((0..8).any(|x| !matches!(at(x, 1), 0 | 255)));
    }

    #[test]
    fn a_window_s_picture_is_what_the_still_screen_showed_where_the_window_covers_all() {
        let whole = Rect::new(0, 0, 4, 1);
        let still = Picture::of(Zoom::ONE, whole, |canvas| {
            canvas.fill(whole, Colour::rgb(0x10_2030));
        });
        let live = || Pixels { size: (2, 1), bytes: vec![9, 9, 9, 255, 0, 0, 0, 0] };
        let mut pixels = live();
        as_it_stood(&mut pixels, (1, 0), &still, (4, 1));
        assert_eq!(pixels.bytes, [0x30, 0x20, 0x10, 255, 0, 0, 0, 0]);
        // One that reaches past its screen keeps its own pixels.
        let mut pixels = live();
        as_it_stood(&mut pixels, (3, 0), &still, (4, 1));
        assert_eq!(pixels, live());
    }
}
