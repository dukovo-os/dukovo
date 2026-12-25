// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A picture made smaller, or larger where it has to fill a place.

use file_inside::Pixels;
use file_work::inside::Picture;

/// Which of `from` pixels in a row the pixel `at` of `to` covers, each with
/// its share in parts of `from`.
fn shares(from: usize, to: usize, at: usize) -> impl Iterator<Item = (usize, u64)> {
    let (start, end) = (at * from, (at + 1) * from);
    (start / to..end.div_ceil(to))
        .map(move |one| (one, (end.min((one + 1) * to) - start.max(one * to)) as u64))
}

/// `pixels` with no side longer than `side`: each new pixel is the mean of
/// those it covers. An animation is left as it is.
#[must_use]
pub fn smaller(pixels: Pixels, side: u32) -> Pixels {
    let Pixels { picture: Picture { width, height, frames }, bytes } = &pixels;
    let longest = *width.max(height);
    if longest <= side || !frames.is_empty() {
        return pixels;
    }
    let to = |length: u32| {
        let exact = u64::from(length) * u64::from(side);
        ((exact + u64::from(longest) / 2) / u64::from(longest)).max(1) as u32
    };
    let picture = Picture { width: to(*width), height: to(*height), frames: Vec::new() };
    let of = |width: u32, height: u32| (width as usize, height as usize);
    let made = resized(bytes, of(*width, *height), of(picture.width, picture.height));
    Pixels { picture, bytes: made }
}

/// The pixels `bytes` of a picture that is `from` wide and high, for one that
/// is `to`: each new pixel is the mean of those it covers.
#[must_use]
pub fn resized(bytes: &[u8], from: (usize, usize), to: (usize, usize)) -> Vec<u8> {
    let ((from_width, from_height), (to_width, to_height)) = (from, to);
    let all = (from_width * from_height) as u64;
    let mut made = Vec::with_capacity(to_width * to_height * 4);
    let mut sums = vec![0u64; to_width * 4];
    for y in 0..to_height {
        sums.fill(0);
        for (row, down) in shares(from_height, to_height, y) {
            let row = &bytes[row * from_width * 4..][..from_width * 4];
            for (x, sums) in sums.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                for (pixel, across) in shares(from_width, to_width, x) {
                    for (sum, byte) in sums.iter_mut().zip(&row[pixel * 4..]) {
                        *sum += u64::from(*byte) * across * down;
                    }
                }
            }
        }
        // The shares of one pixel are all of the picture's together.
        made.extend(sums.iter().map(|sum| ((sum + all / 2) / all) as u8));
    }
    made
}

#[cfg(test)]
mod tests {
    use file_inside::Pixels;
    use file_work::inside::Picture;

    use super::smaller;

    fn pixels(width: u32, height: u32, of: impl Fn(u32, u32) -> [u8; 4]) -> Pixels {
        let all = (0..height).flat_map(|y| (0..width).map(move |x| (x, y)));
        let bytes = all.flat_map(|(x, y)| of(x, y)).collect();
        Pixels { picture: Picture { width, height, frames: vec![] }, bytes }
    }

    #[test]
    fn a_pixel_is_the_mean_of_those_it_covers() {
        let squares = pixels(4, 2, |x, y| [(x * 10 + y * 100) as u8, 0, 255, 255]);
        let half = smaller(squares.clone(), 2);
        assert_eq!((half.picture.width, half.picture.height), (2, 1));
        assert_eq!(half.bytes, [55, 0, 255, 255, 75, 0, 255, 255]);
        // 3 of 4: each has a third of its neighbor.
        let row = smaller(pixels(4, 1, |x, _| [(x * 30) as u8; 4]), 3);
        assert_eq!(row.bytes, [[8; 4], [45; 4], [83; 4]].concat());
        assert_eq!(smaller(squares.clone(), 4), squares);
    }

    #[test]
    fn a_plain_picture_stays_plain_and_none_vanishes() {
        let plain = pixels(511, 3, |_, _| [7, 8, 9, 200]);
        let small = smaller(plain, 100);
        assert_eq!((small.picture.width, small.picture.height), (100, 1));
        assert!(small.bytes.as_chunks::<4>().0.iter().all(|pixel| *pixel == [7, 8, 9, 200]));
        let mut moving = pixels(2, 4, |_, _| [1; 4]);
        (moving.picture.height, moving.picture.frames) = (2, vec![40, 40]);
        assert_eq!(smaller(moving.clone(), 1), moving);
    }
}
