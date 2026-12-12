// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The picture of the person's desktop that stays behind a prompt.
//!
//! A prompt of the secure screen is drawn over what the person was
//! doing, blurred and dimmed so that nothing on it can be mistaken for
//! the prompt. [`Backdrop::soften`] does that once, when sessiond(8)
//! has the picture; [`crate::draw::draw`] then paints each frame with a
//! copy of it ([`Backdrop::cover`]) and no sums.

/// How much of its brightness the picture keeps, in percent.
const KEPT: u32 = 55;

/// How many times the picture is blurred along each axis: three box
/// blurs come close to a Gaussian one.
const PASSES: usize = 3;

/// A blurred and dimmed picture of a screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Backdrop {
    /// The pixels as B, G, R and A bytes, `size.0 * 4` bytes a row,
    /// every alpha 255.
    pixels: Vec<u8>,
    /// The width and the height, in pixels.
    size: (u32, u32),
}

impl Backdrop {
    /// The picture `pixels` of `size` (B, G, R and A bytes, `width * 4`
    /// a row) blurred once, with a radius of about a hundredth of its
    /// width, and darkened. `None` if the bytes are not the size of the
    /// picture, or it has no pixels.
    pub fn soften(mut pixels: Vec<u8>, size: (u32, u32)) -> Option<Backdrop> {
        let (width, height) = (usize::try_from(size.0).ok()?, usize::try_from(size.1).ok()?);
        if width == 0 || height == 0 || width.checked_mul(height)?.checked_mul(4)? != pixels.len() {
            return None;
        }
        let radius = (width / 100).max(1);
        let mut spare = vec![0; pixels.len()];
        for _ in 0..PASSES {
            // Along a row, then down a column.
            blur(&pixels, &mut spare, (height, width * 4, width, 4), radius);
            blur(&spare, &mut pixels, (width, 4, height, width * 4), radius);
        }
        for pixel in pixels.as_chunks_mut::<4>().0 {
            for channel in &mut pixel[..3] {
                *channel = (u32::from(*channel) * KEPT / 100) as u8;
            }
            pixel[3] = 255;
        }
        Some(Backdrop { pixels, size })
    }

    /// The picture scaled to cover a screen of `size` pixels, and cut
    /// at the edges that overflow: each pixel is the nearest one of the
    /// picture.
    pub fn cover(&self, size: (u32, u32)) -> Vec<u8> {
        let (from_w, from_h) = (u64::from(self.size.0), u64::from(self.size.1));
        let (to_w, to_h) = (u64::from(size.0), u64::from(size.1));
        let mut covered = Vec::with_capacity(size.0 as usize * size.1 as usize * 4);
        if to_w == 0 || to_h == 0 {
            return covered;
        }
        // The part of the picture that shows is the one of the screen's
        // shape that fills the picture's width or its height, in the
        // middle, so that no edge of the screen is left bare.
        let wide = to_w * from_h >= to_h * from_w;
        let (used_w, used_h) =
            if wide { (from_w, to_h * from_w / to_w) } else { (to_w * from_h / to_h, from_h) };
        let (left, top) = ((from_w - used_w.min(from_w)) / 2, (from_h - used_h.min(from_h)) / 2);
        let columns: Vec<usize> = (0..to_w)
            .map(|x| (left + (x * 2 + 1) * used_w / (2 * to_w)).min(from_w - 1) as usize * 4)
            .collect();
        for y in 0..to_h {
            let row = (top + (y * 2 + 1) * used_h / (2 * to_h)).min(from_h - 1) as usize;
            let start = row * self.size.0 as usize * 4;
            for &column in &columns {
                covered.extend_from_slice(&self.pixels[start + column..start + column + 4]);
            }
        }
        covered
    }
}

/// One box blur of `radius` over `lines` lines of `len` pixels from
/// `from` into `to`. `shape` is the number of lines, the distance in
/// bytes between lines, the pixels in a line and the distance in bytes
/// between its pixels. The edges repeat their own pixel, so that a flat
/// picture stays flat.
fn blur(from: &[u8], to: &mut [u8], shape: (usize, usize, usize, usize), radius: usize) {
    let (lines, line_step, len, step) = shape;
    let wide = (2 * radius + 1) as u32;
    let last = len - 1;
    for line in 0..lines {
        for channel in 0..3 {
            let at = |pixel: usize| line * line_step + pixel * step + channel;
            let take = |pixel: isize| u32::from(from[at(pixel.clamp(0, last as isize) as usize)]);
            let reach = radius as isize;
            let mut sum: u32 = (-reach..=reach).map(take).sum();
            for pixel in 0..len {
                to[at(pixel)] = ((sum + wide / 2) / wide) as u8;
                let here = pixel as isize;
                sum = sum + take(here + reach + 1) - take(here - reach);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(value: u8, size: (u32, u32)) -> Vec<u8> {
        [value, value, value, 255].repeat(size.0 as usize * size.1 as usize)
    }

    #[test]
    fn a_picture_of_the_wrong_length_is_refused() {
        assert_eq!(Backdrop::soften(vec![0; 10], (2, 2)), None);
        assert_eq!(Backdrop::soften(flat(9, (4, 4)), (4, 5)), None);
        assert_eq!(Backdrop::soften(Vec::new(), (0, 0)), None);
        assert!(Backdrop::soften(flat(9, (4, 4)), (4, 4)).is_some());
    }

    #[test]
    fn a_flat_picture_stays_flat_and_is_darkened() {
        let size = (300, 40);
        let soft = Backdrop::soften(flat(200, size), size).unwrap();
        assert!(soft.pixels.as_chunks::<4>().0.iter().all(|pixel| *pixel == [110, 110, 110, 255]));
    }

    #[test]
    fn a_sharp_edge_is_softened() {
        let size = (400u32, 8u32);
        let mut pixels = Vec::new();
        for _ in 0..size.1 {
            for x in 0..size.0 {
                let value = if x < size.0 / 2 { 0 } else { 255 };
                pixels.extend_from_slice(&[value, value, value, 255]);
            }
        }
        let soft = Backdrop::soften(pixels, size).unwrap();
        let at = |x: usize| soft.pixels[(3 * size.0 as usize + x) * 4];
        let edge = size.0 as usize / 2;
        assert_eq!(at(10), 0);
        assert_eq!(at(size.0 as usize - 10), 140);
        // The steps beside the edge are between the two sides, and the
        // picture rises evenly through them.
        assert!(at(edge - 1) > 0 && at(edge) < 140, "{} {}", at(edge - 1), at(edge));
        assert!((edge - 6..edge + 6).all(|x| at(x) <= at(x + 1)));
    }

    #[test]
    fn a_picture_is_scaled_to_cover_a_screen_of_another_shape() {
        let size = (4, 2);
        let mut pixels = flat(0, size);
        pixels[..4].copy_from_slice(&[255, 255, 255, 255]);
        let soft = Backdrop { pixels, size };
        let covered = soft.cover((8, 8));
        assert_eq!(covered.len(), 8 * 8 * 4);
        assert!(covered.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 255));
        let same = soft.cover(size);
        assert_eq!(same, soft.pixels);
    }
}
