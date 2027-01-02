// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A picture of a window that no app is behind: in its frame over the
//! wallpaper, as a preview's variants are shown beside each other.

use std::io;

use dukui_platform::present::{LARGEST, PIXEL, stride_of};
use dukui_platform::{Commit, Look, Size, WindowOptions};
use window_frame::Rect;

use crate::desk::{Dress, Input, Room};
use crate::icon::Kit;
use crate::paint::{Layer, Painter};
use crate::region::Region;
use crate::stage::Stage;

/// How much wallpaper shows around the frame, in points.
const AROUND: f64 = 24.0;

/// Pixels as DukUI draws them: premultiplied, in rows with nothing between
/// them, each pixel red, green, blue and alpha.
#[derive(Clone, Copy, Debug)]
pub struct Drawn<'a> {
    /// Their width.
    pub width: u32,
    /// Their height.
    pub height: u32,
    /// Themselves.
    pub pixels: &'a [u8],
}

/// A picture that covers all it is laid on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Still {
    /// Its width in pixels.
    pub width: u32,
    /// Its height in pixels.
    pub height: u32,
    /// Its rows: red, green, blue and alpha.
    pub pixels: Vec<u8>,
}

impl Drawn<'_> {
    /// The rows as a window's buffer has them, blue first and
    /// [`stride_of`] apart.
    fn rows(&self) -> io::Result<Vec<u8>> {
        let across = self.width as usize * PIXEL;
        let sides = 1..=LARGEST;
        let fits = sides.contains(&self.width) && sides.contains(&self.height);
        if !fits || self.pixels.len() != across * self.height as usize {
            return Err(io::Error::other(format!(
                "{} bytes are no picture of {} by {} pixels",
                self.pixels.len(),
                self.width,
                self.height
            )));
        }
        let stride = stride_of(self.width);
        let mut rows = vec![0; stride * self.height as usize];
        for (to, from) in rows.chunks_exact_mut(stride).zip(self.pixels.chunks_exact(across)) {
            let to = to.as_chunks_mut::<PIXEL>().0;
            for (to, [red, green, blue, alpha]) in to.iter_mut().zip(from.as_chunks().0) {
                *to = [*blue, *green, *red, *alpha];
            }
        }
        Ok(rows)
    }
}

impl Still {
    /// The window `window` titled `title`, at `scale` pixels to a point, in
    /// the frame it has in `look`, which is drawn with `kit`. `over` is what
    /// the window opened over itself, each with its corner from the window's.
    ///
    /// # Errors
    ///
    /// When the pixels are not as many as they say, or too many.
    pub fn framed(
        title: &str,
        window: Drawn<'_>,
        over: &[(Drawn<'_>, (i32, i32))],
        (look, scale): (&Look, f64),
        kit: &Kit,
    ) -> io::Result<Still> {
        let stage = Stage::new(Dress::Dukovo, look.clone());
        let desk = stage.desk();
        let room = |width, height| Input::Room(Room { width, height, scale });
        desk.input(room(window.width, window.height));
        let rows = window.rows()?;
        #[expect(clippy::cast_sign_loss, clippy::cast_possible_truncation, reason = "bounded")]
        let points = |pixels: u32| (f64::from(pixels) / scale).ceil() as u32;
        let size = Size { width: points(window.width), height: points(window.height) };
        let options = WindowOptions { title: title.to_owned(), size, ..WindowOptions::default() };
        let commit =
            Commit { number: 0, damage: &[], configure: None, scale, covers: false, panes: &[] };
        let opened = desk.shared.with(|server| {
            let id = server.open(&options)?;
            server.commit(id, (window.width, window.height), &rows, &commit)?;
            Ok::<_, dukui_platform::PlatformError>((id, server.layout(id).frame))
        });
        let (id, frame) = opened.map_err(io::Error::other)?;
        #[expect(clippy::cast_sign_loss, clippy::cast_possible_truncation, reason = "bounded")]
        let around = (2.0 * AROUND * scale).ceil() as u32;
        let side = |length: i32| length.max(0).unsigned_abs() + around;
        desk.input(room(side(frame.w), side(frame.h)));
        let mut painter = Painter::new(&desk, kit);
        painter.paint();
        let corner = desk.shared.with(|server| server.surface(id));
        let picture = painter.again();
        let (width, height) = (picture.width, picture.height);
        let mut composed = picture.pixels.to_vec();
        let side = |length: u32| i32::try_from(length).unwrap_or(i32::MAX);
        let all = Rect::new(0, 0, side(width), side(height));
        let mut whole = Region::default();
        whole.add(all);
        for (drawn, (x, y)) in over {
            let rows = drawn.rows()?;
            let (x, y) = (corner.x.saturating_add(*x), corner.y.saturating_add(*y));
            let rect = Rect::new(x, y, side(drawn.width), side(drawn.height));
            let layer = Layer { rect, pixels: &rows, stride: stride_of(drawn.width) };
            layer.over((&mut composed, all.w), &whole, &all);
        }
        let pixels = composed
            .iter()
            .flat_map(|pixel| {
                let [_, red, green, blue] = pixel.to_be_bytes();
                [red, green, blue, u8::MAX]
            })
            .collect();
        Ok(Still { width, height, pixels })
    }
}

#[cfg(test)]
mod tests {
    use dukui_platform::Scheme;

    use super::*;

    const RED: [u8; 4] = [200, 0, 0, 255];
    const GREEN: [u8; 4] = [0, 180, 0, 255];

    fn filled(color: [u8; 4], width: u32, height: u32) -> Vec<u8> {
        color.repeat(width as usize * height as usize)
    }

    fn still(scale: f64) -> Still {
        let look = Look { scheme: Scheme::Light, ..Look::default() };
        let (window, menu) = (filled(RED, 200, 120), filled(GREEN, 40, 30));
        let window = Drawn { width: 200, height: 120, pixels: &window };
        let menu = Drawn { width: 40, height: 30, pixels: &menu };
        Still::framed("Notes", window, &[(menu, (10, 100))], (&look, scale), &Kit::default())
            .unwrap()
    }

    /// Where `color` begins and ends in the picture: left, top, right and
    /// bottom.
    fn place(still: &Still, color: [u8; 4]) -> [usize; 4] {
        let width = still.width as usize;
        let pixels = still.pixels.as_chunks::<4>().0;
        let places: Vec<(usize, usize)> = pixels
            .iter()
            .enumerate()
            .filter(|(_, pixel)| **pixel == color)
            .map(|(at, _)| (at % width, at / width))
            .collect();
        let (across, down) = (places.iter().map(|at| at.0), places.iter().map(|at| at.1));
        [
            across.clone().min().unwrap(),
            down.clone().min().unwrap(),
            across.max().unwrap() + 1,
            down.max().unwrap() + 1,
        ]
    }

    #[test]
    fn a_still_is_the_window_in_its_frame_with_wallpaper_around_it() {
        for scale in [1.0, 2.0] {
            let still = still(scale);
            assert_eq!(still.pixels.len(), (still.width * still.height * 4) as usize);
            assert!(still.pixels.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == u8::MAX));
            let [left, top, right, bottom] = place(&still, RED);
            assert_eq!((right - left, bottom - top), (200, 120));
            // The wallpaper shows on every side, and the title bar above.
            let around = (AROUND * scale) as usize;
            let (width, height) = (still.width as usize, still.height as usize);
            assert!(left > around && width - right > around, "{left} {right} {width}");
            assert!(top > around + 20 && height - bottom > around, "{top} {bottom} {height}");
        }
    }

    #[test]
    fn what_a_window_opened_lies_over_it_and_may_pass_its_edge() {
        let still = still(1.0);
        let ([left, top, ..], menu) = (place(&still, RED), place(&still, GREEN));
        assert_eq!(menu, [left + 10, top + 100, left + 50, top + 130]);
    }

    #[test]
    fn pixels_that_are_not_what_they_say_are_refused() {
        let drawn = Drawn { width: 4, height: 4, pixels: &[0; 60] };
        assert!(Still::framed("", drawn, &[], (&Look::default(), 1.0), &Kit::default()).is_err());
        let none = Drawn { width: 0, height: 0, pixels: &[] };
        assert!(Still::framed("", none, &[], (&Look::default(), 1.0), &Kit::default()).is_err());
    }
}
