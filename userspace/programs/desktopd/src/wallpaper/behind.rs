// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How light a screen's picture is along each of its edges, where a taskbar
//! lies over it. It is reckoned once, as the picture is made, from one
//! pixel in every sixteen, and kept in bands, so that a bar of any size has
//! its answer with no look at the picture.

use settings_file::desktop::Edge;

/// How deep a band is, in points.
const BAND: u32 = 8;

/// How many bands there are from an edge: past the widest taskbar, and as
/// far as the blur reaches beyond it.
const BANDS: u32 = 34;

/// One pixel of so many is looked at, along a row and down a column.
const EVERY: usize = 4;

/// The colors of a part of a picture: the least and the most that each of
/// red, green and blue is there, and their mean.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Behind {
    /// The least of each.
    pub darkest: [u8; 3],
    /// The most of each.
    pub lightest: [u8; 3],
    /// The mean of each.
    pub mean: [u8; 3],
}

impl Behind {
    /// What may be behind a bar that slides over the windows: anything from
    /// black to white, which no picture of the wallpaper says.
    pub const ANYTHING: Behind = Behind { darkest: [0; 3], lightest: [u8::MAX; 3], mean: [128; 3] };

    /// That of all of `parts`, which are as large as each other; black for
    /// none.
    fn all(parts: &[Behind]) -> Behind {
        let Some(first) = parts.first() else { return Behind::default() };
        let mut all = *first;
        for (at, mean) in all.mean.iter_mut().enumerate() {
            for part in parts {
                all.darkest[at] = all.darkest[at].min(part.darkest[at]);
                all.lightest[at] = all.lightest[at].max(part.lightest[at]);
            }
            let sum: usize = parts.iter().map(|part| usize::from(part.mean[at])).sum();
            // No more than each of them is.
            *mean = (sum / parts.len()) as u8;
        }
        all
    }
}

/// The bands along the edges of a screen's picture.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Strips([Vec<Behind>; 4]);

/// The place of `edge` among the strips.
fn of_edge(edge: Edge) -> usize {
    match edge {
        Edge::Bottom => 0,
        Edge::Left => 1,
        Edge::Right => 2,
        Edge::Top => 3,
    }
}

impl Strips {
    /// Those of a picture of `width` by `height`, whose `pixels` have blue
    /// first and four bytes each, with `scale` of them to a point.
    #[must_use]
    pub fn of(pixels: &[u8], (width, height): (u32, u32), scale: f64) -> Strips {
        let mut strips = Strips::default();
        if pixels.len() < width as usize * height as usize * 4 {
            return strips;
        }
        for (_, edge) in Edge::WORDS {
            let deep = if edge.is_side() { width } else { height };
            let pixel = |band: u32| (f64::from(band * BAND) * scale) as u32;
            let bands = (0..BANDS).map(|band| (pixel(band), pixel(band + 1).min(deep)));
            strips.0[of_edge(edge)] = bands
                .filter(|(from, to)| from < to)
                .map(|(from, to)| {
                    let (columns, rows) = match edge {
                        Edge::Top => (0..width, from..to),
                        Edge::Bottom => (0..width, height - to..height - from),
                        Edge::Left => (from..to, 0..height),
                        Edge::Right => (width - to..width - from, 0..height),
                    };
                    let at = |row: u32, column: u32| {
                        (row as usize * width as usize + column as usize) * 4
                    };
                    let rows = rows
                        .step_by(EVERY)
                        .map(|row| &pixels[at(row, columns.start)..at(row, columns.end)]);
                    band_of(rows)
                })
                .collect();
        }
        strips
    }

    /// The part of the picture that is up to `deep` points from `edge`.
    #[must_use]
    pub fn under(&self, edge: Edge, deep: u32) -> Behind {
        let bands = &self.0[of_edge(edge)];
        Behind::all(&bands[..bands.len().min(deep.div_ceil(BAND) as usize)])
    }
}

/// What `rows` of pixels have.
fn band_of<'a>(rows: impl Iterator<Item = &'a [u8]>) -> Behind {
    let (mut darkest, mut lightest, mut sum, mut count) = ([u8::MAX; 3], [0; 3], [0_u64; 3], 0);
    for pixel in rows.flat_map(|row| row.as_chunks::<4>().0.iter().step_by(EVERY)) {
        let color = [pixel[2], pixel[1], pixel[0]];
        for (at, channel) in color.into_iter().enumerate() {
            darkest[at] = darkest[at].min(channel);
            lightest[at] = lightest[at].max(channel);
            sum[at] += u64::from(channel);
        }
        count += 1;
    }
    // No more than the most of them.
    Behind { darkest, lightest, mean: sum.map(|sum| (sum / count.max(1)) as u8) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_strip_has_the_colors_along_its_edge_and_no_others() {
        // Red but for sixteen rows of blue at the bottom.
        let (red, blue) = ([0, 0, 200, 255], [100, 0, 0, 255]);
        let pixels: Vec<u8> =
            (0..64).flat_map(|row| if row < 48 { red } else { blue }.repeat(64)).collect();
        let strips = Strips::of(&pixels, (64, 64), 1.0);
        let one = |color| Behind { darkest: color, lightest: color, mean: color };
        assert_eq!(strips.under(Edge::Bottom, 16), one([0, 0, 100]));
        assert_eq!(strips.under(Edge::Top, 40), one([200, 0, 0]));
        let both = Behind { darkest: [0; 3], lightest: [200, 0, 100], mean: [100, 0, 50] };
        assert_eq!(strips.under(Edge::Bottom, 32), both);
        let left = strips.under(Edge::Left, 8);
        assert_eq!((left.lightest, left.mean), ([200, 0, 100], [150, 0, 25]));
        // With two pixels to a point the rows of blue are half as many.
        assert_eq!(Strips::of(&pixels, (64, 64), 2.0).under(Edge::Bottom, 16), both);
    }

    #[test]
    fn a_picture_that_is_not_there_is_black() {
        assert_eq!(Strips::default().under(Edge::Left, 62), Behind::default());
        assert_eq!(Strips::of(&[], (64, 64), 1.0), Strips::default());
    }
}
