// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a folder shows of the pictures in it: up to three prints that stand
//! in it, as far as they are seen above its front.

use std::fs;
use std::path::Path;

use file_inside::Pixels;
use file_types::Class;
use file_work::inside::Picture;

use super::smaller::resized;

/// How many prints stand in a folder at the most.
pub const PRINTS: usize = 3;

/// How many names of a folder are read for that.
const NAMES: usize = 1_000;

/// The names of the pictures in `folder`, in their order. Hidden ones are
/// none, nor are links: what they lead to may be far away.
///
/// # Errors
///
/// When it cannot be read.
pub fn pictures_in(folder: &Path) -> std::io::Result<Vec<String>> {
    let kinds = file_types::system();
    let mut names = Vec::new();
    for entry in fs::read_dir(folder)?.take(NAMES) {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else { continue };
        let is_picture = !name.starts_with('.') && kinds.class_of(&name) == Class::Picture;
        if is_picture && entry.file_type()?.is_file() {
            names.push(name);
        }
    }
    names.sort_unstable();
    Ok(names)
}

/// Where each of so many prints stands in a strip that is 1 wide, from the
/// one at the back to the one at the front: its left edge and its top. All
/// are half as wide as the strip.
fn places(prints: usize) -> &'static [(f64, f64)] {
    match prints {
        1 => &[(0.25, 0.0)],
        2 => &[(0.08, 0.08), (0.42, 0.0)],
        _ => &[(0.0, 0.08), (0.5, 0.08), (0.25, 0.0)],
    }
}

/// The `prints` side by side in a strip `side` wide and half as high, whose
/// lower edge is where the front of the folder begins.
#[must_use]
pub fn fan(prints: &[Pixels], side: u32) -> Pixels {
    let (width, height) = ((side as usize).max(8), (side as usize / 2).max(4));
    let mut strip = vec![0; width * height * 4];
    let print = width / 2;
    for (pixels, &(left, top)) in prints.iter().zip(places(prints.len())) {
        let at = |share: f64| (share * width as f64).round() as usize;
        lay(&mut strip, width, &square(pixels, print), (at(left), at(top)));
    }
    let picture = Picture { width: width as u32, height: height as u32, frames: Vec::new() };
    Pixels { picture, bytes: strip }
}

/// A print of `pixels`, `side` wide and high: the middle of the picture on
/// white paper, with a rim of that.
fn square(pixels: &Pixels, side: usize) -> Vec<u8> {
    let (width, height) = (pixels.picture.width as usize, pixels.picture.height as usize);
    let part = width.min(height);
    let (left, top) = ((width - part) / 2, (height - part) / 2);
    let rows = pixels.bytes.chunks_exact(width * 4).skip(top).take(part);
    let middle: Vec<u8> = rows.flat_map(|row| &row[left * 4..][..part * 4]).copied().collect();
    let mut print = resized(&middle, (part, part), (side, side));
    let rim = (side / 32).max(1);
    let is_rim = |at: usize| at < rim || at >= side - rim;
    for (at, pixel) in print.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let [red, green, blue, alpha] = *pixel;
        // The color is multiplied by its alpha already.
        let on_paper = |color: u8| color.saturating_add(255 - alpha);
        *pixel = if is_rim(at % side) || is_rim(at / side) {
            [255; 4]
        } else {
            [on_paper(red), on_paper(green), on_paper(blue), 255]
        };
    }
    print
}

/// Lays the `print`, a square, on the `strip`, which is `width` wide, with
/// its corner `at`. What reaches out of the strip is not seen.
fn lay(strip: &mut [u8], width: usize, print: &[u8], at: (usize, usize)) {
    let side = width / 2;
    let rows = strip.chunks_exact_mut(width * 4).skip(at.1);
    for (row, from) in rows.zip(print.chunks_exact(side * 4)) {
        let row = &mut row[at.0 * 4..];
        let seen = row.len().min(from.len());
        row[..seen].copy_from_slice(&from[..seen]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(width: u32, height: u32, color: [u8; 4]) -> Pixels {
        let bytes = color.repeat((width * height) as usize);
        Pixels { picture: Picture { width, height, frames: Vec::new() }, bytes }
    }

    fn at(strip: &Pixels, x: usize, y: usize) -> [u8; 4] {
        strip.bytes.as_chunks().0[y * strip.picture.width as usize + x]
    }

    #[test]
    fn three_prints_stand_side_by_side_with_the_last_before_the_others() {
        let colors = [[200, 0, 0, 255], [0, 200, 0, 255], [0, 0, 0, 0]];
        let strip = fan(&colors.map(|color| plain(90, 30, color)), 128);
        assert_eq!((strip.picture.width, strip.picture.height), (128, 64));
        assert_eq!(at(&strip, 16, 40), colors[0]);
        assert_eq!(at(&strip, 112, 40), colors[1]);
        // What lets everything through is a print on white paper.
        assert_eq!(at(&strip, 64, 40), [255; 4]);
        assert_eq!(at(&strip, 0, 40), [255; 4], "the rim");
        assert_eq!(at(&strip, 4, 4), [0; 4], "nothing is above the one at the back");
    }

    #[test]
    fn a_picture_of_any_size_makes_a_print() {
        for (width, height, side) in [(1, 1, 128), (1, 900, 256), (512, 3, 1), (40, 60, 512)] {
            for count in 1..=PRINTS {
                let strip = fan(&vec![plain(width, height, [9, 9, 9, 255]); count], side);
                assert_eq!(strip.picture.bytes(), Some(strip.bytes.len()));
                assert!(strip.bytes.contains(&255));
            }
        }
    }
}
