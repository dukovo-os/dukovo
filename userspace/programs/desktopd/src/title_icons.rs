// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The apps' icons for the title bars of their windows, which the window
//! server draws and has no icons for (ADR 1260).
//!
//! It asks for each at the size it draws it in, in pixels, once an app has a
//! window. What it asked for is kept, so that an app whose icon changes has
//! the new one in all of them.

use std::collections::HashMap;
use std::io;
use std::sync::Arc;

use dukui::image::Image;
use dukui::shell::{Picture, Size};
use sysapi::memory::MemoryFile;

/// How many bytes a pixel has.
const PIXEL: usize = 4;

/// The most sizes of an app's icon that are kept in mind: the window server
/// draws at no more in turn.
const SIZES_MOST: usize = 16;

/// The sizes an app's icon was asked for at, those of longest ago first.
#[derive(Debug, Default)]
struct Asked {
    sides: Vec<u16>,
    /// Which list of the apps last had another icon for it: what was drawn
    /// for one before that is not its icon any more.
    since: u64,
}

/// What the window server asked for, by the ID of the app's launcher.
#[derive(Debug, Default)]
pub struct Titles {
    asked: HashMap<String, Asked>,
}

impl Titles {
    /// The icon of `app` was asked for at `side` pixels.
    pub fn ask(&mut self, app: &str, side: u16) {
        let sides = &mut self.asked.entry(app.to_owned()).or_default().sides;
        if sides.contains(&side) {
            return;
        }
        if sides.len() == SIZES_MOST {
            sides.remove(0);
        }
        sides.push(side);
    }

    /// The list `list` of the apps has another icon for `app`, or none.
    /// Returns the sizes it was asked for at.
    pub fn changed(&mut self, app: &str, list: u64) -> Vec<u16> {
        let Some(asked) = self.asked.get_mut(app) else { return Vec::new() };
        asked.since = list;
        asked.sides.clone()
    }

    /// Whether what was drawn for `app` from the list `list` is its icon
    /// still.
    #[must_use]
    pub fn is_its(&self, app: &str, list: u64) -> bool {
        self.asked.get(app).is_some_and(|asked| asked.since <= list)
    }
}

/// The icon in the file `bytes` drawn `side` pixels wide and high for the
/// window server, in the middle of the square if it is none.
///
/// # Errors
///
/// When the file is no picture, or there is no memory for it.
pub fn draw(bytes: &[u8], side: u16) -> io::Result<Picture> {
    let image = Image::decode_within(bytes, side, side).map_err(io::Error::other)?;
    let pixels = squared(&image, usize::from(side));
    let mut file = MemoryFile::new()?;
    file.set_len(pixels.len() as u64)?;
    let (mut mapping, file) = file.seal_and_give(pixels.len())?;
    mapping.bytes_mut().copy_from_slice(&pixels);
    let side = u32::from(side);
    let size = Size { width: side, height: side };
    Ok(Picture { file: Arc::new(file), size, stride: side * PIXEL as u32 })
}

/// The pixels of `image`, which is within a square of `side`, in the middle
/// of that square: `0xAARRGGBB` with the colors multiplied by the alpha.
fn squared(image: &Image, side: usize) -> Vec<u8> {
    let (width, height) = (usize::from(image.width()), usize::from(image.height()));
    let (left, top) = ((side - width) / 2, (side - height) / 2);
    let mut pixels = vec![0; side * side * PIXEL];
    let rows = image.drawn_pixels().chunks_exact(width * PIXEL);
    for (row, into) in rows.zip(pixels.chunks_exact_mut(side * PIXEL).skip(top)) {
        let into = into.as_chunks_mut::<PIXEL>().0.iter_mut().skip(left);
        for (into, &[red, green, blue, alpha]) in into.zip(row.as_chunks::<PIXEL>().0) {
            *into = u32::from_be_bytes([alpha, red, green, blue]).to_ne_bytes();
        }
    }
    pixels
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A drawing twice as wide as it is high, half of it red.
    const WIDE: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 8 4">
        <rect width="8" height="4" fill="#ff0000" fill-opacity=".5"/></svg>"##;

    #[test]
    fn an_icon_is_in_the_middle_of_its_square_with_its_colors_multiplied() {
        let image = Image::decode_within(WIDE, 8, 8).unwrap();
        let pixels = squared(&image, 8);
        let pixel = |x: usize, y: usize| {
            let at = (y * 8 + x) * PIXEL;
            u32::from_ne_bytes(pixels[at..at + PIXEL].try_into().unwrap())
        };
        for x in 0..8 {
            assert_eq!([pixel(x, 0), pixel(x, 1), pixel(x, 6), pixel(x, 7)], [0; 4], "{x}");
            assert_eq!([pixel(x, 2), pixel(x, 5)], [0x8080_0000; 2], "{x}");
        }
        let picture = draw(WIDE, 9).unwrap();
        assert_eq!((picture.size, picture.stride), (Size { width: 9, height: 9 }, 36));
        assert!(draw(b"no picture", 8).is_err());
    }

    #[test]
    fn what_was_drawn_from_a_list_before_another_icon_came_is_not_its_icon() {
        let mut titles = Titles::default();
        titles.ask("help", 16);
        titles.ask("help", 32);
        titles.ask("help", 16);
        assert!(titles.is_its("help", 1) && !titles.is_its("files", 1));
        assert_eq!(titles.changed("files", 2), Vec::<u16>::new());
        assert_eq!(titles.changed("help", 2), [16, 32]);
        assert!(!titles.is_its("help", 1) && titles.is_its("help", 2) && titles.is_its("help", 3));
        for side in 100..100 + SIZES_MOST as u16 {
            titles.ask("help", side);
        }
        assert_eq!(titles.changed("help", 3).len(), SIZES_MOST);
    }
}
