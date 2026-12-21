// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Turning decoded pixels upright and shrinking them to the size shown.
//!
//! Both work on RGBA with 8 bits a channel and straight alpha, as the
//! decoders hand it over. Shrinking averages each output pixel's area of
//! the source weighted by alpha, so a transparent pixel's color never
//! bleeds into its neighbors' edges. It uses only adds, multiplies and
//! divides, which give the same bytes on every processor.

/// How a stored picture turns upright: the eight values of Exif's tag 274.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Orientation {
    /// As stored (1).
    Upright,
    /// Mirrored left to right (2).
    FlipHorizontal,
    /// Turned half a circle (3).
    Rotate180,
    /// Mirrored top to bottom (4).
    FlipVertical,
    /// Mirrored across the diagonal from the top left (5).
    Transpose,
    /// Turned a quarter clockwise (6).
    Rotate90,
    /// Mirrored across the diagonal from the top right (7).
    Transverse,
    /// Turned a quarter counterclockwise (8).
    Rotate270,
}

impl Orientation {
    /// The orientation of Exif value `value`, or `None` outside 1 to 8.
    pub(super) fn from_exif(value: u16) -> Option<Self> {
        Some(match value {
            1 => Self::Upright,
            2 => Self::FlipHorizontal,
            3 => Self::Rotate180,
            4 => Self::FlipVertical,
            5 => Self::Transpose,
            6 => Self::Rotate90,
            7 => Self::Transverse,
            8 => Self::Rotate270,
            _ => return None,
        })
    }

    /// Whether turning upright swaps the width and the height.
    pub(super) fn swaps_sides(self) -> bool {
        matches!(self, Self::Transpose | Self::Rotate90 | Self::Transverse | Self::Rotate270)
    }

    /// The upright size of a stored picture of `width` by `height`.
    pub(super) fn upright<T>(self, width: T, height: T) -> (T, T) {
        if self.swaps_sides() { (height, width) } else { (width, height) }
    }

    /// The stored pixel that upright pixel `(x, y)` shows, in a stored
    /// picture of `width` by `height`.
    fn source(self, x: usize, y: usize, width: usize, height: usize) -> (usize, usize) {
        match self {
            Self::Upright => (x, y),
            Self::FlipHorizontal => (width - 1 - x, y),
            Self::Rotate180 => (width - 1 - x, height - 1 - y),
            Self::FlipVertical => (x, height - 1 - y),
            Self::Transpose => (y, x),
            Self::Rotate90 => (y, height - 1 - x),
            Self::Transverse => (width - 1 - y, height - 1 - x),
            Self::Rotate270 => (width - 1 - y, x),
        }
    }
}

/// Pixels of a picture, RGBA with straight alpha, with their size.
#[derive(Debug, Eq, PartialEq)]
pub(super) struct Pixels {
    pub(super) width: usize,
    pub(super) height: usize,
    pub(super) bytes: Vec<u8>,
}

impl Pixels {
    /// `self` turned upright from `orientation`.
    pub(super) fn oriented(self, orientation: Orientation) -> Self {
        if orientation == Orientation::Upright {
            return self;
        }
        let (width, height) = orientation.upright(self.width, self.height);
        let mut bytes = Vec::with_capacity(self.bytes.len());
        for y in 0..height {
            for x in 0..width {
                let (sx, sy) = orientation.source(x, y, self.width, self.height);
                let at = (sy * self.width + sx) * 4;
                bytes.extend_from_slice(&self.bytes[at..at + 4]);
            }
        }
        Self { width, height, bytes }
    }

    /// `self` shrunk to `width` by `height`; unchanged where either side
    /// would grow, as pictures are never enlarged here.
    pub(super) fn shrunk(self, width: usize, height: usize) -> Self {
        if width == 0 || height == 0 || width > self.width || height > self.height {
            return self;
        }
        if (width, height) == (self.width, self.height) {
            return self;
        }
        let columns = spans(self.width, width);
        let rows = spans(self.height, height);
        let mut bytes = Vec::with_capacity(width * height * 4);
        // Each channel weighted by alpha, then alpha, for one output row.
        let mut sums = vec![[0.0f32; 4]; width];
        let mut line = vec![[0.0f32; 4]; width];
        for row in &rows {
            sums.fill([0.0; 4]);
            for (offset, &row_weight) in row.weights.iter().enumerate() {
                let start = (row.first + offset) * self.width * 4;
                let source = &self.bytes[start..start + self.width * 4];
                shrink_row(source, &columns, &mut line);
                for (sum, value) in sums.iter_mut().zip(&line) {
                    for (total, part) in sum.iter_mut().zip(value) {
                        *total += part * row_weight;
                    }
                }
            }
            for [r, g, b, a] in &sums {
                let straight = |weighted: f32| if *a > 0.0 { byte(weighted / a) } else { 0 };
                bytes.extend_from_slice(&[straight(*r), straight(*g), straight(*b), byte(*a)]);
            }
        }
        Self { width, height, bytes }
    }
}

/// One output pixel's share of the source along one axis: the first source
/// pixel it covers and how much of each, summing to 1.
#[derive(Debug)]
struct Span {
    first: usize,
    weights: Vec<f32>,
}

/// How `to` output pixels cover `from` source pixels, `to` at most `from`.
fn spans(from: usize, to: usize) -> Vec<Span> {
    // Exact in f64 for any side a picture can have; the weights then
    // need only f32.
    #[expect(clippy::cast_precision_loss, reason = "sides are at most 65,535")]
    let (from_f, to_f) = (from as f64, to as f64);
    let step = from_f / to_f;
    (0..to)
        .map(|index| {
            #[expect(clippy::cast_precision_loss, reason = "sides are at most 65,535")]
            let start = index as f64 * step;
            let end = start + step;
            // Truncation is the floor here, as both are positive.
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "see above"
            )]
            let first = start as usize;
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "see above"
            )]
            let last = ((end.ceil() as usize).min(from)).max(first + 1);
            let weights = (first..last)
                .map(|source| {
                    #[expect(clippy::cast_precision_loss, reason = "sides are at most 65,535")]
                    let source = source as f64;
                    let covered = (source + 1.0).min(end) - source.max(start);
                    #[expect(clippy::cast_possible_truncation, reason = "a share of 1 fits f32")]
                    let share = (covered / step) as f32;
                    share
                })
                .collect();
            Span { first, weights }
        })
        .collect()
}

/// `source`, one row of straight RGBA, shrunk along `columns` into `out`
/// as channels weighted by alpha, then alpha.
fn shrink_row(source: &[u8], columns: &[Span], out: &mut [[f32; 4]]) {
    for (value, column) in out.iter_mut().zip(columns) {
        let mut sum = [0.0f32; 4];
        for (offset, weight) in column.weights.iter().enumerate() {
            let at = (column.first + offset) * 4;
            let alpha = f32::from(source[at + 3]) * weight;
            sum[0] += f32::from(source[at]) * alpha;
            sum[1] += f32::from(source[at + 1]) * alpha;
            sum[2] += f32::from(source[at + 2]) * alpha;
            sum[3] += alpha;
        }
        *value = sum;
    }
}

/// `value` rounded to the nearest byte.
fn byte(value: f32) -> u8 {
    // Clamped to a byte's range first, so the cast cannot truncate.
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "see above")]
    let out = (value + 0.5).clamp(0.0, 255.0) as u8;
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 2-by-3 picture whose pixels are numbered from the top left.
    fn numbered() -> Pixels {
        let bytes = (0..6u8).flat_map(|n| [n, 0, 0, 255]).collect();
        Pixels { width: 2, height: 3, bytes }
    }

    fn reds(pixels: &Pixels) -> Vec<u8> {
        pixels.bytes.chunks(4).map(|pixel| pixel[0]).collect()
    }

    #[test]
    fn every_orientation_turns_upright() {
        // Stored as 0 1 / 2 3 / 4 5; each expectation is the upright rows.
        let cases = [
            (Orientation::Upright, (2, 3), vec![0, 1, 2, 3, 4, 5]),
            (Orientation::FlipHorizontal, (2, 3), vec![1, 0, 3, 2, 5, 4]),
            (Orientation::Rotate180, (2, 3), vec![5, 4, 3, 2, 1, 0]),
            (Orientation::FlipVertical, (2, 3), vec![4, 5, 2, 3, 0, 1]),
            (Orientation::Transpose, (3, 2), vec![0, 2, 4, 1, 3, 5]),
            (Orientation::Rotate90, (3, 2), vec![4, 2, 0, 5, 3, 1]),
            (Orientation::Transverse, (3, 2), vec![5, 3, 1, 4, 2, 0]),
            (Orientation::Rotate270, (3, 2), vec![1, 3, 5, 0, 2, 4]),
        ];
        for (orientation, size, expected) in cases {
            let upright = numbered().oriented(orientation);
            assert_eq!((upright.width, upright.height), size, "{orientation:?}");
            assert_eq!(reds(&upright), expected, "{orientation:?}");
        }
    }

    #[test]
    fn shrinking_averages_each_area() {
        let bytes =
            [[0, 0, 0, 255], [200, 100, 50, 255], [100, 100, 100, 255], [100, 100, 100, 255]]
                .concat();
        let small = Pixels { width: 2, height: 2, bytes }.shrunk(1, 1);
        assert_eq!(small.bytes, [100, 75, 63, 255]);
    }

    #[test]
    fn transparent_pixels_lend_no_color() {
        let bytes = [[255, 0, 0, 255], [0, 255, 0, 0]].concat();
        let small = Pixels { width: 2, height: 1, bytes }.shrunk(1, 1);
        assert_eq!(small.bytes, [255, 0, 0, 128]);
    }

    #[test]
    fn uneven_steps_share_the_pixels_between_them() {
        let bytes = (0..3).flat_map(|n| [n * 90, 0, 0, 255]).collect();
        let small = Pixels { width: 3, height: 1, bytes }.shrunk(2, 1);
        // 0 and a half of 90; a half of 90 and 180.
        assert_eq!(reds(&small), [30, 150]);
    }

    #[test]
    fn pictures_are_never_enlarged() {
        let grown = numbered().shrunk(4, 6);
        assert_eq!(grown, numbered());
    }
}
