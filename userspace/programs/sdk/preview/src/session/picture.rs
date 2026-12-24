// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A program's picture as the window draws it: in tiles, each an image of
//! its own, so that a typed letter costs the pixels around it and not the
//! whole picture again.
//!
//! A tile has some of its neighbors' pixels beyond its right and its lower
//! edge. Where the picture is drawn smaller or larger than it is, a tile's
//! edge falls between two pixels of the screen, and the ground would show
//! through both halves; the neighbor drawn over these pixels hides it.

use std::fmt;

use dukui::image::{Alpha, Image};
use dukui_host::wire::Painted;
use dukui_platform::Rect;

/// The side of a tile in pixels: small enough that a changed word is little
/// to draw, and large enough that a large screen has a few hundred of them.
const SIDE: u32 = 256;
/// How many pixels of its neighbors a tile has at its right and below: what
/// a pixel of a picture drawn at a quarter of its size covers.
const APRON: u32 = 4;

/// A program's picture: its windows in their frames, over the wallpaper.
#[derive(Clone, Default)]
pub struct Picture {
    /// Its width in pixels.
    pub width: u32,
    /// Its height in pixels.
    pub height: u32,
    /// Its rows, as BGRA in native-endian words.
    pub pixels: Vec<u32>,
    tiles: Vec<Tile>,
}

/// A part of a picture.
#[derive(Clone, Debug)]
pub struct Tile {
    /// Where it is in the picture, in pixels.
    pub place: Rect,
    /// Its pixels.
    pub image: Image,
}

impl PartialEq for Picture {
    fn eq(&self, other: &Picture) -> bool {
        // The tiles are of the pixels.
        (self.width, self.height) == (other.width, other.height) && self.pixels == other.pixels
    }
}

impl fmt::Debug for Picture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Picture({} x {})", self.width, self.height)
    }
}

impl Picture {
    /// Puts what changed into it.
    pub fn put(&mut self, painted: &Painted) {
        painted.put(&mut self.pixels);
        if (self.width, self.height) == (painted.width, painted.height) {
            for tile in 0..self.tiles.len() {
                let place = self.tiles[tile].place;
                if painted.changed.iter().any(|rect| meet(rect, &place))
                    && let Some(image) = self.cut(place)
                {
                    self.tiles[tile].image = image;
                }
            }
            return;
        }
        (self.width, self.height) = (painted.width, painted.height);
        let starts = |length: u32| (0..length).step_by(SIDE as usize);
        let reach = |from: u32, length: u32| (from + SIDE + APRON).min(length) - from;
        self.tiles = starts(self.height)
            .flat_map(|y| starts(self.width).map(move |x| (x, y)))
            .filter_map(|(x, y)| {
                let (width, height) = (reach(x, self.width), reach(y, self.height));
                let place = Rect { x, y, width, height };
                Some(Tile { place, image: self.cut(place)? })
            })
            .collect();
    }

    /// Whether nothing was painted yet.
    pub fn is_empty(&self) -> bool {
        self.pixels.is_empty()
    }

    /// Its tiles, each drawn over the ones before it.
    pub fn tiles(&self) -> &[Tile] {
        &self.tiles
    }

    /// The same picture to be shown in another window as well: without the
    /// pixels that [`Picture::whole`] and the next change need.
    pub fn to_show(&self) -> Picture {
        Picture { pixels: Vec::new(), tiles: self.tiles.clone(), ..*self }
    }

    /// The whole of it as one image, to be kept as a file.
    pub fn whole(&self) -> Option<Image> {
        if self.is_empty() {
            return None;
        }
        self.cut(Rect { x: 0, y: 0, width: self.width, height: self.height })
    }

    /// The pixels at `place`, if there are any.
    fn cut(&self, place: Rect) -> Option<Image> {
        let mut bytes = Vec::with_capacity(4 * place.width as usize * place.height as usize);
        for y in place.y..place.y + place.height {
            let from = (y * self.width + place.x) as usize;
            for pixel in &self.pixels[from..from + place.width as usize] {
                let [_, red, green, blue] = pixel.to_be_bytes();
                bytes.extend([red, green, blue, u8::MAX]);
            }
        }
        let side = |length: u32| u16::try_from(length).ok();
        Image::new(side(place.width)?, side(place.height)?, bytes, Alpha::Straight).ok()
    }
}

/// Whether the two have a pixel in common.
fn meet(a: &Rect, b: &Rect) -> bool {
    let beside = |a: u32, along: u32, b: u32, length: u32| a < b + length && b < a + along;
    beside(a.x, a.width, b.x, b.width) && beside(a.y, a.height, b.y, b.height)
}
