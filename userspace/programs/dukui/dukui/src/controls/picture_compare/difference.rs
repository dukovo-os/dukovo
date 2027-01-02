// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What differs between two pictures: [`PictureDifference::of`], which an app
//! calls in a task, as it looks at every pixel of both.

use std::ops::Range;

use dukui_render::geometry::Size;
use dukui_render::image::{Alpha, Image};

use crate::{Text, format};

/// The most pixels of the two laid over each other that are compared: a
/// picture of 8,000 by 8,000, which takes 256 megabytes to draw.
const MOST_PIXELS: u64 = 64_000_000;

/// The same in the words the person reads, in megapixels.
const MOST_MEGAPIXELS: u32 = 64;

/// The longest side of the marks of where a picture differs: in a larger one
/// each mark stands for a square of pixels, so that the marks take 16
/// megabytes at most, and one pixel that differs still shows where the
/// picture is made small.
const MOST_MARKS: u16 = 2_048;

/// What differs between two pictures, as [`PictureDifference::of`] finds
/// it.
#[derive(Clone, Debug)]
pub struct PictureDifference {
    found: Found,
}

#[derive(Clone, Debug)]
enum Found {
    Differs {
        /// The part of the pixels that differ.
        share: f64,
        marks: Marks,
    },
    TooLarge,
}

/// Where two pictures differ.
#[derive(Clone, Debug)]
pub(in crate::controls) struct Marks {
    /// Opaque where they do, and clear elsewhere.
    pub(in crate::controls) image: Image,
    /// How much of the pictures it covers from their corner, in their
    /// pixels: a little more than they have where a mark stands for several.
    pub(in crate::controls) covers: Size,
}

/// Marks that are being found.
struct Marking {
    /// How many pixels across and down one mark stands for.
    side: usize,
    width: usize,
    height: usize,
    pixels: Vec<u8>,
}

impl Marking {
    fn new(width: u16, height: u16) -> Marking {
        let side = usize::from(width.max(height).div_ceil(MOST_MARKS));
        let (width, height) =
            (usize::from(width).div_ceil(side), usize::from(height).div_ceil(side));
        Marking { side, width, height, pixels: vec![0; width * height * 4] }
    }

    /// Marks the pixels `across` of the row `y`.
    fn mark(&mut self, across: Range<usize>, y: usize) {
        if across.is_empty() {
            return;
        }
        let row = y / self.side * self.width;
        let marks = across.start / self.side..(across.end - 1) / self.side + 1;
        self.pixels[(row + marks.start) * 4..(row + marks.end) * 4].fill(255);
    }

    fn done(self) -> Option<Marks> {
        let Marking { side, width, height, pixels } = self;
        let covers = Size::new((width * side) as f64, (height * side) as f64);
        let (width, height) = (u16::try_from(width).ok()?, u16::try_from(height).ok()?);
        Some(Marks { image: Image::new(width, height, pixels, Alpha::Straight).ok()?, covers })
    }
}

impl PictureDifference {
    /// Compares `old` and `new` pixel by pixel, laid over each other from
    /// their top left corners; a pixel that only one of them has differs.
    /// What is clear has no color, so it is the same in both. It takes time
    /// with large pictures: call it in a task. Pictures that together cover
    /// more than 64 megapixels are not compared.
    #[must_use]
    pub fn of(old: &Image, new: &Image) -> PictureDifference {
        let (width, height) = (old.width().max(new.width()), old.height().max(new.height()));
        if u64::from(width) * u64::from(height) > MOST_PIXELS {
            return PictureDifference { found: Found::TooLarge };
        }
        // As they are drawn, where a clear pixel has lost its color.
        let (before, after) = (rows(old), rows(new));
        let mut marking = Marking::new(width, height);
        let (mut either, mut differ) = (0, 0);
        for y in 0..usize::from(height) {
            let (before, after) = (before(y), after(y));
            let (both, longer) = (before.len().min(after.len()), before.len().max(after.len()));
            either += longer;
            differ += longer - both;
            marking.mark(both..longer, y);
            // Most rows of most pictures are alike, and told so at once.
            if before[..both] == after[..both] {
                continue;
            }
            for (x, _) in before.iter().zip(after).enumerate().filter(|(_, (old, new))| old != new)
            {
                differ += 1;
                marking.mark(x..x + 1, y);
            }
        }
        // Neither side of a picture is 0, so some pixel is in either.
        let share = differ as f64 / either as f64;
        let marks = marking.done();
        PictureDifference {
            found: marks.map_or(Found::TooLarge, |marks| Found::Differs { share, marks }),
        }
    }

    /// The part of the pixels that differ, from 0 to 1, or none where the
    /// pictures are too large to compare.
    #[must_use]
    pub fn share(&self) -> Option<f64> {
        match &self.found {
            Found::Differs { share, .. } => Some(*share),
            Found::TooLarge => None,
        }
    }

    pub(in crate::controls) fn marks(&self) -> Option<&Marks> {
        match &self.found {
            Found::Differs { marks, .. } => Some(marks),
            Found::TooLarge => None,
        }
    }

    /// What stands under the pictures.
    pub(super) fn words(&self) -> Text {
        match self.share() {
            None => Text::message("dukui-compare-too-large").arg("most", MOST_MEGAPIXELS),
            Some(0.0) => Text::message("dukui-compare-same"),
            Some(share) if share < 0.01 => {
                Text::message("dukui-compare-little").arg("percent", format::percent(0.01))
            }
            // All of it only where all of it does.
            Some(share) => {
                let whole = if share < 1.0 { 0.99 } else { 1.0 };
                let percent = ((share * 100.0).round() / 100.0).min(whole);
                Text::message("dukui-compare-differs").arg("percent", format::percent(percent))
            }
        }
    }
}

/// The pixels of each row of `image`, none past its last row.
fn rows<'a>(image: &'a Image) -> impl Fn(usize) -> &'a [[u8; 4]] {
    let (pixels, width) = (image.drawn_pixels().as_chunks::<4>().0, usize::from(image.width()));
    move |y| pixels.get(y * width..(y + 1) * width).unwrap_or_default()
}
